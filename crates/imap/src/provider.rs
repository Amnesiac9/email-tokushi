//! [`MailProvider`] over IMAP (reading, flags, moves, drafts) and SMTP (sending).

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use async_imap::Session;
use async_trait::async_trait;
use futures::StreamExt;
use tokushi_core::account::ServerConfig;
use tokushi_core::provider::{
    CredentialSource, FetchedBody, FlagChange, JobProgress, MailProvider, MessageRef, OutgoingMessage, RemoteMessage,
    Reported, SyncRequest, SyncSink,
};
use tokushi_core::types::{Folder, MessageAttachment, ReportKind};
use tokushi_core::MailError;

use crate::conn::{self, ImapSession, Stream};
use crate::keywords::{tag_keywords, tag_to_keyword};
use crate::parse::{file_list, parse_attachments, parse_message};
use crate::pool::{self, ConnSlot};
use crate::{folders, idle, smtp, sync};

const LIST_TIMEOUT:  Duration = Duration::from_secs(30);
const FETCH_TIMEOUT: Duration = Duration::from_secs(60);
const WRITE_TIMEOUT: Duration = Duration::from_secs(20);
/// Uploading a sent message, with its files, to the Sent folder.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(60);
/// Flagging every message of a big folder at once.
const MARK_READ_TIMEOUT: Duration = Duration::from_secs(120);
/// Deleting a folder moves all of its mail to Trash first.
const DELETE_FOLDER_TIMEOUT: Duration = Duration::from_secs(300);

pub struct ImapProvider {
    config:      ServerConfig,
    credentials: Arc<dyn CredentialSource>,
    /// On-demand UI operations.
    ui:          ConnSlot,
    /// Background sync, so a long download never blocks the UI.
    sync:        ConnSlot,
    /// Inbox push (IDLE).
    push:        tokio::sync::Mutex<idle::PushState>,
}

impl ImapProvider {
    pub fn new(config: ServerConfig, credentials: Arc<dyn CredentialSource>) -> Self {
        Self { config, credentials, ui: ConnSlot::default(), sync: ConnSlot::default(), push: Default::default() }
    }

    async fn connect(&self) -> Result<ImapSession> {
        let credential = self.credentials.credential().await?;
        tokio::time::timeout(Duration::from_secs(30), conn::connect(&self.config.imap, &self.config.username, &credential))
            .await
            .map_err(|_| anyhow!(MailError::Network(format!("Timed out connecting to {}", self.config.imap.host))))?
    }

    async fn run<T, Op>(&self, timeout: Duration, op: Op) -> Result<T>
    where
        Op: for<'s> FnMut(&'s mut ImapSession) -> pool::BoxFut<'s, T>,
    {
        pool::run(&self.ui, timeout, || self.connect(), op).await
    }
}

#[async_trait]
impl MailProvider for ImapProvider {
    async fn verify(&self) -> Result<()> {
        let mut session = self.connect().await?;
        let _ = session.logout().await;
        let credential = self.credentials.credential().await?;
        smtp::verify(&self.config.smtp, &self.config.username, &credential).await
    }

    async fn list_folders(&self) -> Result<Vec<Folder>> {
        self.run(LIST_TIMEOUT, |s| Box::pin(folders::list(s))).await
    }

    // `retry`: `run` is trying again after the connection dropped.

    async fn create_folder(&self, parent_id: Option<&str>, name: &str) -> Result<String> {
        let (parent, name) = (parent_id.map(str::to_string), name.to_string());
        let mut attempts = 0;
        self.run(LIST_TIMEOUT, |s| {
            attempts += 1;
            let (parent, name, retry) = (parent.clone(), name.clone(), attempts > 1);
            Box::pin(async move { folders::create(s, parent.as_deref(), &name, retry).await })
        })
        .await
    }

    async fn rename_folder(&self, folder_id: &str, name: &str) -> Result<String> {
        let (path, name) = (folder_id.to_string(), name.to_string());
        let mut attempts = 0;
        self.run(LIST_TIMEOUT, |s| {
            attempts += 1;
            let (path, name, retry) = (path.clone(), name.clone(), attempts > 1);
            Box::pin(async move { folders::rename(s, &path, &name, retry).await })
        })
        .await
    }

