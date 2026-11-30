//! Calendar cache and sync tests against a fake provider (no network).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use chrono::{DateTime, Utc};

use super::{CalendarManager, StoreCalendarSink};
use crate::account::{preset_config, Account, ProviderKind};
use crate::calendar::*;
use crate::events::{CoreEvent, EventSink};
use crate::store::Store;
use crate::{ErrorKind, MailError};

#[derive(Default)]
struct Recorder(Mutex<Vec<CoreEvent>>);

impl EventSink for Recorder {
    fn emit(&self, event: CoreEvent) {
        self.0.lock().unwrap().push(event);
    }
}

fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().to_utc()
}

fn event(id: &str, start: &str, end: &str, key: &str) -> RemoteEvent {
    RemoteEvent {
        remote_id:        id.into(),
        change_key:       Some(key.into()),
        series_id:        None,
        kind:             EventKind::Single,
        title:            format!("Event {id}"),
        location:         String::new(),
        start:            at(start),
        end:              at(end),
        all_day:          false,
        time_zone:        None,
        show_as:          ShowAs::Busy,
        sensitivity:      Sensitivity::Normal,
        categories:       vec!["Client".into()],
        organizer:        None,
        is_organizer:     true,
        attendees:        vec![Attendee {
            name:     "Sam".into(),
            address:  "sam@x.y".into(),
            kind:     AttendeeKind::Optional,
            response: ResponseStatus::Tentative,
        }],
        my_response:      ResponseStatus::Organizer,
        reminder_minutes: Some(15),
        online_url:       None,
        is_cancelled:     false,
        preview:          String::new(),
        has_attachments:  false,
    }
}

fn calendar(id: &str) -> RemoteCalendar {
    RemoteCalendar { id: id.into(), name: id.into(), color: None, can_edit: true, is_default: id == "main", owner: None, online_meetings: false }
}

async fn store() -> Store {
    let store = Store::in_memory().await.unwrap();
    store
        .insert_account(&Account {
            id: "a".into(),
            email: "a@x.y".into(),
            display_name: "A".into(),
            provider: ProviderKind::Outlook,
            config: preset_config(ProviderKind::Outlook),
            label: None,
            use_mail: true,
            use_calendar: true,
        })
        .await
        .unwrap();
    store
}

#[tokio::test]
async fn events_round_trip_and_unchanged_ones_are_skipped() {
    let store = store().await;
    store.replace_calendars("a", &[calendar("main")]).await.unwrap();

    let mut sink = StoreCalendarSink::new(store.clone(), "a", "main").await.unwrap();
    sink.upsert(vec![
        event("1", "2026-12-01T09:00:00Z", "2026-12-01T10:00:00Z", "k1"),
        event("2", "2026-12-02T09:00:00Z", "2026-12-02T10:00:00Z", "k1"),
    ])
    .await
    .unwrap();
    sink.remove_unseen().await.unwrap();
    assert!(sink.changed);

    let all = store.events_between(at("2026-11-01T00:00:00Z"), at("2027-01-01T00:00:00Z")).await.unwrap();
    assert_eq!(all.len(), 2);
    let first = &all[0];
    assert_eq!((first.title.as_str(), first.start.as_str()), ("Event 1", "2026-12-01T09:00:00Z"));
    assert_eq!(first.attendees[0].response, ResponseStatus::Tentative);
    assert_eq!(first.my_response, ResponseStatus::Organizer);
    assert_eq!(first.categories, ["Client"]);
    assert_eq!(first.reminder_minutes, Some(15));

    // Next listing: 1 unchanged, 2 gone, 3 new.
    let mut sink = StoreCalendarSink::new(store.clone(), "a", "main").await.unwrap();
    sink.upsert(vec![event("1", "2026-12-01T09:00:00Z", "2026-12-01T10:00:00Z", "k1")]).await.unwrap();
    assert!(!sink.changed, "an unchanged event isn't rewritten");
    sink.upsert(vec![event("3", "2026-12-03T09:00:00Z", "2026-12-03T10:00:00Z", "k1")]).await.unwrap();
    sink.remove_unseen().await.unwrap();
    let ids: Vec<String> = store
        .events_between(at("2026-11-01T00:00:00Z"), at("2027-01-01T00:00:00Z"))
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.title)
        .collect();
    assert_eq!(ids, ["Event 1", "Event 3"]);
}

#[tokio::test]
async fn range_query_finds_overlaps() {
    let store = store().await;
    store.replace_calendars("a", &[calendar("main")]).await.unwrap();
    let mut all_day = event("day", "2026-12-01T00:00:00Z", "2026-12-02T00:00:00Z", "k");
    all_day.all_day = true;
    store
        .upsert_events("a", "main", &[
            event("before", "2026-11-30T08:00:00Z", "2026-11-30T09:00:00Z", "k"),
            event("spans", "2026-11-30T23:00:00Z", "2026-12-01T01:00:00Z", "k"),
            all_day,
            event("instant", "2026-12-01T12:00:00Z", "2026-12-01T12:00:00Z", "k"),
            event("ends-at-start", "2026-11-30T22:00:00Z", "2026-12-01T00:00:00Z", "k"),
            event("after", "2026-12-02T00:00:00Z", "2026-12-02T01:00:00Z", "k"),
        ])
        .await
        .unwrap();
    let titles: Vec<String> = store
        .events_between(at("2026-12-01T00:00:00Z"), at("2026-12-02T00:00:00Z"))
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.title)
        .collect();
    assert_eq!(titles, ["Event spans", "Event day", "Event instant"]);
}

