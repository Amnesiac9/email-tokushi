//! Engine tests against a fake provider (no network).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;

use super::{SyncManager, Trigger};
use crate::account::{preset_config, Account, ProviderKind, SyncLookback, SyncMode, SyncSettings};
use crate::events::{CoreEvent, EventSink};
use crate::provider::*;
use crate::store::Store;
use crate::types::{Flags, Folder, SyncState};

#[derive(Default)]
struct Recorder(Mutex<Vec<CoreEvent>>);

impl EventSink for Recorder {
    fn emit(&self, event: CoreEvent) {
        self.0.lock().unwrap().push(event);
    }
}

/// Two folders; Inbox has 250 messages on first sync, and one of them is
/// gone on every later (reconciling) sync.  With `push`, the server reports
/// one Inbox change once Inbox has synced, then stays quiet.  With
/// `arrivals`, every later Inbox sync brings one new unread message.
#[derive(Default)]
struct FakeProvider {
    push:        bool,
    arrivals:    bool,
    pushed:      AtomicBool,
    inbox_syncs: AtomicUsize,
}

fn folder(id: &str, special: Option<&str>) -> Folder {
    Folder { id: id.into(), name: id.into(), delimiter: Some("/".into()), special_use: special.map(Into::into), unread_count: None, total_count: None, system: false }
}

fn msg(i: u32) -> RemoteMessage {
    RemoteMessage {
        remote_id: i.to_string(),
        subject: format!("m{i}"),
        from_name: String::new(),
        from_address: String::new(),
        date: format!("2099-01-01T00:00:{:02}+00:00", i % 60),
        flags: Flags::default(),
        has_attachments: false,
        preview: String::new(),
        internet_message_id: None,
        categories: None,
        conversation_id: None,
        to: None,
        cc: None,
    }
}

#[async_trait]
impl MailProvider for FakeProvider {
    async fn verify(&self) -> Result<()> { Ok(()) }

    async fn mark_folder_read(&self, _folder_id: &str, _job: &dyn crate::provider::JobProgress) -> Result<()> { Ok(()) }

    async fn list_folders(&self) -> Result<Vec<Folder>> {
        Ok(vec![folder("INBOX", Some("Inbox")), folder("Archive", None)])
    }

    async fn sync_folder(&self, req: SyncRequest<'_>, sink: &mut dyn SyncSink) -> Result<serde_json::Value> {
        if req.folder.id != "INBOX" {
            return Ok(serde_json::json!({}));
        }
        let n = self.inbox_syncs.fetch_add(1, Ordering::SeqCst);
        if self.arrivals && req.cursor.is_some() {
            let mut m = msg(1000 + n as u32);
            m.date = chrono::Utc::now().to_rfc3339();
            sink.upsert_arrivals(vec![m]).await?;
            return Ok(serde_json::json!({ "synced": true }));
        }
        if req.cursor.is_none() {
            let all: Vec<_> = (1..=250).map(msg).collect();
            sink.progress(0, Some(250));
            for (i, batch) in all.chunks(100).enumerate() {
                sink.upsert(batch.to_vec()).await?;
                sink.progress(((i + 1) * 100).min(250) as u32, Some(250));
            }
        } else if req.full_reconcile {
            let cached = sink.cached_flags().await?;
            if cached.iter().any(|(id, _)| id == "7") {
                sink.remove(vec!["7".into()]).await?;
            }
        }
        Ok(serde_json::json!({ "synced": true }))
    }

    async fn fetch_body(&self, _: &MessageRef) -> Result<FetchedBody> { unimplemented!() }
    async fn set_flag(&self, _: &MessageRef, _: FlagChange) -> Result<()> { Ok(()) }
    async fn move_message(&self, _: &MessageRef, _: &str) -> Result<Option<String>> { Ok(None) }
    async fn delete_permanently(&self, _: &MessageRef) -> Result<()> { Ok(()) }
    async fn save_draft(&self, _: &str, _: &str, _: Option<&str>, _: &OutgoingMessage) -> Result<Option<String>> {
        Ok(None)
    }
    async fn send(&self, _: &OutgoingMessage, _: Option<&str>) -> Result<()> { Ok(()) }

    fn supports_push(&self) -> bool { self.push }

    async fn wait_for_change(&self, folder_id: &str) -> Result<bool> {
        assert_eq!(folder_id, "INBOX");
        while self.inbox_syncs.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        if !self.pushed.swap(true, Ordering::SeqCst) {
            return Ok(true);
        }
        std::future::pending().await
    }
}