    async fn move_folder(&self, folder_id: &str, parent_id: Option<&str>) -> Result<String> {
        let (path, parent) = (folder_id.to_string(), parent_id.map(str::to_string));
        let mut attempts = 0;
        self.run(LIST_TIMEOUT, |s| {
            attempts += 1;
            let (path, parent, retry) = (path.clone(), parent.clone(), attempts > 1);
            Box::pin(async move { folders::move_to(s, &path, parent.as_deref(), retry).await })
        })
        .await
    }

    /// On a connection of its own: moving a big folder's mail to Trash can
    /// take minutes, and the account's other actions shouldn't wait.
    async fn delete_folder(&self, folder_id: &str, trash_id: Option<&str>) -> Result<()> {
        let mut session = self.connect().await?;
        let result = tokio::time::timeout(DELETE_FOLDER_TIMEOUT, folders::delete(&mut session, folder_id, trash_id))
            .await
            .unwrap_or_else(|_| {
                Err(anyhow!(MailError::Network("The mail server didn't finish deleting the folder in time".into())))
            });
        let _ = tokio::time::timeout(Duration::from_secs(2), session.logout()).await;
        result.map_err(pool::classify)
    }

    async fn sync_folder(&self, req: SyncRequest<'_>, sink: &mut dyn SyncSink) -> Result<serde_json::Value> {
        let mut lease = self.sync.lease(|| self.connect()).await?;
        let result = sync::sync_folder(lease.session(), req, sink).await;
        match &result {
            Ok(_) => lease.ok(),
            Err(e) => lease.settle(e),
        }
        result.map_err(pool::classify)
    }

    async fn fetch_body(&self, msg: &MessageRef) -> Result<FetchedBody> {
        let parsed = parse_message(&self.download(msg).await?)?;
        Ok(FetchedBody {
            body:          parsed.body,
            inline_images: parsed.inline_images,
            attachments:   Some(file_list(&parsed.files)),
            calendar:      parsed.calendar,
        })
    }

    async fn calendar_part(&self, msg: &MessageRef) -> Result<Option<String>> {
        Ok(parse_message(&self.download(msg).await?)?.calendar)
    }

    async fn fetch_attachments(&self, msg: &MessageRef) -> Result<Vec<tokushi_core::provider::FileAttachment>> {
        parse_attachments(&self.download(msg).await?)
    }

    async fn list_attachments(&self, msg: &MessageRef) -> Result<Vec<MessageAttachment>> {
        Ok(file_list(&parse_attachments(&self.download(msg).await?)?))
    }

    async fn fetch_raw(&self, msg: &MessageRef) -> Result<Vec<u8>> {
        self.download(msg).await
    }

    /// Downloads the whole message: the id is the file's position in it.
    async fn fetch_attachment(&self, msg: &MessageRef, attachment_id: &str) -> Result<Vec<u8>> {
        let files = parse_attachments(&self.download(msg).await?)?;
        attachment_id
            .parse::<usize>()
            .ok()
            .and_then(|i| files.into_iter().nth(i))
            .map(|f| f.data)
            .ok_or_else(|| anyhow!(MailError::NotFound("The attachment wasn't found in the message".into())))
    }

    /// Messages received before `before`'s day (or on it, if not cached yet),
    /// newest first by UID.
    async fn fetch_older(&self, folder_id: &str, before: &str, known: &HashSet<String>, limit: u32) -> Result<Vec<RemoteMessage>> {
        let day = chrono::DateTime::parse_from_rfc3339(before)
            .map(|d| d.with_timezone(&chrono::Utc).date_naive())
            .unwrap_or_else(|_| chrono::Utc::now().date_naive());
        // BEFORE is by day and exclusive: include that day; cached ones are skipped.
        let criteria = format!("BEFORE {}", sync::imap_date(day + chrono::Days::new(1)));
        let folder = folder_id.to_string();
        let found = self
            .run(LIST_TIMEOUT, |s| {
                let (folder, criteria) = (folder.clone(), criteria.clone());
                Box::pin(async move {
                    s.select(&folder).await.context("SELECT")?;
                    Ok(s.uid_search(&criteria).await.context("UID SEARCH")?)
                })
            })
            .await?;
        let mut uids: Vec<u32> = found.into_iter().filter(|uid| !known.contains(&uid.to_string())).collect();
        uids.sort_unstable_by(|a, b| b.cmp(a));
        uids.truncate(limit as usize);
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        let set = sync::compress_uids(uids);
        self.run(FETCH_TIMEOUT, |s| {
            let (folder, set) = (folder.clone(), set.clone());
            Box::pin(async move {
                let mailbox = s.select(&folder).await.context("SELECT")?;
                let keywords = mailbox.permanent_flags.iter().any(|f| matches!(f, async_imap::types::Flag::MayCreate));
                sync::fetch_meta(s, &set, keywords).await
            })
        })
        .await
    }

