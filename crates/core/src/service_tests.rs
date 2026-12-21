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
use crate::types::{DraftInput, Flags, Folder, MessageQuery, OutboxStatus, OutgoingInput, ReportKind};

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
    /// Downloading a body finds no such message.
    body_not_found: bool,
    /// The server can hold scheduled mail (Outlook).
    can_schedule: bool,
    /// Scheduled mail the server sent already when it's taken back.
    already_went: bool,
    /// The first submission reaches the server but its reply is lost.
    lose_submit_reply: std::sync::atomic::AtomicBool,
    /// `send` sends the draft's server copy itself (Graph).
    sends_drafts: bool,
    /// `discard_draft` calls: (draft, remote id).
    discarded:  Mutex<Vec<(String, Option<String>)>>,
    /// `prepare_scheduled` calls (send times), submitted ids, and
    /// `unschedule` calls (ids).
    scheduled:  Mutex<Vec<String>>,
    submitted:  Mutex<Vec<String>>,
    unscheduled: Mutex<Vec<String>>,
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
    async fn fetch_body(&self, _: &MessageRef) -> Result<FetchedBody> {
        if self.body_not_found {
            anyhow::bail!(crate::MailError::NotFound("Message not found".into()));
        }
        unimplemented!()
    }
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
    fn sends_server_draft(&self) -> bool {
        self.sends_drafts
    }
    async fn discard_draft(&self, _: &str, draft_id: &str, remote_id: Option<&str>) -> Result<()> {
        self.discarded.lock().unwrap().push((draft_id.into(), remote_id.map(Into::into)));
        Ok(())
    }
    fn can_schedule(&self) -> bool {
        self.can_schedule
    }
    async fn prepare_scheduled(&self, _: &OutgoingMessage, _: Option<&str>, at: &str) -> Result<String> {
        let mut scheduled = self.scheduled.lock().unwrap();
        scheduled.push(at.into());
        Ok(format!("srv-{}", scheduled.len()))
    }
    async fn submit_scheduled(&self, remote_id: &str) -> Result<()> {
        self.submitted.lock().unwrap().push(remote_id.into());
        if self.lose_submit_reply.swap(false, std::sync::atomic::Ordering::SeqCst) {
            anyhow::bail!(crate::MailError::Network("connection reset".into()));
        }
        Ok(())
    }
    async fn scheduled_state(&self, remote_id: &str) -> Result<ScheduledState> {
        Ok(if self.already_went {
            ScheduledState::Gone
        } else if self.submitted.lock().unwrap().iter().any(|s| s == remote_id) {
            ScheduledState::Waiting
        } else {
            ScheduledState::Draft
        })
    }
    async fn unschedule(&self, remote_id: &str) -> Result<bool> {
        self.unscheduled.lock().unwrap().push(remote_id.into());
        Ok(!self.already_went)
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

#[tokio::test]
async fn a_body_not_found_keeps_the_message() {
    // A connection can miss mail that only just arrived: the row stays, and
    // the folder's sync decides whether it's gone.
    let provider = FakeProvider { body_not_found: true, ..Default::default() };
    let (service, _, id) = setup(provider, &standard_folders(), "INBOX").await;
    let err = service.message_body(id).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotFound);
    assert!(service.store().message(id).await.unwrap().is_some(), "the row is still cached");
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

// ── Outbox (delayed send) ────────────────────────────────────────────────────

impl Recorder {
    /// Each outbox event's (id, status).
    fn outbox(&self) -> Vec<(String, OutboxStatus)> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                CoreEvent::OutboxChanged { item } => Some((item.id.clone(), item.status)),
                _ => None,
            })
            .collect()
    }

    /// Wait for the outbox event that ends `id`'s sending.
    async fn until_done(&self, id: &str) -> CoreEvent {
        for _ in 0..300 {
            let found = self.0.lock().unwrap().iter().find_map(|e| match e {
                CoreEvent::OutboxChanged { item } if item.id == id && item.status != OutboxStatus::Sending => {
                    Some(e.clone())
                }
                _ => None,
            });
            if let Some(event) = found {
                return event;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("{id} was never sent or failed");
    }
}

fn draft(id: &str) -> DraftInput {
    DraftInput {
        id: id.into(),
        account_id: "a".into(),
        reply_to_id: None,
        folder_id: None,
        to_address: "b@x.y".into(),
        cc_address: String::new(),
        bcc_address: String::new(),
        subject: "Hello".into(),
        body_html: None,
        body_text: "Hi there".into(),
        in_reply_to: None,
        is_html_capable: false,
    }
}

/// `draft`'s message, sent `in_ms` from now (`None`: now).
fn outgoing(draft_id: &str, in_ms: Option<i64>) -> OutgoingInput {
    OutgoingInput {
        account_id: "a".into(),
        to_address: "b@x.y".into(),
        cc_address: String::new(),
        bcc_address: String::new(),
        subject: "Hello".into(),
        body_html: None,
        body_text: "Hi there".into(),
        in_reply_to: None,
        reply_to_id: None,
        draft_id: Some(draft_id.into()),
        send_at: in_ms.map(|ms| (chrono::Utc::now() + chrono::Duration::milliseconds(ms)).to_rfc3339()),
        scheduled: false,
    }
}

/// `draft`'s message, scheduled for `in_minutes` from now.
fn scheduled(draft_id: &str, in_minutes: i64) -> OutgoingInput {
    OutgoingInput { scheduled: true, ..outgoing(draft_id, Some(in_minutes * 60_000)) }
}

/// Wait for `check` to hold (a few seconds at most).
async fn eventually(what: &str, check: impl Fn() -> bool) {
    for _ in 0..300 {
        if check() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("never happened: {what}");
}

async fn draft_ids(service: &MailService) -> Vec<String> {
    service.drafts("a").await.unwrap().into_iter().map(|d| d.id).collect()
}

async fn outbox_setup(provider: FakeProvider) -> (Arc<MailService>, Arc<FakeProvider>, Arc<Recorder>) {
    let events = Arc::new(Recorder::default());
    let (service, provider, _) = setup_with_events(provider, &standard_folders(), "INBOX", events.clone()).await;
    service.store().upsert_draft(&draft("d1")).await.unwrap();
    (Arc::new(service), provider, events)
}

#[tokio::test]
async fn a_delayed_message_waits_then_goes_and_takes_its_draft() {
    let (service, provider, events) = outbox_setup(FakeProvider::default()).await;

    let item = service.send(outgoing("d1", Some(300))).await.unwrap();
    assert_eq!(item.status, OutboxStatus::Queued);
    assert_eq!((item.preview.as_str(), item.draft_id.as_deref()), ("Hi there", Some("d1")));
    assert!(draft_ids(&service).await.is_empty(), "a queued draft isn't listed");
    assert_eq!(service.outbox().await.unwrap().len(), 1);
    let again = service.send(outgoing("d1", None)).await.unwrap_err();
    assert_eq!(again.kind, ErrorKind::Invalid, "the same draft can't be queued twice");

    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(provider.sent.lock().unwrap().is_empty(), "not before its time");
    events.until_done(&item.id).await;
    assert_eq!(events.outbox(), [(item.id.clone(), OutboxStatus::Sending), (item.id.clone(), OutboxStatus::Sent)]);
    assert_eq!(provider.sent.lock().unwrap().len(), 1);
    assert!(service.outbox().await.unwrap().is_empty());
    assert!(service.store().draft_remote_id("d1").await.unwrap().is_none(), "the draft is gone");
}

#[tokio::test]
async fn a_cancelled_message_stays_a_draft() {
    let (service, provider, events) = outbox_setup(FakeProvider::default()).await;

    let item = service.send(outgoing("d1", Some(200))).await.unwrap();
    assert!(service.cancel_send(&item.id).await.unwrap());
    assert_eq!(draft_ids(&service).await, ["d1"]);
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    assert!(provider.sent.lock().unwrap().is_empty() && events.outbox().is_empty());
    assert!(!service.cancel_send(&item.id).await.unwrap(), "nothing left to cancel");
}

#[tokio::test]
async fn a_failed_send_keeps_the_draft_and_can_be_tried_again() {
    let (service, _, events) = outbox_setup(FakeProvider { send_fails: true, ..Default::default() }).await;

    let item = service.send(outgoing("d1", None)).await.unwrap();
    let CoreEvent::OutboxChanged { item: failed } = events.until_done(&item.id).await else { unreachable!() };
    assert_eq!(failed.status, OutboxStatus::Failed);
    assert_eq!(failed.error.map(|e| e.kind), Some(ErrorKind::Network));
    assert_eq!(draft_ids(&service).await, ["d1"]);
    assert!(service.outbox().await.unwrap().is_empty(), "failed isn't pending");
    assert!(!service.cancel_send(&item.id).await.unwrap(), "too late to cancel");

    let retry = service.send(outgoing("d1", Some(60_000))).await.unwrap();
    assert!(service.store().outbox_entry(&item.id).await.unwrap().is_none(), "the failed try is replaced");
    assert!(service.cancel_send(&retry.id).await.unwrap());
}

#[tokio::test]
async fn a_sent_drafts_server_copy_is_removed_unless_the_send_took_it() {
    let folders = [folder("INBOX", Some("Inbox")), folder("Drafts", Some("Drafts"))];
    for sends_drafts in [false, true] {
        let events = Arc::new(Recorder::default());
        let provider = FakeProvider { sends_drafts, ..Default::default() };
        let (service, provider, _) = setup_with_events(provider, &folders, "INBOX", events.clone()).await;
        let service = Arc::new(service);
        service.store().upsert_draft(&draft("d1")).await.unwrap();
        service.store().set_draft_remote_id("d1", "7").await.unwrap();

        let item = service.send(outgoing("d1", None)).await.unwrap();
        events.until_done(&item.id).await;
        if sends_drafts {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            assert!(provider.discarded.lock().unwrap().is_empty(), "the send took the server copy");
        } else {
            // IMAP: the copy (by its UID, and its X-Draft-Id) stays in Drafts unless it's removed.
            eventually("the server copy is removed", || !provider.discarded.lock().unwrap().is_empty()).await;
            assert_eq!(*provider.discarded.lock().unwrap(), [("d1".to_string(), Some("7".to_string()))]);
        }
    }
}

#[tokio::test]
async fn a_save_whose_new_copy_is_not_found_forgets_the_old_one() {
    let folders = [folder("INBOX", Some("Inbox")), folder("Drafts", Some("Drafts"))];
    let (service, _, _) = setup(FakeProvider::default(), &folders, "INBOX").await;
    service.store().upsert_draft(&draft("d1")).await.unwrap();
    service.store().set_draft_remote_id("d1", "7").await.unwrap();
    assert!(service.save_draft(draft("d1"), true).await.unwrap());
    assert_eq!(service.store().draft_remote_id("d1").await.unwrap(), Some(None), "UID 7 was replaced");
}

#[tokio::test]
async fn the_outbox_picks_up_after_a_restart() {
    let (service, provider, events) = outbox_setup(FakeProvider::default()).await;
    service.store().upsert_draft(&draft("d2")).await.unwrap();
    let store = service.store();
    let past = (chrono::Utc::now() - chrono::Duration::seconds(5)).to_rfc3339();
    store.outbox_insert("waiting", &outgoing("d1", None), &past).await.unwrap();
    store.outbox_insert("interrupted", &outgoing("d2", None), &past).await.unwrap();
    assert!(store.outbox_claim("interrupted").await.unwrap());

    let waiting = service.recover_outbox().await;
    service.resume_outbox(waiting);
    events.until_done("waiting").await;
    assert_eq!(provider.sent.lock().unwrap().len(), 1, "only the waiting one is sent");
    let interrupted = store.outbox_entry("interrupted").await.unwrap().unwrap().item;
    assert_eq!(interrupted.status, OutboxStatus::Failed);
    assert_eq!(draft_ids(&service).await, ["d2"], "its draft is back");
    let listed = service.outbox().await.unwrap();
    assert!(listed.iter().any(|i| i.id == "interrupted" && i.status == OutboxStatus::Failed), "the UI hears of it");
}

#[tokio::test]
async fn a_hand_over_cut_short_waits_again_after_a_restart() {
    let (service, _, _) = outbox_setup(FakeProvider::default()).await;
    let store = service.store();
    let later = (chrono::Utc::now() + chrono::Duration::hours(1)).to_rfc3339();
    store.outbox_insert("s", &scheduled("d1", 60), &later).await.unwrap();
    assert!(store.outbox_claim("s").await.unwrap());

    let waiting = service.recover_outbox().await;
    assert_eq!(waiting, ["s"]);
    assert_eq!(store.outbox_entry("s").await.unwrap().unwrap().item.status, OutboxStatus::Queued);
    assert!(service.outbox().await.unwrap().iter().all(|i| i.status != OutboxStatus::Failed));
}

#[tokio::test]
async fn a_lost_reply_to_a_hand_over_does_not_schedule_it_twice() {
    let provider = FakeProvider { can_schedule: true, lose_submit_reply: true.into(), ..Default::default() };
    let (service, provider, _) = outbox_setup(provider).await;
    let store = service.store();
    let later = (chrono::Utc::now() + chrono::Duration::hours(1)).to_rfc3339();
    store.outbox_insert("s", &scheduled("d1", 60), &later).await.unwrap();

    let entry = store.outbox_entry("s").await.unwrap().unwrap();
    assert!(service.hand_over("s", &entry).await.is_err(), "the reply was lost");
    let entry = store.outbox_entry("s").await.unwrap().unwrap();
    assert_eq!((entry.item.status, entry.remote_id.as_deref(), entry.held), (OutboxStatus::Queued, Some("srv-1"), false));
    assert_eq!(store.draft_remote_id("d1").await.unwrap(), Some(Some("srv-1".into())), "the draft is that copy now");

    service.hand_over("s", &entry).await.unwrap();
    assert_eq!(provider.scheduled.lock().unwrap().len(), 1, "prepared once");
    assert_eq!(*provider.submitted.lock().unwrap(), ["srv-1"], "submitted once: the server had it");
    assert!(store.outbox_entry("s").await.unwrap().unwrap().item.on_server);
}

#[tokio::test]
async fn a_prepared_message_never_submitted_is_sent_by_tokushi_when_due() {
    let (service, provider, events) = outbox_setup(FakeProvider { can_schedule: true, ..Default::default() }).await;
    let store = service.store();
    let later = (chrono::Utc::now() + chrono::Duration::hours(1)).to_rfc3339();
    let past = (chrono::Utc::now() - chrono::Duration::seconds(5)).to_rfc3339();
    store.outbox_insert("s", &scheduled("d1", 60), &later).await.unwrap();
    assert!(store.outbox_claim("s").await.unwrap());
    store.outbox_prepared("s", "srv-5").await.unwrap();
    store.outbox_requeue("s", Some(&past), None).await.unwrap();

    let waiting = service.recover_outbox().await;
    service.resume_outbox(waiting);
    events.until_done("s").await;
    assert_eq!(provider.sent.lock().unwrap().len(), 1, "still a draft on the server: Tokushi sends it");
}

#[tokio::test]
async fn scheduled_mail_waits_on_the_server_and_comes_back_when_cancelled() {
    let (service, provider, events) = outbox_setup(FakeProvider { can_schedule: true, ..Default::default() }).await;

    let item = service.send(scheduled("d1", 60)).await.unwrap();
    assert!(item.scheduled && !item.on_server);
    eventually("handed to the server", || provider.scheduled.lock().unwrap().len() == 1).await;
    let at = provider.scheduled.lock().unwrap()[0].clone();
    assert!(at.ends_with('Z') && !at.contains('.'), "UTC to the second: {at}");
    eventually("reported on the server", || events.0.lock().unwrap().iter().any(|e| matches!(e, CoreEvent::OutboxChanged { item } if item.on_server))).await;
    assert!(provider.sent.lock().unwrap().is_empty(), "Tokushi doesn't send it");
    assert!(service.outbox().await.unwrap()[0].on_server);

    assert!(service.cancel_send(&item.id).await.unwrap());
    assert_eq!(*provider.unscheduled.lock().unwrap(), ["srv-1"]);
    assert_eq!(draft_ids(&service).await, ["d1"], "the draft is back");
    assert!(service.outbox().await.unwrap().is_empty());
}

#[tokio::test]
async fn taking_back_scheduled_mail_that_went_counts_it_sent() {
    let provider = FakeProvider { can_schedule: true, already_went: true, ..Default::default() };
    let (service, _, events) = outbox_setup(provider).await;

    let item = service.send(scheduled("d1", 60)).await.unwrap();
    eventually("on the server", || events.0.lock().unwrap().iter().any(|e| matches!(e, CoreEvent::OutboxChanged { item } if item.on_server))).await;
    assert!(!service.cancel_send(&item.id).await.unwrap(), "too late");
    events.until_done(&item.id).await;
    assert!(events.outbox().contains(&(item.id.clone(), OutboxStatus::Sent)));
    assert!(draft_ids(&service).await.is_empty() && service.outbox().await.unwrap().is_empty());
}

#[tokio::test]
async fn scheduled_mail_elsewhere_is_sent_by_tokushi_and_can_be_sent_now() {
    let (service, provider, events) = outbox_setup(FakeProvider::default()).await;

    let item = service.send(scheduled("d1", 60)).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(provider.scheduled.lock().unwrap().is_empty() && provider.sent.lock().unwrap().is_empty());
    assert!(!service.outbox().await.unwrap()[0].on_server);

    let now = chrono::Utc::now().to_rfc3339();
    let moved = service.reschedule_send(&item.id, &now).await.unwrap().expect("still waiting");
    assert_eq!(moved.status, OutboxStatus::Queued);
    events.until_done(&item.id).await;
    assert_eq!(provider.sent.lock().unwrap().len(), 1, "sent now");
}

#[tokio::test]
async fn mail_the_server_holds_counts_as_sent_when_due() {
    let (service, provider, events) = outbox_setup(FakeProvider { can_schedule: true, ..Default::default() }).await;
    let store = service.store();
    let later = (chrono::Utc::now() + chrono::Duration::hours(1)).to_rfc3339();
    let past = (chrono::Utc::now() - chrono::Duration::seconds(5)).to_rfc3339();
    store.outbox_insert("held", &scheduled("d1", 60), &later).await.unwrap();
    assert!(store.outbox_claim("held").await.unwrap());
    store.outbox_prepared("held", "srv-9").await.unwrap();
    store.outbox_held("held").await.unwrap();
    store.outbox_requeue("held", Some(&past), None).await.unwrap();

    let waiting = service.recover_outbox().await;
    service.resume_outbox(waiting);
    events.until_done("held").await;
    assert_eq!(events.outbox(), [("held".to_string(), OutboxStatus::Sent)]);
    assert!(provider.sent.lock().unwrap().is_empty(), "the server sent it");
    assert!(draft_ids(&service).await.is_empty(), "its draft is gone");
}

#[test]
fn attached_message_names_are_safe_file_names() {
    use super::eml_name;
    assert_eq!(eml_name("Invoice 4471"), "Invoice 4471.eml");
    assert_eq!(eml_name("Re: <urgent> a/b?"), "Re_ _urgent_ a_b_.eml");
    assert_eq!(eml_name("..."), "message.eml");
    assert_eq!(eml_name(&"x".repeat(200)).len(), 84);
}

#[tokio::test]
async fn a_draft_saved_elsewhere_is_taken_over_once() {
    let folders = [folder("INBOX", Some("Inbox")), folder("Drafts", Some("Drafts"))];
    let (service, _, id) = setup(FakeProvider::default(), &folders, "Drafts").await;
    let images = std::collections::HashMap::from([("logo".to_string(), "data:image/png;base64,AAA".to_string())]);
    let body = crate::types::MessageBody { html: Some(r#"<p>Hi</p><img src="cid:logo">"#.into()), text: None };
    service.store().cache_body(id, &body, &images).await.unwrap();

    let draft = service.edit_server_draft(id).await.unwrap();
    assert_eq!(draft.subject, "Win a prize");
    assert_eq!(draft.reply_to_id, None, "its quote is already in the body");
    assert_eq!(draft.body_html.as_deref(), Some(r#"<p>Hi</p><img src="data:image/png;base64,AAA">"#));
    assert_eq!(service.store().draft_with_remote("a", "1").await.unwrap(), Some(draft.id.clone()), "saves update its server copy");

    let again = service.edit_server_draft(id).await.unwrap();
    assert_eq!(again.id, draft.id);
    assert_eq!(service.drafts("a").await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_reply_saved_elsewhere_is_placed_under_the_message_it_quotes() {
    let folders = [folder("INBOX", Some("Inbox")), folder("Drafts", Some("Drafts"))];
    let (service, _, id) = setup(FakeProvider::default(), &folders, "Drafts").await;
    let store = service.store();
    let original = RemoteMessage {
        subject: "Plans".into(),
        from_address: "jaime@example.com".into(),
        date: "2098-12-31T00:00:00+00:00".into(),
        internet_message_id: Some("<o@example.com>".into()),
        conversation_id: Some("c1".into()),
        ..remote("9")
    };
    store.upsert_remote("a", "INBOX", &[original]).await.unwrap();
    let draft = RemoteMessage { subject: "Re: Plans".into(), conversation_id: Some("c1".into()), ..remote("1") };
    store.upsert_remote("a", "Drafts", &[draft]).await.unwrap();
    let original_id = store.list_messages("a", "INBOX", MessageQuery::default(), 0, 10).await.unwrap()[0].id;
    let html = "<html><body><p>Sure</p><div id=\"appendonsend\"></div><hr><div id=\"divRplyFwdMsg\">\
                <b>From:</b> Jaime &lt;jaime@example.com&gt;</div><div><span style=\"color:black\">Plans?</span></div></body></html>";
    let body = crate::types::MessageBody { html: Some(html.into()), text: None };
    store.cache_body(id, &body, &Default::default()).await.unwrap();

    let draft = service.edit_server_draft(id).await.unwrap();
    assert_eq!(draft.reply_to_id, Some(original_id), "its quote shows under the editor and is added when sending");
    assert_eq!(draft.folder_id.as_deref(), Some("INBOX"));
    assert_eq!(draft.in_reply_to.as_deref(), Some("<o@example.com>"));
    assert_eq!(draft.body_html.as_deref(), Some("<p>Sure</p>"));
    assert_eq!(draft.body_text.trim(), "Sure");
}

#[tokio::test]
async fn only_drafts_are_taken_over() {
    let (service, _, id) = setup(FakeProvider::default(), &standard_folders(), "INBOX").await;
    assert!(service.edit_server_draft(id).await.is_err());
}

#[tokio::test]
async fn an_outlook_draft_sent_or_deleted_elsewhere_is_dropped() {
    let (service, _, _) = setup(FakeProvider::default(), &standard_folders(), "INBOX").await;
    let store = service.store();
    store
        .insert_account(&Account {
            id: "o".into(),
            email: "o@x.y".into(),
            display_name: "O".into(),
            provider: ProviderKind::Outlook,
            config: preset_config(ProviderKind::Outlook),
            label: None,
            use_mail: true,
            use_calendar: true,
        })
        .await
        .unwrap();
    let folders = [folder("in", Some("Inbox")), folder("dr", Some("Drafts")), folder("se", Some("Sent")), folder("de", Some("Trash"))];
    store.replace_folders("o", &folders).await.unwrap();
    for (id, remote_id) in [("kept", "r1"), ("sent", "r2"), ("deleted", "r3"), ("waiting", "r4"), ("local", "")] {
        store.upsert_draft(&DraftInput { account_id: "o".into(), ..draft(id) }).await.unwrap();
        if !remote_id.is_empty() {
            store.set_draft_remote_id(id, remote_id).await.unwrap();
        }
    }
    // Graph ids follow a message between folders.
    store.upsert_remote("o", "dr", &[remote("r1")]).await.unwrap();
    store.upsert_remote("o", "se", &[remote("r2"), remote("r4")]).await.unwrap();
    store.upsert_remote("o", "de", &[remote("r3")]).await.unwrap();
    // A scheduled message waits in the server's Outbox: still the outbox's.
    let waiting = OutgoingInput { account_id: "o".into(), ..scheduled("waiting", 60) };
    store.outbox_insert("q1", &waiting, &chrono::Utc::now().to_rfc3339()).await.unwrap();

    let mut ids: Vec<String> = store.drafts("o").await.unwrap().into_iter().map(|d| d.id).collect();
    ids.sort();
    assert_eq!(ids, ["deleted", "kept", "local", "sent"], "the store itself lists them all");
    service.drafts("o").await.unwrap();
    let mut left: Vec<String> = draft_rows(store, "o").await;
    left.sort();
    assert_eq!(left, ["kept", "local", "waiting"]);
}

#[tokio::test]
async fn imap_drafts_are_never_dropped_by_matching_ids() {
    let (service, _, _) = setup(FakeProvider::default(), &standard_folders(), "INBOX").await;
    let store = service.store();
    store.upsert_draft(&draft("d1")).await.unwrap();
    // UIDs are per folder: "1" in the Inbox says nothing about the draft.
    store.set_draft_remote_id("d1", "1").await.unwrap();
    assert_eq!(draft_ids(&service).await, ["d1"]);
}

async fn closed(service: &MailService) -> Vec<bool> {
    service.drafts("a").await.unwrap().iter().map(|d| d.closed).collect()
}

#[tokio::test]
async fn a_closed_draft_stays_closed_through_saves_until_opened_again() {
    let (service, _, _) = setup(FakeProvider::default(), &standard_folders(), "INBOX").await;
    service.save_draft(draft("d1"), false).await.unwrap();
    assert_eq!(closed(&service).await, [false]);

    service.set_draft_closed("d1", true).await.unwrap();
    // Saving it (one still running when it was closed) leaves it closed.
    service.save_draft(draft("d1"), false).await.unwrap();
    assert_eq!(closed(&service).await, [true]);

    service.set_draft_closed("d1", false).await.unwrap();
    assert_eq!(closed(&service).await, [false]);
}

/// Every draft row of an account, queued ones included.
async fn draft_rows(store: &Store, account_id: &str) -> Vec<String> {
    let mut ids = Vec::new();
    for id in ["kept", "sent", "deleted", "waiting", "local"] {
        if store.draft_owner(id).await.unwrap().is_some_and(|(a, _)| a == account_id) {
            ids.push(id.to_string());
        }
    }
    ids
}

#[tokio::test]
async fn a_deleted_draft_goes_to_trash_and_undo_brings_it_back_with_its_files() {
    let folders = [folder("INBOX", Some("Inbox")), folder("Drafts", Some("Drafts")), folder("Deleted", Some("Trash"))];
    let (service, _, _) = setup(FakeProvider::default(), &folders, "INBOX").await;
    let store = service.store();
    store.upsert_draft(&draft("d1")).await.unwrap();
    let file = FileAttachment { name: "plan.pdf".into(), content_type: "application/pdf".into(), data: vec![1, 2, 3] };
    store.add_draft_attachment("d1", &file).await.unwrap();
    store.set_draft_remote_id("d1", "r1").await.unwrap();
    // Its server copy, as sync cached it.
    store.upsert_remote("a", "Drafts", &[remote("r1")]).await.unwrap();

    let trashed = service.trash_draft("a", "d1").await.unwrap();
    assert_eq!((trashed.trash_folder_id.as_deref(), trashed.remote_id.as_deref()), (Some("Deleted"), Some("r1@Deleted")));
    assert!(draft_ids(&service).await.is_empty());
    let cached = store.message_in_folder("a", "Deleted", "r1@Deleted").await.unwrap();
    assert!(cached.is_some(), "the cached copy moved to Trash with it");

    let restored = service.restore_draft(draft("d1"), trashed).await.unwrap();
    assert_eq!(restored.attachments.len(), 1, "its files are still here");
    assert_eq!(store.draft_remote_id("d1").await.unwrap(), Some(Some("r1@Deleted@Drafts".into())));
    assert_eq!(store.message_in_folder("a", "Drafts", "r1@Deleted@Drafts").await.unwrap(), cached);
    assert_eq!(draft_ids(&service).await, ["d1"]);
}

#[tokio::test]
async fn files_of_deleted_drafts_go_at_the_next_start() {
    let (service, _, _) = setup(FakeProvider::default(), &standard_folders(), "INBOX").await;
    let store = service.store();
    let file = FileAttachment { name: "a.txt".into(), content_type: "text/plain".into(), data: vec![1] };
    for id in ["kept", "deleted"] {
        store.upsert_draft(&draft(id)).await.unwrap();
        store.add_draft_attachment(id, &file).await.unwrap();
    }
    service.trash_draft("a", "deleted").await.unwrap();
    assert_eq!(store.draft_files("deleted").await.unwrap().len(), 1, "kept for Undo");
    service.recover_outbox().await;
    assert!(store.draft_files("deleted").await.unwrap().is_empty());
    assert_eq!(store.draft_files("kept").await.unwrap().len(), 1);
}
