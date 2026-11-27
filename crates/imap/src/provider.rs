//! [`MailProvider`] over IMAP (reading, flags, moves, drafts) and SMTP (sending).

use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use futures::StreamExt;
use tokushi_core::account::ServerConfig;
use tokushi_core::provider::{
    CredentialSource, FetchedBody, FlagChange, MailProvider, MessageRef, OutgoingMessage, SyncRequest, SyncSink,
};
use tokushi_core::types::Folder;
use tokushi_core::MailError;

use crate::conn::{self, ImapSession};
use crate::keywords::{tag_keywords, tag_to_keyword};
use crate::parse::{detect_special_use, parse_attachments, parse_body_with_images};
use crate::pool::{self, ConnSlot};
use crate::{smtp, sync};

const LIST_TIMEOUT:  Duration = Duration::from_secs(30);
const FETCH_TIMEOUT: Duration = Duration::from_secs(60);
const WRITE_TIMEOUT: Duration = Duration::from_secs(20);

pub struct ImapProvider {
    config:      ServerConfig,
    credentials: Arc<dyn CredentialSource>,
    /// On-demand UI operations.
    ui:          ConnSlot,
    /// Background sync, so a long download never blocks the UI.
    sync:        ConnSlot,
}

impl ImapProvider {
    pub fn new(config: ServerConfig, credentials: Arc<dyn CredentialSource>) -> Self {
        Self { config, credentials, ui: ConnSlot::default(), sync: ConnSlot::default() }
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
        self.run(LIST_TIMEOUT, |s| Box::pin(list_folders(s))).await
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
        let (folder, uid) = (msg.folder_id.clone(), parse_uid(msg)?);
        let raw = self
            .run(FETCH_TIMEOUT, |s| {
                let folder = folder.clone();
                Box::pin(async move { download_raw(s, &folder, uid).await })
            })
            .await?;
        let (body, inline_images) = parse_body_with_images(&raw)?;
        Ok(FetchedBody { body, inline_images })
    }