    async fn set_flag(&self, msg: &MessageRef, change: FlagChange) -> Result<()> {
        let (folder, uid) = (msg.folder_id.clone(), parse_uid(msg)?);
        let ops: Vec<(&'static str, bool)> = match change {
            FlagChange::Read(v)      => vec![("\\Seen", v)],
            FlagChange::Flagged(v)   => vec![("\\Flagged", v)],
            FlagChange::Pinned(v)    => vec![("$Pinned", v)],
            // Outlook clears the follow-up flag when completing.
            FlagChange::Completed(true)  => vec![("\\Flagged", false), ("$FollowUpComplete", true)],
            FlagChange::Completed(false) => vec![("$FollowUpComplete", false)],
        };
        self.run(WRITE_TIMEOUT, |s| {
            let (folder, ops) = (folder.clone(), ops.clone());
            Box::pin(async move {
                s.select(&folder).await.context("SELECT")?;
                for (flag, add) in ops {
                    store_flag(s, uid, flag, add).await?;
                }
                Ok(())
            })
        })
        .await
    }

    /// One command for the whole folder, so progress is just before and after.
    async fn mark_folder_read(&self, folder_id: &str, job: &dyn JobProgress) -> Result<()> {
        let folder = folder_id.to_string();
        let total = self
            .run(MARK_READ_TIMEOUT, |s| {
                let folder = folder.clone();
                Box::pin(async move {
                    let mailbox = s.select(&folder).await.context("SELECT")?;
                    if mailbox.exists == 0 {
                        return Ok(0);
                    }
                    let responses = s
                        .uid_store("1:*", "+FLAGS.SILENT (\\Seen)")
                        .await
                        .context("UID STORE")?
                        .collect::<Vec<_>>()
                        .await;
                    for r in responses {
                        r.context("UID STORE")?;
                    }
                    Ok(mailbox.exists)
                })
            })
            .await?;
        job.report(total, total);
        Ok(())
    }

    /// The new UID isn't reported (no COPYUID from async-imap), so `None`.
    async fn move_message(&self, msg: &MessageRef, to_folder_id: &str) -> Result<Option<String>> {
        let (folder, uid, dest) = (msg.folder_id.clone(), parse_uid(msg)?, to_folder_id.to_string());
        self.run(WRITE_TIMEOUT, |s| {
            let (folder, dest) = (folder.clone(), dest.clone());
            Box::pin(async move {
                s.select(&folder).await.context("SELECT")?;
                move_uid(s, uid, &dest).await
            })
        })
        .await?;
        Ok(None)
    }

    /// Junk keywords (RFC 9051 `$Junk`, `$NotJunk`, `$Phishing`) where the
    /// folder takes them, then the move, which is what server filters
    /// (Gmail, Zoho, Dovecot) learn from.
    async fn report_message(&self, msg: &MessageRef, kind: ReportKind, to_folder_id: &str) -> Result<Reported> {
        let (folder, uid, dest) = (msg.folder_id.clone(), parse_uid(msg)?, to_folder_id.to_string());
        let (add, remove) = match kind {
            ReportKind::Junk     => ("$Junk", "$NotJunk"),
            ReportKind::Phishing => ("$Junk $Phishing", "$NotJunk"),
            ReportKind::NotJunk  => ("$NotJunk", "$Junk $Phishing"),
        };
        self.run(WRITE_TIMEOUT, |s| {
            let (folder, dest) = (folder.clone(), dest.clone());
            Box::pin(async move {
                let mailbox = s.select(&folder).await.context("SELECT")?;
                if mailbox.permanent_flags.iter().any(|f| matches!(f, async_imap::types::Flag::MayCreate)) {
                    // Only a hint for the filter: a server that refuses the
                    // keywords still gets the move.
                    for (flags, on) in [(add, true), (remove, false)] {
                        if let Err(e) = store_flag(s, uid, flags, on).await {
                            tracing::debug!(error = %format!("{e:#}"), flags, "couldn't store junk keywords");
                        }
                    }
                }
                if folder != dest {
                    move_uid(s, uid, &dest).await?;
                }
                Ok(())
            })
        })
        .await?;
        let remote_id = (msg.folder_id == to_folder_id).then(|| msg.remote_id.clone());
        Ok(Reported { folder_id: to_folder_id.to_string(), remote_id })
    }