async fn wait_for(events: &Recorder, pred: impl Fn(&[CoreEvent]) -> bool) {
    for _ in 0..200 {
        if pred(&events.0.lock().unwrap()) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out; events: {:#?}", events.0.lock().unwrap());
}

fn idle_count(events: &[CoreEvent]) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, CoreEvent::SyncStatus { status } if status.state == SyncState::Idle && status.last_synced_at.is_some()))
        .count()
}

#[tokio::test]
async fn initial_sync_streams_batches_then_reconciles() {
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
    store
        .set_sync_settings(&SyncSettings { account_id: "a".into(), sync_lookback: SyncLookback::All, sync_mode: SyncMode::OneDay })
        .await
        .unwrap();

    let events = Arc::new(Recorder::default());
    let manager = SyncManager::new(store.clone(), events.clone());
    manager.start("a", Arc::new(FakeProvider::default())).await;

    wait_for(&events, |e| idle_count(e) >= 1).await;
    {
        let ev = events.0.lock().unwrap();
        assert!(ev.iter().any(|e| matches!(e, CoreEvent::FoldersChanged { .. })), "folder list announced");
        let batches = ev
            .iter()
            .filter(|e| matches!(e, CoreEvent::FolderChanged { folder_id, new_messages, .. } if folder_id == "INBOX" && *new_messages > 0))
            .count();
        assert_eq!(batches, 3, "each batch of new mail is announced as it lands");
        assert!(ev.iter().any(|e| matches!(
            e,
            CoreEvent::SyncStatus { status } if status.progress.is_some_and(|p| p.total == Some(250))
        )));
    }
    assert_eq!(store.count_messages("a", "INBOX").await.unwrap(), 250);
    assert_eq!(store.folder_cursor("a", "INBOX").await.unwrap().unwrap()["synced"], true);
    assert_eq!(store.folders("a").await.unwrap().len(), 2);

    // A second cycle reconciles Inbox: message 7 vanished on the server.
    manager.trigger("a", Trigger::All).await;
    wait_for(&events, |e| idle_count(e) >= 2).await;
    assert_eq!(store.count_messages("a", "INBOX").await.unwrap(), 249);
    assert_eq!(manager.status("a").state, SyncState::Idle);

    manager.stop("a").await;
}

#[test]
fn queued_triggers_are_coalesced() {
    use super::engine::coalesce;
    let folder = |id: &str| Trigger::Folder(id.into());
    let queued = vec![folder("Trash"), folder("Inbox"), folder("Trash"), Trigger::All, Trigger::All];
    assert_eq!(
        coalesce(folder("Trash"), queued.into_iter()),
        vec![folder("Trash"), folder("Inbox"), Trigger::All]
    );
}

#[test]
fn inbox_checks_between_full_cycles() {
    use super::engine::inbox_check;
    let min = |m: u64| Duration::from_secs(m * 60);
    assert_eq!(inbox_check(Some(min(1)), min(30)), Some(min(1)));
    assert_eq!(inbox_check(Some(min(1)), min(10)), Some(min(1)));
    assert_eq!(inbox_check(Some(min(1)), min(24 * 60)), Some(min(1)), "daily still checks the Inbox");
    assert_eq!(inbox_check(Some(min(1)), Duration::from_secs(30)), None, "\"instant\" already polls faster");
    assert_eq!(inbox_check(None, min(30)), None);
}

#[tokio::test]
async fn manual_accounts_sync_only_on_request() {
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
    store
        .set_sync_settings(&SyncSettings { account_id: "a".into(), sync_lookback: SyncLookback::All, sync_mode: SyncMode::Manual })
        .await
        .unwrap();
    // Already set up: folders known.
    store.replace_folders("a", &[folder("INBOX", Some("Inbox"))]).await.unwrap();

    let events = Arc::new(Recorder::default());
    let manager = SyncManager::new(store.clone(), events.clone());
    let provider = Arc::new(FakeProvider { push: true, ..Default::default() });
    manager.start("a", provider.clone()).await;

    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(store.count_messages("a", "INBOX").await.unwrap(), 0, "nothing on start");

    // Opening the folder syncs it.
    manager.trigger("a", Trigger::Folder("INBOX".into())).await;
    for _ in 0..200 {
        if store.count_messages("a", "INBOX").await.unwrap() == 250 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(store.count_messages("a", "INBOX").await.unwrap(), 250);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!provider.pushed.load(Ordering::SeqCst), "no push for manual accounts");

    manager.stop("a").await;
}