    async fn fetch_attachments(&self, msg: &MessageRef) -> Result<Vec<tokushi_core::provider::FileAttachment>> {
        let (folder, uid) = (msg.folder_id.clone(), parse_uid(msg)?);
        let raw = self
            .run(FETCH_TIMEOUT, |s| {
                let folder = folder.clone();
                Box::pin(async move { download_raw(s, &folder, uid).await })
            })
            .await?;
        parse_attachments(&raw)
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

    async fn mark_folder_read(&self, folder_id: &str) -> Result<()> {
        let folder = folder_id.to_string();
        self.run(WRITE_TIMEOUT, |s| {
            let folder = folder.clone();
            Box::pin(async move {
                let mailbox = s.select(&folder).await.context("SELECT")?;
                if mailbox.exists == 0 {
                    return Ok(());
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
                Ok(())
            })
        })
        .await
    }

    /// The new UID isn't reported (no COPYUID from async-imap), so `None`.
    async fn move_message(&self, msg: &MessageRef, to_folder_id: &str) -> Result<Option<String>> {
        let (folder, uid, dest) = (msg.folder_id.clone(), parse_uid(msg)?, to_folder_id.to_string());
        self.run(WRITE_TIMEOUT, |s| {
            let (folder, dest) = (folder.clone(), dest.clone());
            Box::pin(async move {
                s.select(&folder).await.context("SELECT")?;
                let caps = s.capabilities().await.context("CAPABILITY")?;
                if caps.has_str("MOVE") {
                    s.uid_mv(uid.to_string(), &dest).await.context("UID MOVE")?;
                } else {
                    s.uid_copy(uid.to_string(), &dest).await.context("UID COPY")?;
                    store_flag(s, uid, "\\Deleted", true).await?;
                    expunge(s, uid, caps.has_str("UIDPLUS")).await?;
                }
                Ok(())
            })
        })
        .await?;
        Ok(None)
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

    /// Drafts are found by their `X-Draft-Id` header, so no remote id is kept.
    async fn save_draft(
        &self,
        drafts_folder_id: &str,
        draft_id: &str,
        _remote_id: Option<&str>,
        msg: &OutgoingMessage,
    ) -> Result<Option<String>> {
        let bytes = smtp::build_message(msg)?.formatted();
        let (folder, draft_id) = (drafts_folder_id.to_string(), draft_id.to_string());
        // Idempotent: a retry removes any copy the first attempt appended.
        self.run(WRITE_TIMEOUT, |s| {
            let (folder, draft_id, bytes) = (folder.clone(), draft_id.clone(), bytes.clone());
            Box::pin(async move { upsert_draft(s, &folder, &draft_id, &bytes).await })
        })
        .await?;
        Ok(None)
    }

    async fn send(&self, msg: &OutgoingMessage, _draft_remote_id: Option<&str>) -> Result<()> {
        let credential = self.credentials.credential().await?;
        smtp::send(&self.config.smtp, &self.config.username, &credential, msg).await
    }

    async fn close(&self) {
        self.ui.close().await;
        self.sync.close().await;
    }
}

fn parse_uid(msg: &MessageRef) -> Result<u32> {
    msg.remote_id
        .parse()
        .map_err(|_| anyhow!(MailError::Invalid(format!("Not an IMAP UID: {}", msg.remote_id))))
}

// ── IMAP operations ──────────────────────────────────────────────────────────

async fn list_folders(session: &mut ImapSession) -> Result<Vec<Folder>> {
    // Propagate per-item errors: callers prune folders missing from this list,
    // so a silently truncated list would delete real folders from the cache.
    let names = session
        .list(Some(""), Some("*"))
        .await
        .context("LIST")?
        .collect::<Vec<_>>()
        .await
        .into_iter()
        .collect::<Result<Vec<_>, _>>()
        .context("LIST")?;
    Ok(names
        .into_iter()
        .map(|name| Folder {
            id:          name.name().to_string(),
            name:        name.name().to_string(),
            delimiter:   name.delimiter().map(|c| c.to_string()),
            special_use: detect_special_use(name.name(), name.attributes()),
            unread_count: None,
        })
        .collect())
}

async fn download_raw(session: &mut ImapSession, folder: &str, uid: u32) -> Result<Vec<u8>> {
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
    let fetch = fetches
        .into_iter()
        .find(|f| f.uid == Some(uid))
        .ok_or_else(|| anyhow!(MailError::NotFound("Message not found. It may have been moved or deleted.".into())))?;
    Ok(fetch.body().map(<[u8]>::to_vec).unwrap_or_default())
}

async fn store_flag(session: &mut ImapSession, uid: u32, flag: &str, add: bool) -> Result<()> {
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

async fn expunge(session: &mut ImapSession, uid: u32, uidplus: bool) -> Result<()> {
    if uidplus {
        let _ = session.uid_expunge(uid.to_string()).await.context("UID EXPUNGE")?.collect::<Vec<_>>().await;
    } else {
        // Without UIDPLUS this removes every \Deleted message in the folder.
        let _ = session.expunge().await.context("EXPUNGE")?.collect::<Vec<_>>().await;
    }
    Ok(())
}

/// Replace the server copy of a draft: delete messages carrying our
/// `X-Draft-Id`, then APPEND the new version.
async fn upsert_draft(session: &mut ImapSession, folder: &str, draft_id: &str, message: &[u8]) -> Result<()> {
    session.select(folder).await.context("SELECT")?;
    match session.uid_search(format!("HEADER X-Draft-Id {draft_id}")).await {
        Ok(uids) if !uids.is_empty() => {
            let set = crate::sync::compress_uids(uids);
            let _ = session
                .uid_store(&set, "+FLAGS.SILENT (\\Deleted)")
                .await
                .context("UID STORE")?
                .collect::<Vec<_>>()
                .await;
            let _ = session.expunge().await.context("EXPUNGE")?.collect::<Vec<_>>().await;
        }
        Ok(_) => {}
        // Some servers don't support HEADER search; worst case one extra copy.
        Err(e) => tracing::debug!(error = %e, "draft search failed"),
    }
    let mut full = format!("X-Draft-Id: {draft_id}\r\n").into_bytes();
    full.extend_from_slice(message);
    session.append(folder, &full).await.context("APPEND")?;
    Ok(())
}