    /// Tags as keywords where the folder accepts new ones; otherwise they
    /// stay local.
    async fn set_tags(&self, msg: &MessageRef, tags: &[String]) -> Result<()> {
        let (folder, uid, want) = (msg.folder_id.clone(), parse_uid(msg)?, tags.to_vec());
        self.run(WRITE_TIMEOUT, |s| {
            let (folder, want) = (folder.clone(), want.clone());
            Box::pin(async move {
                let mailbox = s.select(&folder).await.context("SELECT")?;
                if !mailbox.permanent_flags.iter().any(|f| matches!(f, async_imap::types::Flag::MayCreate)) {
                    return Ok(());
                }
                let fetches = s
                    .uid_fetch(uid.to_string(), "(UID FLAGS)")
                    .await
                    .context("UID FETCH FLAGS")?
                    .collect::<Vec<_>>()
                    .await;
                let mut have = Vec::new();
                for fetch in fetches {
                    let fetch = fetch.context("UID FETCH FLAGS")?;
                    if fetch.uid == Some(uid) {
                        have = tag_keywords(fetch.flags());
                    }
                }
                let remove: Vec<&str> =
                    have.iter().filter(|(tag, _)| !want.contains(tag)).map(|(_, kw)| kw.as_str()).collect();
                let add: Vec<String> = want
                    .iter()
                    .filter(|tag| !have.iter().any(|(t, _)| t == *tag))
                    .map(|tag| tag_to_keyword(tag))
                    .collect();
                if !remove.is_empty() {
                    store_flag(s, uid, &remove.join(" "), false).await?;
                }
                if !add.is_empty() {
                    store_flag(s, uid, &add.join(" "), true).await?;
                }
                Ok(())
            })
        })
        .await
    }

    async fn find_message(&self, folder_id: &str, internet_message_id: &str) -> Result<Option<String>> {
        let folder = folder_id.to_string();
        // Quote for IMAP; Message-IDs don't contain quotes or backslashes.
        let mid = internet_message_id.replace(['"', '\\'], "");
        let uids = self
            .run(LIST_TIMEOUT, |s| {
                let (folder, mid) = (folder.clone(), mid.clone());
                Box::pin(async move {
                    s.select(&folder).await.context("SELECT")?;
                    let found = s.uid_search(format!("HEADER Message-ID \"{mid}\"")).await.context("UID SEARCH")?;
                    Ok(found)
                })
            })
            .await?;
        Ok(uids.into_iter().max().map(|uid| uid.to_string()))
    }

    async fn delete_permanently(&self, msg: &MessageRef) -> Result<()> {
        let (folder, uid) = (msg.folder_id.clone(), parse_uid(msg)?);
        self.run(WRITE_TIMEOUT, |s| {
            let folder = folder.clone();
            Box::pin(async move {
                s.select(&folder).await.context("SELECT")?;
                let uidplus = s.capabilities().await.context("CAPABILITY")?.has_str("UIDPLUS");
                store_flag(s, uid, "\\Deleted", true).await?;
                expunge(s, uid, uidplus).await
            })
        })
        .await
    }

    /// The old copies (see `draft_copies`) are replaced; returns the new
    /// copy's UID when the server finds it.
    async fn save_draft(
        &self,
        drafts_folder_id: &str,
        draft_id: &str,
        remote_id: Option<&str>,
        msg: &OutgoingMessage,
    ) -> Result<Option<String>> {
        let bytes = smtp::build_message(msg)?.formatted();
        let (folder, draft_id, known) = (drafts_folder_id.to_string(), draft_id.to_string(), uid_of(remote_id));
        // Idempotent: a retry removes any copy the first attempt appended.
        let uid = self
            .run(WRITE_TIMEOUT, |s| {
                let (folder, draft_id, bytes) = (folder.clone(), draft_id.clone(), bytes.clone());
                Box::pin(async move { upsert_draft(s, &folder, &draft_id, known, &bytes).await })
            })
            .await?;
        Ok(uid.map(|uid| uid.to_string()))
    }