#[tokio::test]
async fn vanished_calendars_go_with_their_events() {
    let store = store().await;
    assert!(store.replace_calendars("a", &[calendar("main"), calendar("other")]).await.unwrap());
    store
        .upsert_events("a", "other", &[event("1", "2026-12-01T09:00:00Z", "2026-12-01T10:00:00Z", "k")])
        .await
        .unwrap();
    assert!(!store.replace_calendars("a", &[calendar("main"), calendar("other")]).await.unwrap());
    assert!(store.replace_calendars("a", &[calendar("main")]).await.unwrap());
    assert_eq!(store.calendars(None).await.unwrap().len(), 1);
    let left = store.events_between(at("2026-01-01T00:00:00Z"), at("2028-01-01T00:00:00Z")).await.unwrap();
    assert!(left.is_empty());
}

/// Two calendars: "main" has two events; "shared" can't be read.
#[derive(Default)]
struct FakeCalendars {
    syncs:    AtomicUsize,
    list_err: bool,
}

#[async_trait]
impl CalendarProvider for FakeCalendars {
    async fn list_calendars(&self) -> Result<Vec<RemoteCalendar>> {
        if self.list_err {
            return Err(anyhow!(MailError::Auth("missing Calendars.ReadWrite".into())));
        }
        Ok(vec![calendar("main"), calendar("shared")])
    }

    async fn sync_calendar(&self, req: CalendarSyncRequest<'_>, sink: &mut dyn CalendarSink) -> Result<serde_json::Value> {
        if req.calendar_id == "shared" {
            return Err(anyhow!(MailError::Auth("Access is denied".into())));
        }
        self.syncs.fetch_add(1, Ordering::SeqCst);
        let start = req.window.start + chrono::Duration::days(100);
        sink.upsert(vec![
            event("1", &start.to_rfc3339(), &(start + chrono::Duration::hours(1)).to_rfc3339(), "k"),
            event("2", &start.to_rfc3339(), &(start + chrono::Duration::hours(2)).to_rfc3339(), "k"),
        ])
        .await?;
        sink.remove_unseen().await?;
        Ok(serde_json::json!({ "v": 1 }))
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

fn finished(events: &[CoreEvent]) -> Option<&CalendarStatus> {
    events.iter().rev().find_map(|e| match e {
        CoreEvent::CalendarStatus { status } if !status.syncing => Some(status),
        _ => None,
    })
}

#[tokio::test]
async fn manager_syncs_readable_calendars_and_reports_changes() {
    let store = store().await;
    let events = Arc::new(Recorder::default());
    let manager = CalendarManager::new(store.clone(), events.clone());
    let provider = Arc::new(FakeCalendars::default());
    manager.start("a", provider.clone()).await;

    wait_for(&events, |e| finished(e).is_some()).await;
    {
        let recorded = events.0.lock().unwrap();
        // The unreadable shared calendar doesn't fail the account.
        assert_eq!(finished(&recorded).unwrap().error, None);
        assert!(recorded.iter().any(|e| matches!(e, CoreEvent::CalendarChanged { account_id } if account_id == "a")));
    }
    assert_eq!(store.calendars(Some("a")).await.unwrap().len(), 2);
    assert!(store.calendar_cursor("a", "main").await.unwrap().is_some());
    assert!(store.calendar_cursor("a", "shared").await.unwrap().is_none());

    // A sync on request with nothing new announces no change.
    events.0.lock().unwrap().clear();
    manager.trigger("a").await;
    wait_for(&events, |e| finished(e).is_some()).await;
    assert_eq!(provider.syncs.load(Ordering::SeqCst), 2);
    assert!(!events.0.lock().unwrap().iter().any(|e| matches!(e, CoreEvent::CalendarChanged { .. })));
    manager.stop("a").await;
}

#[tokio::test]
async fn a_refused_calendar_list_asks_for_sign_in() {
    let store = store().await;
    let events = Arc::new(Recorder::default());
    let manager = CalendarManager::new(store.clone(), events.clone());
    manager.start("a", Arc::new(FakeCalendars { list_err: true, ..Default::default() })).await;
    wait_for(&events, |e| finished(e).is_some()).await;
    let status = manager.status("a");
    assert_eq!(status.error.map(|e| e.kind), Some(ErrorKind::Auth));
    assert!(status.last_synced_at.is_none());
    manager.stop("a").await;
}