#[tokio::test]
async fn pushed_inbox_changes_sync_the_inbox() {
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
    store
        .set_sync_settings(&SyncSettings { account_id: "a".into(), sync_lookback: SyncLookback::All, sync_mode: SyncMode::OneDay })
        .await
        .unwrap();
    store.replace_folders("a", &[folder("INBOX", Some("Inbox")), folder("Archive", None)]).await.unwrap();

    let events = Arc::new(Recorder::default());
    let manager = SyncManager::new(store.clone(), events.clone());
    let provider = Arc::new(FakeProvider { push: true, ..Default::default() });
    manager.start("a", provider.clone()).await;

    // The start-up cycle syncs Inbox once; the pushed change syncs it again,
    // long before the daily poll.
    for _ in 0..200 {
        if provider.inbox_syncs.load(Ordering::SeqCst) >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(provider.pushed.load(Ordering::SeqCst));
    assert_eq!(provider.inbox_syncs.load(Ordering::SeqCst), 2);

    manager.stop("a").await;
}

#[tokio::test]
async fn only_new_unread_recent_inbox_mail_is_announced() {
    use super::sink::StoreSink;
    use super::status::StatusBoard;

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
    let events = Arc::new(Recorder::default());
    let sink = |folder: &str, inbox: bool| {
        StoreSink::new(store.clone(), events.clone(), StatusBoard::default(), "a", folder, inbox)
    };
    let now = chrono::Utc::now().to_rfc3339();
    let recent = |i: u32, read: bool| {
        let mut m = msg(i);
        m.date = now.clone();
        m.flags.read = read;
        m
    };

    let mut inbox = sink("INBOX", true);
    // A first download (or back-fill) is never news.
    inbox.upsert(vec![recent(1, false)]).await.unwrap();
    let mut old = recent(4, false);
    old.date = "2020-01-01T00:00:00+00:00".into();
    // Already cached, new, already read, long ago.
    inbox.upsert_arrivals(vec![recent(1, false), recent(2, false), recent(3, true), old]).await.unwrap();
    // A retried batch: cached by now.
    inbox.upsert_arrivals(vec![recent(2, false)]).await.unwrap();
    // Other folders stay quiet.
    sink("Archive", false).upsert_arrivals(vec![recent(9, false)]).await.unwrap();

    let announced: Vec<(String, Vec<String>)> = events
        .0
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            CoreEvent::NewMail { folder_id, messages, .. } => {
                Some((folder_id.clone(), messages.iter().map(|m| m.subject.clone()).collect()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(announced, [("INBOX".to_string(), vec!["m2".to_string()])]);
    assert_eq!(store.count_messages("a", "INBOX").await.unwrap(), 4, "everything is stored either way");
}

#[tokio::test]
async fn mail_that_came_in_while_closed_is_not_announced() {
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
    store
        .set_sync_settings(&SyncSettings { account_id: "a".into(), sync_lookback: SyncLookback::All, sync_mode: SyncMode::OneDay })
        .await
        .unwrap();
    // Synced in an earlier session.
    store.replace_folders("a", &[folder("INBOX", Some("Inbox")), folder("Archive", None)]).await.unwrap();
    store.set_folder_cursor("a", "INBOX", Some(&serde_json::json!({ "synced": true })), "2099-01-01T00:00:00+00:00").await.unwrap();

    let events = Arc::new(Recorder::default());
    let manager = SyncManager::new(store.clone(), events.clone());
    let provider = Arc::new(FakeProvider { push: true, arrivals: true, ..Default::default() });
    manager.start("a", provider.clone()).await;

    // The start-up sync catches up quietly; the pushed change is news.
    wait_for(&events, |ev| ev.iter().any(|e| matches!(e, CoreEvent::NewMail { .. }))).await;
    let announced: Vec<String> = events
        .0
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            CoreEvent::NewMail { messages, .. } => Some(messages.iter().map(|m| m.subject.clone()).collect::<Vec<_>>()),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(announced, ["m1001"]);
    assert_eq!(store.count_messages("a", "INBOX").await.unwrap(), 2, "the catch-up is stored");

    manager.stop("a").await;
}