    async fn discard_draft(&self, drafts_folder_id: &str, draft_id: &str, remote_id: Option<&str>) -> Result<()> {
        let (folder, draft_id, known) = (drafts_folder_id.to_string(), draft_id.to_string(), uid_of(remote_id));
        self.run(WRITE_TIMEOUT, |s| {
            let (folder, draft_id) = (folder.clone(), draft_id.clone());
            Box::pin(async move {
                s.select(&folder).await.context("SELECT")?;
                let uids = draft_copies(s, &draft_id, known).await?;
                delete_uids(s, uids).await
            })
        })
        .await
    }

    async fn trash_draft(&self, drafts: &str, trash: &str, draft_id: &str, remote_id: Option<&str>) -> Result<Option<String>> {
        self.move_draft(drafts, trash, draft_id, remote_id).await
    }

    async fn untrash_draft(&self, trash: &str, drafts: &str, draft_id: &str, remote_id: Option<&str>) -> Result<Option<String>> {
        self.move_draft(trash, drafts, draft_id, remote_id).await
    }

    async fn send(&self, msg: &OutgoingMessage, _draft_remote_id: Option<&str>) -> Result<()> {
        let credential = self.credentials.credential().await?;
        let sent = smtp::send(&self.config.smtp, &self.config.username, &credential, msg).await?;
        if !smtp::files_sent_mail(&self.config.smtp.host) {
            // The message has gone: an error now would have it sent again.
            if let Err(e) = self.file_sent(sent).await {
                tracing::warn!(error = %format!("{e:#}"), "couldn't put a sent message in the Sent folder");
            }
        }
        Ok(())
    }

    fn supports_push(&self) -> bool {
        true
    }

    async fn wait_for_change(&self, folder_id: &str) -> Result<bool> {
        let mut state = self.push.lock().await;
        idle::wait(&mut state, folder_id, || self.connect()).await.map_err(pool::classify)
    }

    async fn close(&self) {
        self.ui.close().await;
        self.sync.close().await;
        // Locked means a wait is in flight; its task is being stopped, and
        // the connection closes with it.
        if let Ok(mut push) = self.push.try_lock() {
            if let Some(mut session) = push.take_session() {
                let _ = tokio::time::timeout(Duration::from_secs(2), session.logout()).await;
            }
        }
    }
}

impl ImapProvider {
    /// Put a sent message in the Sent folder, as SMTP alone leaves no copy.
    async fn file_sent(&self, sent: smtp::Sent) -> Result<()> {
        let sent = Arc::new(sent);
        self.run(UPLOAD_TIMEOUT, |s| {
            let sent = sent.clone();
            Box::pin(async move { file_sent(s, &sent.message_id, &sent.copy).await })
        })
        .await
    }

    /// Move a draft's server copies (see `draft_copies`) from one folder to
    /// another, returning the copy's UID there when the server finds it.
    async fn move_draft(&self, from: &str, to: &str, draft_id: &str, remote_id: Option<&str>) -> Result<Option<String>> {
        let (from, to, draft_id, known) = (from.to_string(), to.to_string(), draft_id.to_string(), uid_of(remote_id));
        let uid = self
            .run(WRITE_TIMEOUT, |s| {
                let (from, to, draft_id) = (from.clone(), to.clone(), draft_id.clone());
                Box::pin(async move {
                    s.select(&from).await.context("SELECT")?;
                    for uid in draft_copies(s, &draft_id, known).await? {
                        move_uid(s, uid, &to).await?;
                    }
                    s.select(&to).await.context("SELECT")?;
                    Ok(newest_copy(s, &draft_id).await)
                })
            })
            .await?;
        Ok(uid.map(|uid| uid.to_string()))
    }

    /// The whole raw message.
    async fn download(&self, msg: &MessageRef) -> Result<Vec<u8>> {
        let (folder, uid) = (msg.folder_id.clone(), parse_uid(msg)?);
        for attempt in 0..2 {
            if attempt > 0 {
                // A long-lived session can keep an old view of a folder and
                // miss mail that arrived since, however often it's selected
                // again (seen with Zoho; a new connection sees it).  Replace
                // the connection before calling the message gone.
                tracing::debug!(folder, uid, "message not returned; asking on a new connection");
                self.ui.close().await;
            }
            let raw = self
                .run(FETCH_TIMEOUT, |s| {
                    let folder = folder.clone();
                    Box::pin(async move { download_raw(s, &folder, uid).await })
                })
                .await?;
            if let Some(raw) = raw {
                return Ok(raw);
            }
        }
        Err(anyhow!(MailError::NotFound("Message not found. It may have been moved or deleted.".into())))
    }
}

