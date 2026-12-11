//! Demo mode: fictional accounts served by an in-memory mail server, for
//! screenshots without anyone's real mail.  `npm run demo` builds the app
//! with the `demo` feature and its own app identifier (so its own database);
//! release builds never include this crate.
//!
//! The mail lives in [`DemoProvider`]: reading, flags, tags, moves, deletes,
//! drafts and sending all work, and are forgotten when the app quits.  Each
//! launch re-dates the messages relative to now, so "Today" stays today.
//! The Outlook account also has calendars ([`calendar::DemoCalendar`]).

mod art;
mod calendar;
mod data;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use tokushi_core::account::{preset_config, Account, ProviderKind, SyncLookback, SyncMode, SyncSettings};
use tokushi_core::provider::{
    FetchedBody, FileAttachment, FlagChange, JobProgress, MailProvider, MessageRef, OutgoingMessage, RemoteMessage,
    SyncRequest, SyncSink,
};
use tokushi_core::secrets::SecretStore;
use tokushi_core::service::ProviderFactory;
use tokushi_core::store::Store;
use tokushi_core::types::{Folder, MessageAttachment, MessageBody, TagDefinition};
use tokushi_core::MailError;

pub use data::ACCOUNTS;

/// Add the demo accounts to an empty database.
pub async fn seed(store: &Store) -> Result<()> {
    if !store.accounts().await?.is_empty() {
        return Ok(());
    }
    for a in ACCOUNTS {
        let mut config = preset_config(a.kind);
        config.username = a.email.to_string();
        store
            .insert_account(&Account {
                id: a.id.to_string(),
                email: a.email.to_string(),
                display_name: a.name.to_string(),
                provider: a.kind,
                config,
                label: None,
                use_mail: true,
                use_calendar: true,
            })
            .await?;
        store
            .set_sync_settings(&SyncSettings {
                account_id:    a.id.to_string(),
                sync_lookback: SyncLookback::ThreeMonths,
                sync_mode:     SyncMode::ThirtyMin,
            })
            .await?;
    }
    Ok(())
}

/// Every account, including ones added in the demo, gets a [`DemoProvider`].
pub struct DemoFactory;

impl ProviderFactory for DemoFactory {
    fn create(&self, account: &Account) -> Result<Arc<dyn MailProvider>> {
        Ok(Arc::new(DemoProvider::new(&account.id, account.provider)))
    }
}

/// Keeps secrets in memory, so the demo never touches the system keyring.
#[derive(Default)]
pub struct MemorySecrets(Mutex<HashMap<String, String>>);

#[async_trait]
impl SecretStore for MemorySecrets {
    async fn get(&self, key: &str) -> Result<Option<String>> {
        Ok(self.0.lock().unwrap().get(key).cloned())
    }
    async fn set(&self, key: &str, value: &str) -> Result<()> {
        self.0.lock().unwrap().insert(key.into(), value.into());
        Ok(())
    }
    async fn delete(&self, key: &str) -> Result<()> {
        self.0.lock().unwrap().remove(key);
        Ok(())
    }
}

// ── The fake server ──────────────────────────────────────────────────────────

pub(crate) struct DemoFile {
    pub name:         String,
    pub content_type: String,
    pub data:         Vec<u8>,
}

pub(crate) struct Msg {
    pub meta:   RemoteMessage,
    pub html:   String,
    pub files:  Vec<DemoFile>,
    /// Inline images: `cid` → `data:` URI.
    pub inline: HashMap<String, String>,
}

struct Mailbox {
    folders:  Vec<Folder>,
    messages: HashMap<String, Vec<Msg>>,
    next_id:  u32,
    /// Folders already sent in full this session.
    refreshed: HashSet<String>,
}

impl Mailbox {
    fn find(&mut self, r: &MessageRef) -> Result<&mut Msg> {
        self.messages
            .get_mut(&r.folder_id)
            .and_then(|list| list.iter_mut().find(|m| m.meta.remote_id == r.remote_id))
            .ok_or_else(|| anyhow!(MailError::NotFound("Message not found".into())))
    }

    fn take(&mut self, r: &MessageRef) -> Result<Msg> {
        let list = self.messages.get_mut(&r.folder_id);
        let pos = list.as_ref().and_then(|l| l.iter().position(|m| m.meta.remote_id == r.remote_id));
        match (list, pos) {
            (Some(list), Some(pos)) => Ok(list.remove(pos)),
            _ => Err(anyhow!(MailError::NotFound("Message not found".into()))),
        }
    }

