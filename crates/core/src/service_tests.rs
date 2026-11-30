//! `MailService` against a fake provider (no network).

use std::sync::{Arc, Mutex};

use anyhow::Result;
use async_trait::async_trait;

use super::{MailService, ProviderFactory};
use crate::account::{preset_config, Account, ProviderKind};
use crate::error::ErrorKind;
use crate::events::{CoreEvent, EventSink};
use crate::provider::*;
use crate::secrets::MemorySecrets;
use crate::store::Store;
use crate::types::{Flags, Folder, MessageQuery, ReportKind};

struct NoEvents;

impl EventSink for NoEvents {
    fn emit(&self, _: CoreEvent) {}
}

#[derive(Default)]
struct Recorder(Mutex<Vec<CoreEvent>>);

impl EventSink for Recorder {
    fn emit(&self, event: CoreEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Recorder {
    /// `(done, total, finished, stopped, error)` of each Mark all as read event.
    fn mark_read(&self) -> Vec<(u32, u32, bool, bool, Option<String>)> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                CoreEvent::MarkReadProgress { done, total, finished, stopped, error, .. } => {
                    Some((*done, *total, *finished, *stopped, error.clone()))
                }
                _ => None,
            })
            .collect()
    }

    async fn until_finished(&self) -> (u32, u32, bool, bool, Option<String>) {
        for _ in 0..200 {
            if let Some(last) = self.mark_read().into_iter().find(|e| e.2) {
                return last;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("Mark all as read never finished");
    }
}

/// Reports land in the folder asked for unless `files_in` says otherwise
/// (Graph may file phishing elsewhere); ids change with every move.
#[derive(Default)]
struct FakeProvider {
    files_in:   Option<String>,
    send_fails: bool,
    reports:    Mutex<Vec<(String, ReportKind, String)>>,
    sent:       Mutex<Vec<OutgoingMessage>>,
    /// The server's folders, IMAP style (ids are `/` paths).
    folders:    Mutex<Vec<Folder>>,
    /// `delete_folder` calls: (folder, trash).
    deleted:    Mutex<Vec<(String, Option<String>)>>,
    /// Mark all as read goes on (1 of 10 done) until it's stopped.
    slow_mark_read: bool,
}

impl FakeProvider {
    fn with_folders(folders: &[Folder]) -> Self {
        Self { folders: Mutex::new(folders.to_vec()), ..Default::default() }
    }

    /// Folder `from` and those below it become `to...`.
    fn repath(&self, from: &str, to: &str) {
        for f in self.folders.lock().unwrap().iter_mut() {
            if let Some(rest) = f.id.strip_prefix(from).filter(|r| r.is_empty() || r.starts_with('/')) {
                f.id = format!("{to}{rest}");
                f.name = f.id.clone();
            }
        }
    }
}

#[async_trait]
impl MailProvider for FakeProvider {
    async fn verify(&self) -> Result<()> { Ok(()) }
    async fn list_folders(&self) -> Result<Vec<Folder>> { Ok(self.folders.lock().unwrap().clone()) }
    async fn create_folder(&self, parent: Option<&str>, name: &str) -> Result<String> {
        let id = parent.map_or(name.to_string(), |p| format!("{p}/{name}"));
        self.folders.lock().unwrap().push(folder(&id, None));
        Ok(id)
    }
    async fn rename_folder(&self, id: &str, name: &str) -> Result<String> {
        let to = id.rsplit_once('/').map_or(name.to_string(), |(parent, _)| format!("{parent}/{name}"));
        self.repath(id, &to);
        Ok(to)
    }
    async fn move_folder(&self, id: &str, parent: Option<&str>) -> Result<String> {
        let leaf = id.rsplit('/').next().unwrap_or(id);
        let to = parent.map_or(leaf.to_string(), |p| format!("{p}/{leaf}"));
        self.repath(id, &to);
        Ok(to)
    }
    async fn delete_folder(&self, id: &str, trash: Option<&str>) -> Result<()> {
        self.deleted.lock().unwrap().push((id.into(), trash.map(Into::into)));
        let below = format!("{id}/");
        self.folders.lock().unwrap().retain(|f| f.id != id && !f.id.starts_with(&below));
        Ok(())
    }
    async fn sync_folder(&self, _: SyncRequest<'_>, _: &mut dyn SyncSink) -> Result<serde_json::Value> {
        Ok(serde_json::json!({}))
    }
    async fn fetch_body(&self, _: &MessageRef) -> Result<FetchedBody> { unimplemented!() }
    async fn set_flag(&self, _: &MessageRef, _: FlagChange) -> Result<()> { Ok(()) }
    async fn mark_folder_read(&self, _: &str, job: &dyn JobProgress) -> Result<()> {
        while self.slow_mark_read && !job.stopped() {
            job.report(1, 10);
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        if !self.slow_mark_read {
            job.report(3, 3);
        }
        Ok(())
    }
    async fn move_message(&self, msg: &MessageRef, to: &str) -> Result<Option<String>> {
        Ok(Some(format!("{}@{to}", msg.remote_id)))
    }
    async fn report_message(&self, msg: &MessageRef, kind: ReportKind, to: &str) -> Result<Reported> {
        self.reports.lock().unwrap().push((msg.folder_id.clone(), kind, to.to_string()));
        if msg.folder_id == to {
            return Ok(Reported { folder_id: to.into(), remote_id: Some(msg.remote_id.clone()) });
        }
        let folder_id = self.files_in.clone().unwrap_or_else(|| to.to_string());
        Ok(Reported { remote_id: Some(format!("{}@{folder_id}", msg.remote_id)), folder_id })
    }
    async fn delete_permanently(&self, _: &MessageRef) -> Result<()> { Ok(()) }
    async fn save_draft(&self, _: &str, _: &str, _: Option<&str>, _: &OutgoingMessage) -> Result<Option<String>> {
        Ok(None)
    }
    async fn send(&self, msg: &OutgoingMessage, _: Option<&str>) -> Result<()> {
        if self.send_fails {
            anyhow::bail!(crate::MailError::Network("SMTP refused".into()));
        }
        self.sent.lock().unwrap().push(msg.clone());
        Ok(())
    }
    async fn fetch_raw(&self, msg: &MessageRef) -> Result<Vec<u8>> {
        Ok(format!("raw {}", msg.remote_id).into_bytes())
    }
}

struct Factory(Arc<FakeProvider>);

impl ProviderFactory for Factory {
    fn create(&self, _: &Account) -> Result<Arc<dyn MailProvider>> {
        Ok(self.0.clone())
    }
}

fn folder(id: &str, special: Option<&str>) -> Folder {
    Folder { id: id.into(), name: id.into(), delimiter: Some("/".into()), special_use: special.map(Into::into), unread_count: None, total_count: None, system: false }
}

fn remote(id: &str) -> RemoteMessage {
    RemoteMessage {
        remote_id: id.into(),
        subject: "Win a prize".into(),
        from_name: String::new(),
        from_address: "x@spam.example".into(),
        date: "2099-01-01T00:00:00+00:00".into(),
        flags: Flags::default(),
        has_attachments: false,
        preview: String::new(),
        internet_message_id: Some("<m@spam.example>".into()),
        categories: None,
        conversation_id: None,
        to: None,
        cc: None,
    }
}

/// Account "a" with `folders`, one message in `in_folder`; returns its local id.
async fn setup(provider: FakeProvider, folders: &[Folder], in_folder: &str) -> (MailService, Arc<FakeProvider>, i64) {
    setup_with_events(provider, folders, in_folder, Arc::new(NoEvents)).await
}

async fn setup_with_events(
    provider: FakeProvider,
    folders: &[Folder],
    in_folder: &str,
    events: Arc<dyn EventSink>,
) -> (MailService, Arc<FakeProvider>, i64) {
    let store = Store::in_memory().await.unwrap();
    store
        .insert_account(&Account {
            id: "a".into(),
            email: "a@x.y".into(),
            display_name: "A".into(),
            provider: ProviderKind::Imap,
            config: preset_config(ProviderKind::Imap),
            label: None,
            use_mail: true,
            use_calendar: true,
        })
        .await
        .unwrap();
    store.replace_folders("a", folders).await.unwrap();
    store.upsert_remote("a", in_folder, &[remote("1")]).await.unwrap();
    let id = store.list_messages("a", in_folder, MessageQuery::default(), 0, 10).await.unwrap()[0].id;
    let provider = Arc::new(provider);
    let service = MailService::new(store, events, Arc::new(MemorySecrets::default()), Arc::new(Factory(provider.clone())));
    (service, provider, id)
}

fn standard_folders() -> Vec<Folder> {
    vec![folder("INBOX", Some("Inbox")), folder("Spam", Some("Junk")), folder("Deleted", Some("Trash"))]
}

#[tokio::test]
async fn junk_report_moves_to_junk_and_undo_moves_back() {
    let (service, provider, id) = setup(FakeProvider::default(), &standard_folders(), "INBOX").await;

    let token = service.report_message(id, ReportKind::Junk).await.unwrap().expect("moved");
    assert_eq!(provider.reports.lock().unwrap()[0], ("INBOX".into(), ReportKind::Junk, "Spam".into()));
    assert_eq!((token.folder_id.as_str(), token.trash_folder_id.as_str()), ("INBOX", "Spam"));
    assert_eq!(token.message_id, Some(id), "the local row moves with it");
    let moved = service.store().message(id).await.unwrap().unwrap();
    assert_eq!((moved.summary.folder_id.as_str(), moved.remote_id.as_str()), ("Spam", "1@Spam"));

    service.undo_delete(token).await.unwrap();
    let back = service.store().message(id).await.unwrap().unwrap();
    assert_eq!(back.summary.folder_id, "INBOX");
}

#[tokio::test]
async fn not_junk_moves_to_the_inbox() {
    let (service, provider, id) = setup(FakeProvider::default(), &standard_folders(), "Spam").await;

    let token = service.report_message(id, ReportKind::NotJunk).await.unwrap().expect("moved");
    assert_eq!(provider.reports.lock().unwrap()[0].2, "INBOX");
    assert_eq!(token.trash_folder_id, "INBOX");
    assert_eq!(service.store().message(id).await.unwrap().unwrap().summary.folder_id, "INBOX");
}

#[tokio::test]
async fn phishing_filed_elsewhere_is_tracked_there() {
    let provider = FakeProvider { files_in: Some("Deleted".into()), ..Default::default() };
    let (service, _, id) = setup(provider, &standard_folders(), "INBOX").await;

    let token = service.report_message(id, ReportKind::Phishing).await.unwrap().expect("moved");
    assert_eq!(token.trash_folder_id, "Deleted");
    assert_eq!(service.store().message(id).await.unwrap().unwrap().summary.folder_id, "Deleted");
}

#[tokio::test]
async fn unknown_destination_drops_the_row_without_undo() {
    let provider = FakeProvider { files_in: Some("Somewhere".into()), ..Default::default() };
    let (service, _, id) = setup(provider, &standard_folders(), "INBOX").await;

    assert!(service.report_message(id, ReportKind::Phishing).await.unwrap().is_none());
    assert!(service.store().message(id).await.unwrap().is_none(), "re-syncs where it went");
}

#[tokio::test]
async fn reporting_mail_already_in_junk_keeps_it_there() {
    let (service, provider, id) = setup(FakeProvider::default(), &standard_folders(), "Spam").await;

    assert!(service.report_message(id, ReportKind::Phishing).await.unwrap().is_none());
    assert_eq!(provider.reports.lock().unwrap().len(), 1, "still reported");
    assert_eq!(service.store().message(id).await.unwrap().unwrap().summary.folder_id, "Spam");
}

#[tokio::test]
async fn no_junk_folder_is_refused() {
    let (service, provider, id) = setup(FakeProvider::default(), &[folder("INBOX", Some("Inbox"))], "INBOX").await;

    let err = service.report_message(id, ReportKind::Junk).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(provider.reports.lock().unwrap().is_empty());
}

async fn set_report_address(service: &MailService, to: &str) {
    let settings = serde_json::json!({ "accounts": { "a": { "signature": "", "phishingReportTo": to } } });
    service.store().set_pref("settings", &settings).await.unwrap();
}

#[tokio::test]
async fn phishing_is_forwarded_with_the_original_attached() {
    let (service, provider, id) = setup(FakeProvider::default(), &standard_folders(), "INBOX").await;
    set_report_address(&service, " security@x.y ").await;

    service.report_message(id, ReportKind::Phishing).await.unwrap().expect("moved");
    let sent = provider.sent.lock().unwrap();
    assert_eq!(sent.len(), 1);
    assert_eq!((sent[0].from_address.as_str(), sent[0].to_address.as_str()), ("a@x.y", "security@x.y"));
    assert_eq!(sent[0].subject, "Phishing report: Win a prize");
    assert!(sent[0].body_text.contains("From: x@spam.example"));
    let file = &sent[0].attachments[0];
    assert_eq!((file.name.as_str(), file.content_type.as_str()), ("Win a prize.eml", "message/rfc822"));
    assert_eq!(file.data, b"raw 1", "fetched before the move");
    assert_eq!(provider.reports.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn junk_reports_are_not_forwarded() {
    let (service, provider, id) = setup(FakeProvider::default(), &standard_folders(), "INBOX").await;
    set_report_address(&service, "security@x.y").await;

    service.report_message(id, ReportKind::Junk).await.unwrap();
    assert!(provider.sent.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_failed_forward_leaves_the_message_unreported() {
    let provider = FakeProvider { send_fails: true, ..Default::default() };
    let (service, provider, id) = setup(provider, &standard_folders(), "INBOX").await;
    set_report_address(&service, "security@x.y").await;

    let err = service.report_message(id, ReportKind::Phishing).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Network);
    assert!(err.message.contains("security@x.y"), "{}", err.message);
    assert!(provider.reports.lock().unwrap().is_empty());
    assert_eq!(service.store().message(id).await.unwrap().unwrap().summary.folder_id, "INBOX");
}

#[tokio::test]
async fn a_bad_report_address_is_refused_before_reporting() {
    let (service, provider, id) = setup(FakeProvider::default(), &standard_folders(), "INBOX").await;
    set_report_address(&service, "security team").await;

    let err = service.report_message(id, ReportKind::Phishing).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Invalid);
    assert!(provider.reports.lock().unwrap().is_empty() && provider.sent.lock().unwrap().is_empty());
}

// ── Mark all as read ─────────────────────────────────────────────────────────

#[tokio::test]
async fn mark_all_read_runs_in_the_background_and_reports_back() {
    let events = Arc::new(Recorder::default());
    let (service, _, id) = setup_with_events(FakeProvider::default(), &standard_folders(), "INBOX", events.clone()).await;

    service.mark_folder_read("a", "INBOX").await.unwrap();
    assert!(service.store().message(id).await.unwrap().unwrap().summary.is_read, "the cache at once");
    assert_eq!(events.until_finished().await, (3, 3, true, false, None));
    assert_eq!(events.mark_read()[0], (0, 0, false, false, None), "shown as started right away");
}

#[tokio::test]
async fn mark_all_read_stops_when_asked_and_runs_once_per_folder() {
    let events = Arc::new(Recorder::default());
    let provider = FakeProvider { slow_mark_read: true, ..Default::default() };
    let (service, _, _) = setup_with_events(provider, &standard_folders(), "INBOX", events.clone()).await;

    service.mark_folder_read("a", "INBOX").await.unwrap();
    service.mark_folder_read("a", "INBOX").await.unwrap(); // already running: no second job
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    service.stop_mark_folder_read("a", "INBOX");
    assert_eq!(events.until_finished().await, (1, 10, true, true, None));
    assert_eq!(events.mark_read().iter().filter(|e| e.2).count(), 1);
}

// ── Folder management ────────────────────────────────────────────────────────

fn work_folders() -> Vec<Folder> {
    vec![
        folder("INBOX", Some("Inbox")),
        folder("Deleted", Some("Trash")),
        folder("Deleted/Old", None),
        folder("Work", None),
        folder("Work/2024", None),
    ]
}

async fn folder_ids(service: &MailService) -> Vec<String> {
    service.store().folders("a").await.unwrap().into_iter().map(|f| f.id).collect()
}

#[tokio::test]
async fn renaming_a_folder_takes_its_cached_mail_along() {
    let provider = FakeProvider::with_folders(&work_folders());
    let (service, _, id) = setup(provider, &work_folders(), "Work/2024").await;

    let changes = service.rename_folder("a", "Work", " Jobs ").await.unwrap();
    let pairs: Vec<_> = changes.iter().map(|c| (c.from.as_str(), c.to.as_str())).collect();
    assert_eq!(pairs, [("Work", "Jobs"), ("Work/2024", "Jobs/2024")]);
    assert_eq!(folder_ids(&service).await, ["Deleted", "Deleted/Old", "INBOX", "Jobs", "Jobs/2024"]);
    let msg = service.store().message(id).await.unwrap().expect("kept, not re-downloaded");
    assert_eq!(msg.summary.folder_id, "Jobs/2024");

    assert!(service.rename_folder("a", "Jobs", "Jobs").await.unwrap().is_empty(), "same name: nothing to do");
}

#[tokio::test]
async fn folders_move_and_are_created_where_asked() {
    let provider = FakeProvider::with_folders(&work_folders());
    let (service, _, id) = setup(provider, &work_folders(), "Work/2024").await;

    let changes = service.move_folder("a", "Work/2024", None).await.unwrap();
    assert_eq!((changes[0].from.as_str(), changes[0].to.as_str()), ("Work/2024", "2024"));
    assert_eq!(service.store().message(id).await.unwrap().unwrap().summary.folder_id, "2024");

    assert_eq!(service.create_folder("a", Some("Work"), "Clients").await.unwrap(), "Work/Clients");
    assert!(folder_ids(&service).await.contains(&"Work/Clients".to_string()));
}

#[tokio::test]
async fn folder_changes_are_checked_first() {
    let provider = FakeProvider::with_folders(&work_folders());
    let (service, _, _) = setup(provider, &work_folders(), "Work/2024").await;

    for err in [
        service.create_folder("a", Some("Work"), "2024").await.unwrap_err(),
        service.create_folder("a", None, "work").await.unwrap_err(),
        service.create_folder("a", None, "  ").await.unwrap_err(),
        service.create_folder("a", None, "two\nlines").await.unwrap_err(),
        service.rename_folder("a", "INBOX", "Post").await.unwrap_err(),
        service.move_folder("a", "Work", Some("Work/2024")).await.unwrap_err(),
        service.move_folder("a", "Work", Some("Work")).await.unwrap_err(),
        service.move_folder("a", "Deleted", Some("Work")).await.unwrap_err(),
        service.delete_folder("a", "INBOX").await.unwrap_err(),
    ] {
        assert_eq!(err.kind, ErrorKind::Invalid, "{}", err.message);
    }
}

#[tokio::test]
async fn folders_holding_a_built_in_one_stay_put() {
    let folders = vec![folder("INBOX", Some("Inbox")), folder("Old", None), folder("Old/Bin", Some("Trash"))];
    let provider = FakeProvider::with_folders(&folders);
    let (service, provider, _) = setup(provider, &folders, "INBOX").await;

    for err in [
        service.delete_folder("a", "Old").await.unwrap_err(),
        service.rename_folder("a", "Old", "Older").await.unwrap_err(),
        service.move_folder("a", "Old", Some("INBOX")).await.unwrap_err(),
    ] {
        assert_eq!(err.kind, ErrorKind::Invalid, "{}", err.message);
    }
    assert!(provider.deleted.lock().unwrap().is_empty(), "the server isn't asked");
}

#[tokio::test]
async fn deleting_a_folder_sends_it_to_trash_unless_it_is_there() {
    let provider = FakeProvider::with_folders(&work_folders());
    let (service, provider, _) = setup(provider, &work_folders(), "Work/2024").await;

    service.delete_folder("a", "Work").await.unwrap();
    service.delete_folder("a", "Deleted/Old").await.unwrap();
    assert_eq!(
        *provider.deleted.lock().unwrap(),
        [("Work".to_string(), Some("Deleted".to_string())), ("Deleted/Old".to_string(), None)]
    );
    assert_eq!(folder_ids(&service).await, ["Deleted", "INBOX"]);
}

#[test]
fn attached_message_names_are_safe_file_names() {
    use super::eml_name;
    assert_eq!(eml_name("Invoice 4471"), "Invoice 4471.eml");
    assert_eq!(eml_name("Re: <urgent> a/b?"), "Re_ _urgent_ a_b_.eml");
    assert_eq!(eml_name("..."), "message.eml");
    assert_eq!(eml_name(&"x".repeat(200)).len(), 84);
}