/// A draft's server copy as `save_draft` returned it (a UID).
fn uid_of(remote_id: Option<&str>) -> Option<u32> {
    remote_id.and_then(|id| id.parse().ok())
}

fn parse_uid(msg: &MessageRef) -> Result<u32> {
    msg.remote_id
        .parse()
        .map_err(|_| anyhow!(MailError::Invalid(format!("Not an IMAP UID: {}", msg.remote_id))))
}

// ── IMAP operations ──────────────────────────────────────────────────────────

/// The raw message, or `None` if the server didn't return it.
async fn download_raw(session: &mut ImapSession, folder: &str, uid: u32) -> Result<Option<Vec<u8>>> {
    session.select(folder).await.context("SELECT")?;
    // PEEK: opening a message must not set \Seen; read state is written explicitly.
    let fetches = session
        .uid_fetch(uid.to_string(), "BODY.PEEK[]")
        .await
        .context("UID FETCH BODY")?
        .collect::<Vec<_>>()
        .await
        .into_iter()
        .collect::<Result<Vec<_>, _>>()
        .context("UID FETCH BODY")?;
    Ok(fetches.into_iter().find(|f| f.uid == Some(uid)).map(|f| f.body().map(<[u8]>::to_vec).unwrap_or_default()))
}

async fn store_flag<T: Stream>(session: &mut Session<T>, uid: u32, flag: &str, add: bool) -> Result<()> {
    let op = if add { "+FLAGS.SILENT" } else { "-FLAGS.SILENT" };
    let responses = session
        .uid_store(uid.to_string(), format!("{op} ({flag})"))
        .await
        .context("UID STORE")?
        .collect::<Vec<_>>()
        .await;
    for r in responses {
        r.context("UID STORE")?;
    }
    Ok(())
}

/// Put a sent message in the Sent folder, read, unless it's there already:
/// the server files sent mail itself, or an earlier attempt got that far
/// before the connection dropped.
async fn file_sent<T: Stream>(session: &mut Session<T>, message_id: &str, message: &[u8]) -> Result<()> {
    let folder = folders::sent(session).await?.ok_or_else(|| anyhow!("The account has no Sent folder"))?;
    session.select(&folder).await.context("SELECT")?;
    let mut uid = uid_by_message_id(session, message_id).await;
    if uid.is_none() {
        session.append(&folder, message).await.context("APPEND")?;
        // async-imap's APPEND takes no flags, and passes over a refusal
        // (such as a full mailbox): find the copy, then mark it.
        uid = uid_by_message_id(session, message_id).await;
    }
    let uid = uid.ok_or_else(|| anyhow!("The message isn't in {folder} after APPEND"))?;
    store_flag(session, uid, "\\Seen", true).await
}

/// The newest message with this Message-ID in the selected folder, if the
/// server finds one.
async fn uid_by_message_id<T: Stream>(session: &mut Session<T>, message_id: &str) -> Option<u32> {
    match session.uid_search(format!("HEADER Message-ID \"{message_id}\"")).await {
        Ok(uids) => uids.into_iter().max(),
        Err(e) => {
            tracing::debug!(error = %e, "Message-ID search failed");
            None
        }
    }
}

/// Move a message out of the selected folder (`MOVE`, else copy, delete
/// and expunge).
async fn move_uid(session: &mut ImapSession, uid: u32, dest: &str) -> Result<()> {
    let caps = session.capabilities().await.context("CAPABILITY")?;
    if caps.has_str("MOVE") {
        session.uid_mv(uid.to_string(), dest).await.context("UID MOVE")?;
    } else {
        session.uid_copy(uid.to_string(), dest).await.context("UID COPY")?;
        store_flag(session, uid, "\\Deleted", true).await?;
        expunge(session, uid, caps.has_str("UIDPLUS")).await?;
    }
    Ok(())
}

async fn expunge(session: &mut ImapSession, uid: u32, uidplus: bool) -> Result<()> {
    if uidplus {
        let _ = session.uid_expunge(uid.to_string()).await.context("UID EXPUNGE")?.collect::<Vec<_>>().await;
    } else {
        // Without UIDPLUS this removes every \Deleted message in the folder.
        let _ = session.expunge().await.context("EXPUNGE")?.collect::<Vec<_>>().await;
    }
    Ok(())
}