    fn folder_of(&self, special: &str) -> Option<String> {
        self.folders.iter().find(|f| f.special_use.as_deref() == Some(special)).map(|f| f.id.clone())
    }

    fn new_id(&mut self) -> String {
        self.next_id += 1;
        format!("n{}", self.next_id)
    }

    fn folder(&self, id: &str) -> Result<&Folder> {
        self.folders
            .iter()
            .find(|f| f.id == id)
            .ok_or_else(|| anyhow!(MailError::NotFound("Folder not found".into())))
    }

    /// The folder `id` and the ones below it (ids are stable, as on Graph;
    /// names are `/` paths).
    fn subtree(&self, id: &str) -> Result<Vec<String>> {
        let path = self.folder(id)?.name.clone();
        let below = format!("{path}/");
        Ok(self.folders.iter().filter(|f| f.name == path || f.name.starts_with(&below)).map(|f| f.id.clone()).collect())
    }

    /// Give folder `id` the path `to`; folders below it follow.
    fn repath(&mut self, id: &str, to: &str) -> Result<()> {
        let from = self.folder(id)?.name.clone();
        let ids = self.subtree(id)?;
        for f in self.folders.iter_mut().filter(|f| ids.contains(&f.id)) {
            f.name = format!("{to}{}", &f.name[from.len()..]);
        }
        Ok(())
    }

    fn child_path(&self, parent: Option<&str>, name: &str) -> Result<String> {
        Ok(match parent {
            Some(p) => format!("{}/{name}", self.folder(p)?.name),
            None => name.to_string(),
        })
    }
}

pub struct DemoProvider {
    mailbox:  Mutex<Mailbox>,
    tags:     Option<Vec<TagDefinition>>,
    /// Outlook accounts only: calendars arrive for other kinds in later phases.
    calendar: Option<Arc<calendar::DemoCalendar>>,
}