/// Delete messages in the selected folder (the Drafts folder: without
/// UIDPLUS every `\Deleted` message there is expunged).
async fn delete_uids(session: &mut ImapSession, uids: HashSet<u32>) -> Result<()> {
    if uids.is_empty() {
        return Ok(());
    }
    let set = crate::sync::compress_uids(uids);
    let responses = session
        .uid_store(&set, "+FLAGS.SILENT (\\Deleted)")
        .await
        .context("UID STORE")?
        .collect::<Vec<_>>()
        .await;
    for r in responses {
        r.context("UID STORE")?;
    }
    if session.capabilities().await.context("CAPABILITY")?.has_str("UIDPLUS") {
        let _ = session.uid_expunge(&set).await.context("UID EXPUNGE")?.collect::<Vec<_>>().await;
    } else {
        let _ = session.expunge().await.context("EXPUNGE")?.collect::<Vec<_>>().await;
    }
    Ok(())
}

/// A draft's copies in the selected folder: the ones carrying its
/// `X-Draft-Id`, and `known`, the UID it's remembered by (the copy a draft
/// taken over from elsewhere came from carries another app's header, or
/// none).
async fn draft_copies(session: &mut ImapSession, draft_id: &str, known: Option<u32>) -> Result<HashSet<u32>> {
    let mut uids = match session.uid_search(format!("HEADER X-Draft-Id {draft_id}")).await {
        Ok(uids) => uids,
        // Some servers don't support HEADER search: the known copy, then.
        Err(e) if known.is_some() => {
            tracing::debug!(error = %e, "draft search failed");
            HashSet::new()
        }
        Err(e) => return Err(e).context("UID SEARCH"),
    };
    uids.extend(known);
    Ok(uids)
}

/// The newest copy of a draft in the selected folder (by its `X-Draft-Id`),
/// if the server finds one.
async fn newest_copy(session: &mut ImapSession, draft_id: &str) -> Option<u32> {
    match session.uid_search(format!("HEADER X-Draft-Id {draft_id}")).await {
        Ok(uids) => uids.into_iter().max(),
        Err(e) => {
            tracing::debug!(error = %e, "draft search failed");
            None
        }
    }
}