impl DemoProvider {
    pub fn new(account_id: &str, kind: ProviderKind) -> Self {
        let mailbox = data::mailbox(account_id);
        let mut messages: HashMap<String, Vec<Msg>> = HashMap::new();
        for (folder, msg) in mailbox.messages {
            messages.entry(folder.to_string()).or_default().push(msg);
        }
        Self {
            mailbox: Mutex::new(Mailbox { folders: mailbox.folders, messages, next_id: 0, refreshed: HashSet::new() }),
            // Tags with colours, as Outlook categories have.
            tags: (kind == ProviderKind::Outlook).then(data::tag_definitions),
            calendar: (kind == ProviderKind::Outlook).then(|| Arc::new(calendar::DemoCalendar::new(account_id))),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Mailbox> {
        self.mailbox.lock().unwrap()
    }
}

#[async_trait]
impl MailProvider for DemoProvider {
    async fn verify(&self) -> Result<()> {
        Ok(())
    }

    async fn meeting_invite(&self, msg: &MessageRef) -> Result<Option<tokushi_core::calendar::RemoteInvite>> {
        use tokushi_core::calendar::{InviteKind, RemoteInvite};
        Ok((msg.remote_id == "w16").then(|| RemoteInvite { kind: InviteKind::Request, event_id: Some("budget".into()) }))
    }

    fn calendar(&self) -> Option<Arc<dyn tokushi_core::calendar::CalendarProvider>> {
        self.calendar.clone().map(|c| c as Arc<dyn tokushi_core::calendar::CalendarProvider>)
    }

    async fn list_folders(&self) -> Result<Vec<Folder>> {
        Ok(self.lock().folders.clone())
    }

    async fn create_folder(&self, parent_id: Option<&str>, name: &str) -> Result<String> {
        let mut mb = self.lock();
        let path = mb.child_path(parent_id, name)?;
        let id = mb.new_id();
        mb.folders.push(Folder { id: id.clone(), name: path, delimiter: Some("/".into()), ..Default::default() });
        Ok(id)
    }

    async fn rename_folder(&self, folder_id: &str, name: &str) -> Result<String> {
        let mut mb = self.lock();
        let parent = mb.folder(folder_id)?.name.rsplit_once('/').map(|(p, _)| p.to_string());
        let to = parent.map_or(name.to_string(), |p| format!("{p}/{name}"));
        mb.repath(folder_id, &to)?;
        Ok(folder_id.to_string())
    }

    async fn move_folder(&self, folder_id: &str, parent_id: Option<&str>) -> Result<String> {
        let mut mb = self.lock();
        let path = mb.folder(folder_id)?.name.clone();
        let leaf = path.rsplit('/').next().unwrap_or(&path).to_string();
        let to = mb.child_path(parent_id, &leaf)?;
        mb.repath(folder_id, &to)?;
        Ok(folder_id.to_string())
    }

    /// Like Outlook: into Trash with everything in it, or gone from there.
    async fn delete_folder(&self, folder_id: &str, trash_id: Option<&str>) -> Result<()> {
        let mut mb = self.lock();
        if let Some(trash) = trash_id {
            let path = mb.folder(folder_id)?.name.clone();
            let leaf = path.rsplit('/').next().unwrap_or(&path).to_string();
            let to = mb.child_path(Some(trash), &leaf)?;
            return mb.repath(folder_id, &to);
        }
        let ids = mb.subtree(folder_id)?;
        mb.folders.retain(|f| !ids.contains(&f.id));
        for id in ids {
            mb.messages.remove(&id);
        }
        Ok(())
    }

    async fn sync_folder(&self, req: SyncRequest<'_>, sink: &mut dyn SyncSink) -> Result<serde_json::Value> {
        let folder = req.folder.id.clone();
        let (metas, first) = {
            let mut mb = self.lock();
            let metas: Vec<RemoteMessage> =
                mb.messages.get(&folder).map(|l| l.iter().map(|m| m.meta.clone()).collect()).unwrap_or_default();
            (metas, mb.refreshed.insert(folder.clone()))
        };
        let cached: HashMap<String, _> = sink.cached_flags().await?.into_iter().collect();
        let server: HashSet<&str> = metas.iter().map(|m| m.remote_id.as_str()).collect();

        // The first sync of a session sends everything (fresh dates); later
        // ones only what changed.
        let new: Vec<RemoteMessage> =
            metas.iter().filter(|m| first || !cached.contains_key(&m.remote_id)).cloned().collect();
        let flags: Vec<_> = metas
            .iter()
            .filter(|m| cached.get(&m.remote_id).is_some_and(|f| *f != m.flags))
            .map(|m| (m.remote_id.clone(), m.flags))
            .collect();
        let gone: Vec<String> = cached.keys().filter(|id| !server.contains(id.as_str())).cloned().collect();

        sink.progress(0, Some(metas.len() as u32));
        sink.upsert(new).await?;
        sink.update_flags(flags).await?;
        sink.remove(gone).await?;
        sink.set_unread_count(metas.iter().filter(|m| !m.flags.read).count() as u32).await?;
        sink.set_total_count(metas.len() as u32).await?;
        sink.progress(metas.len() as u32, Some(metas.len() as u32));
        Ok(serde_json::json!({ "demo": 1 }))
    }

    async fn fetch_body(&self, msg: &MessageRef) -> Result<FetchedBody> {
        let mut mb = self.lock();
        let m = mb.find(msg)?;
        Ok(FetchedBody {
            body:          MessageBody { html: Some(m.html.clone()), text: None },
            inline_images: m.inline.clone(),
            attachments:   Some(file_list(&m.files)),
            calendar:      None,
        })
    }

    /// A minimal source: the headers shown and the HTML body.
    async fn fetch_raw(&self, msg: &MessageRef) -> Result<Vec<u8>> {
        let mut mb = self.lock();
        let m = mb.find(msg)?;
        let source = format!(
            "From: {} <{}>\r\nSubject: {}\r\nDate: {}\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{}\r\n",
            m.meta.from_name, m.meta.from_address, m.meta.subject, m.meta.date, m.html,
        );
        Ok(source.into_bytes())
    }

    async fn list_attachments(&self, msg: &MessageRef) -> Result<Vec<MessageAttachment>> {
        Ok(file_list(&self.lock().find(msg)?.files))
    }

    async fn fetch_attachment(&self, msg: &MessageRef, attachment_id: &str) -> Result<Vec<u8>> {
        let mut mb = self.lock();
        let m = mb.find(msg)?;
        attachment_id
            .parse::<usize>()
            .ok()
            .and_then(|i| m.files.get(i))
            .map(|f| f.data.clone())
            .ok_or_else(|| anyhow!(MailError::NotFound("Attachment not found".into())))
    }

    async fn fetch_attachments(&self, msg: &MessageRef) -> Result<Vec<FileAttachment>> {
        let mut mb = self.lock();
        let m = mb.find(msg)?;
        Ok(m.files
            .iter()
            .map(|f| FileAttachment { name: f.name.clone(), content_type: f.content_type.clone(), data: f.data.clone() })
            .collect())
    }

    async fn set_flag(&self, msg: &MessageRef, change: FlagChange) -> Result<()> {
        let mut mb = self.lock();
        let flags = &mut mb.find(msg)?.meta.flags;
        match change {
            FlagChange::Read(v) => flags.read = v,
            FlagChange::Flagged(v) => flags.flagged = v,
            FlagChange::Pinned(v) => flags.pinned = v,
            FlagChange::Completed(v) => {
                flags.completed = v;
                if v {
                    flags.flagged = false;
                }
            }
        }
        Ok(())
    }

    /// One message at a time, slowly, like Outlook, so the progress shows.
    async fn mark_folder_read(&self, folder_id: &str, job: &dyn JobProgress) -> Result<()> {
        let unread: Vec<String> = self.lock().messages.get(folder_id).map_or_else(Vec::new, |list| {
            list.iter().filter(|m| !m.meta.flags.read).map(|m| m.meta.remote_id.clone()).collect()
        });
        let total = unread.len() as u32;
        for (done, remote_id) in unread.into_iter().enumerate() {
            if job.stopped() {
                return Ok(());
            }
            job.report(done as u32, total);
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            let msg = MessageRef { folder_id: folder_id.to_string(), remote_id };
            if let Ok(m) = self.lock().find(&msg) {
                m.meta.flags.read = true;
            }
        }
        job.report(total, total);
        Ok(())
    }

    async fn move_message(&self, msg: &MessageRef, to_folder_id: &str) -> Result<Option<String>> {
        let mut mb = self.lock();
        let m = mb.take(msg)?;
        let id = m.meta.remote_id.clone();
        mb.messages.entry(to_folder_id.to_string()).or_default().push(m);
        Ok(Some(id))
    }

    async fn find_message(&self, folder_id: &str, internet_message_id: &str) -> Result<Option<String>> {
        Ok(self.lock().messages.get(folder_id).and_then(|l| {
            l.iter()
                .find(|m| m.meta.internet_message_id.as_deref() == Some(internet_message_id))
                .map(|m| m.meta.remote_id.clone())
        }))
    }

    async fn set_tags(&self, msg: &MessageRef, tags: &[String]) -> Result<()> {
        self.lock().find(msg)?.meta.categories = Some(tags.to_vec());
        Ok(())
    }

    async fn tag_definitions(&self) -> Result<Option<Vec<TagDefinition>>> {
        Ok(self.tags.clone())
    }

    async fn delete_permanently(&self, msg: &MessageRef) -> Result<()> {
        self.lock().take(msg).map(|_| ())
    }

    async fn save_draft(
        &self,
        drafts_folder_id: &str,
        _draft_id: &str,
        remote_id: Option<&str>,
        msg: &OutgoingMessage,
    ) -> Result<Option<String>> {
        let mut mb = self.lock();
        if let Some(old) = remote_id {
            let _ = mb.take(&MessageRef { folder_id: drafts_folder_id.into(), remote_id: old.into() });
        }
        let id = mb.new_id();
        let mut m = outgoing(&id, msg);
        m.meta.flags.read = true;
        mb.messages.entry(drafts_folder_id.to_string()).or_default().push(m);
        Ok(Some(id))
    }

    fn sends_server_draft(&self) -> bool {
        true
    }

    async fn send(&self, msg: &OutgoingMessage, draft_remote_id: Option<&str>) -> Result<()> {
        let mut mb = self.lock();
        if let (Some(drafts), Some(id)) = (mb.folder_of("Drafts"), draft_remote_id) {
            let _ = mb.take(&MessageRef { folder_id: drafts, remote_id: id.into() });
        }
        let sent = mb.folder_of("Sent").unwrap_or_else(|| "sent".into());
        let id = mb.new_id();
        let mut m = outgoing(&id, msg);
        m.meta.flags.read = true;
        mb.messages.entry(sent).or_default().push(m);
        Ok(())
    }
}

fn file_list(files: &[DemoFile]) -> Vec<MessageAttachment> {
    files
        .iter()
        .enumerate()
        .map(|(i, f)| MessageAttachment {
            id:           i.to_string(),
            name:         f.name.clone(),
            content_type: f.content_type.clone(),
            size:         f.data.len() as u32,
        })
        .collect()
}

fn outgoing(id: &str, msg: &OutgoingMessage) -> Msg {
    let html = msg.body_html.clone().unwrap_or_else(|| format!("<pre>{}</pre>", msg.body_text));
    Msg {
        meta: RemoteMessage {
            remote_id:           id.to_string(),
            subject:             msg.subject.clone(),
            from_name:           msg.from_name.clone(),
            from_address:        msg.from_address.clone(),
            date:                tokushi_core::store::now_rfc3339(),
            flags:               Default::default(),
            has_attachments:     !msg.attachments.is_empty(),
            preview:             data::preview(&html),
            internet_message_id: Some(format!("<{id}@demo.example>")),
            categories:          None,
            conversation_id:     None,
            to:                  Some(msg.to_address.clone()),
            cc:                  Some(msg.cc_address.clone()),
        },
        html,
        inline: HashMap::new(),
        files: msg
            .attachments
            .iter()
            .map(|a| DemoFile { name: a.name.clone(), content_type: a.content_type.clone(), data: a.data.clone() })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::time::Duration;

    use tokushi_core::events::{CoreEvent, EventSink};
    use tokushi_core::sync::SyncManager;

    use super::*;

    struct NoEvents;
    impl EventSink for NoEvents {
        fn emit(&self, _: CoreEvent) {}
    }

    #[test]
    fn every_message_is_in_a_folder_with_a_unique_id() {
        for a in ACCOUNTS {
            let data = data::mailbox(a.id);
            let folders: HashSet<&str> = data.folders.iter().map(|f| f.id.as_str()).collect();
            let mut ids = HashSet::new();
            for (folder, msg) in &data.messages {
                assert!(folders.contains(folder), "{} is in unknown folder {folder}", msg.meta.remote_id);
                assert!(ids.insert(&msg.meta.remote_id), "duplicate id {}", msg.meta.remote_id);
                assert!(!msg.meta.preview.is_empty());
                assert!(msg.meta.from_address.ends_with(".example"), "{} isn't fictional", msg.meta.from_address);
                for cid in msg.html.split("cid:").skip(1).map(|r| r.split('"').next().unwrap()) {
                    assert!(msg.inline.contains_key(cid), "{} shows cid:{cid} but has no such image", msg.meta.remote_id);
                }
            }
        }
    }

    #[tokio::test]
    async fn seeds_and_syncs_into_the_store() {
        let store = Store::in_memory().await.unwrap();
        seed(&store).await.unwrap();
        seed(&store).await.unwrap(); // once only
        assert_eq!(store.accounts().await.unwrap().len(), ACCOUNTS.len());

        let sync = SyncManager::new(store.clone(), Arc::new(NoEvents));
        let provider = Arc::new(DemoProvider::new("demo-work", ProviderKind::Outlook));
        sync.start("demo-work", provider.clone()).await;
        let expected = data::mailbox("demo-work").messages.iter().filter(|(f, _)| *f == "inbox").count() as i64;
        for _ in 0..200 {
            if store.count_messages("demo-work", "inbox").await.unwrap() == expected {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(store.count_messages("demo-work", "inbox").await.unwrap(), expected);
        assert!(store.folders("demo-work").await.unwrap().iter().any(|f| f.id == "clients"));
        sync.stop("demo-work").await;

        // Moves and flags change the fake server.
        let msg = MessageRef { folder_id: "inbox".into(), remote_id: "w1".into() };
        provider.set_flag(&msg, FlagChange::Read(true)).await.unwrap();
        let moved = provider.move_message(&msg, "archive").await.unwrap();
        assert_eq!(moved.as_deref(), Some("w1"));
        assert!(provider.fetch_body(&msg).await.is_err(), "gone from the Inbox");
        let archived = MessageRef { folder_id: "archive".into(), remote_id: "w1".into() };
        assert_eq!(provider.list_attachments(&archived).await.unwrap().len(), 1);
    }
}