/// Replace the server copy of a draft: delete its copies (see
/// `draft_copies`), then APPEND the new version.  Returns the new copy's
/// UID when the server finds it.
async fn upsert_draft(
    session: &mut ImapSession,
    folder: &str,
    draft_id: &str,
    known: Option<u32>,
    message: &[u8],
) -> Result<Option<u32>> {
    session.select(folder).await.context("SELECT")?;
    match draft_copies(session, draft_id, known).await {
        Ok(uids) => delete_uids(session, uids).await?,
        // Some servers don't support HEADER search; worst case one extra copy.
        Err(e) => tracing::debug!(error = %format!("{e:#}"), "draft search failed"),
    }
    let mut full = format!("X-Draft-Id: {draft_id}\r\n").into_bytes();
    full.extend_from_slice(message);
    session.append(folder, &full).await.context("APPEND")?;
    // async-imap's APPEND takes no flags and doesn't say the new UID: find
    // the copy, then mark it (best effort: without `\Draft` it still shows
    // in Drafts).
    let uid = newest_copy(session, draft_id).await;
    if let Some(uid) = uid {
        if let Err(e) = store_flag(session, uid, "\\Seen \\Draft", true).await {
            tracing::debug!(error = %format!("{e:#}"), "couldn't flag the draft as \\Draft");
        }
    }
    Ok(uid)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, DuplexStream};

    use super::*;

    const ID: &str = "<1@example.com>";
    const MESSAGE: &str = "Message-ID: <1@example.com>\r\nSubject: Hi\r\n\r\nHello\r\n";

    /// A server's Sent folder: each message and whether it's read.
    #[derive(Default)]
    struct Mailbox {
        folders:  Vec<&'static str>,
        messages: Vec<(String, bool)>,
        /// APPEND is refused, as when the mailbox is full.
        full:     bool,
    }

    /// Answer the commands `file_sent` uses.
    async fn serve(stream: DuplexStream, mailbox: Arc<Mutex<Mailbox>>) {
        let mut stream = BufReader::new(stream);
        stream.write_all(b"* OK ready\r\n").await.unwrap();
        let mut line = String::new();
        while stream.read_line(&mut line).await.unwrap_or(0) > 0 {
            let command = std::mem::take(&mut line);
            let (tag, command) = command.trim_end().split_once(' ').unwrap();
            let mut status = "OK done";
            let mut reply = String::new();
            if command.starts_with("LIST") {
                for name in &mailbox.lock().unwrap().folders {
                    reply += &format!("* LIST () \".\" \"{name}\"\r\n");
                }
            } else if command.starts_with("SELECT") {
                assert_eq!(command, "SELECT \"INBOX.Sent\"");
                reply = format!("* {} EXISTS\r\n", mailbox.lock().unwrap().messages.len());
            } else if let Some(id) = command.strip_prefix("UID SEARCH HEADER Message-ID ") {
                let header = format!("Message-ID: {}\r\n", id.trim_matches('"'));
                reply = "* SEARCH".into();
                for (i, (message, _)) in mailbox.lock().unwrap().messages.iter().enumerate() {
                    if message.contains(&header) {
                        reply += &format!(" {}", i + 1);
                    }
                }
                reply += "\r\n";
            } else if command.starts_with("APPEND") {
                let size = command.rsplit_once('{').unwrap().1.trim_end_matches('}').parse().unwrap();
                stream.write_all(b"+ go on\r\n").await.unwrap();
                let mut message = vec![0; size];
                stream.read_exact(&mut message).await.unwrap();
                stream.read_line(&mut line).await.unwrap();
                line.clear();
                let mut mailbox = mailbox.lock().unwrap();
                if mailbox.full {
                    status = "NO [OVERQUOTA] full";
                } else {
                    mailbox.messages.push((String::from_utf8(message).unwrap(), false));
                    reply = format!("* {} EXISTS\r\n", mailbox.messages.len());
                }
            } else if let Some(rest) = command.strip_prefix("UID STORE ") {
                let (uid, flags) = rest.split_once(' ').unwrap();
                assert_eq!(flags, "+FLAGS.SILENT (\\Seen)");
                mailbox.lock().unwrap().messages[uid.parse::<usize>().unwrap() - 1].1 = true;
            } else {
                assert!(command.starts_with("LOGIN"), "unexpected: {command}");
            }
            stream.write_all(format!("{reply}{tag} {status}\r\n").as_bytes()).await.unwrap();
        }
    }

    /// `file_sent` `times` over against `mailbox`: the last result, and the folder after.
    async fn file(mailbox: Mailbox, times: usize) -> (Result<()>, Vec<(String, bool)>) {
        let mailbox = Arc::new(Mutex::new(mailbox));
        let (ours, theirs) = tokio::io::duplex(64 * 1024);
        tokio::spawn(serve(theirs, mailbox.clone()));
        let mut client = async_imap::Client::new(ours);
        client.read_response().await.unwrap().unwrap();
        let mut session = client.login("me", "x").await.map_err(|(e, _)| e).unwrap();
        let mut result = Ok(());
        for _ in 0..times {
            result = file_sent(&mut session, ID, MESSAGE.as_bytes()).await;
        }
        let messages = mailbox.lock().unwrap().messages.clone();
        (result, messages)
    }

    #[tokio::test]
    async fn sent_mail_is_filed_once_and_read() {
        let old = ("Message-ID: <0@example.com>\r\n\r\nOld\r\n".to_string(), false);
        let mailbox = Mailbox { folders: vec!["INBOX", "INBOX.Sent"], messages: vec![old.clone()], full: false };
        let (result, messages) = file(mailbox, 2).await;
        result.unwrap();
        assert_eq!(messages, [old, (MESSAGE.to_string(), true)]);
    }

    #[tokio::test]
    async fn a_copy_the_server_filed_is_enough() {
        let theirs = format!("Received: by mx\r\n{MESSAGE}");
        let mailbox = Mailbox { folders: vec!["INBOX.Sent"], messages: vec![(theirs.clone(), true)], full: false };
        let (result, messages) = file(mailbox, 1).await;
        result.unwrap();
        assert_eq!(messages, [(theirs, true)]);
    }

    #[tokio::test]
    async fn a_copy_that_cannot_be_filed_is_an_error() {
        let (result, messages) = file(Mailbox { folders: vec!["INBOX.Sent"], full: true, ..Default::default() }, 1).await;
        assert!(result.unwrap_err().to_string().contains("INBOX.Sent"));
        assert!(messages.is_empty());

        let (result, _) = file(Mailbox { folders: vec!["INBOX"], ..Default::default() }, 1).await;
        assert!(result.unwrap_err().to_string().contains("no Sent folder"));
    }
}
