//! Delta sync against canned Graph responses (no network).

use std::collections::HashMap;
use std::sync::Mutex;

use anyhow::Result;
use async_trait::async_trait;
use chrono::NaiveDate;
use serde_json::{json, Value};
use tokushi_core::provider::{RemoteMessage, SyncRequest, SyncSink};
use tokushi_core::types::{Flags, Folder};

use crate::client::{response_error, GraphGet};
use crate::sync::{sync_folder, Cursor, CURSOR_VERSION};

type Handler = Box<dyn Fn(&str) -> Result<Value> + Send + Sync>;

/// Answers GETs with `handler` and records the URLs asked for.
struct FakeGraph {
    handler:  Handler,
    requests: Mutex<Vec<String>>,
}

impl FakeGraph {
    fn new(handler: impl Fn(&str) -> Result<Value> + Send + Sync + 'static) -> Self {
        Self { handler: Box::new(handler), requests: Mutex::default() }
    }

    fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }
}

#[async_trait]
impl GraphGet for FakeGraph {
    async fn get_value(&self, url: &str, _prefer: &[&str]) -> Result<Value> {
        self.requests.lock().unwrap().push(url.to_string());
        (self.handler)(url)
    }
}

/// In-memory stand-in for the store-backed sink.
#[derive(Default)]
struct FakeSink {
    cached:   HashMap<String, Flags>,
    upserted: Vec<RemoteMessage>,
    flagged:  Vec<(String, Flags)>,
    removed:  Vec<String>,
    progress: Vec<(u32, Option<u32>)>,
}

#[async_trait]
impl SyncSink for FakeSink {
    async fn upsert(&mut self, messages: Vec<RemoteMessage>) -> Result<()> {
        for m in &messages {
            self.cached.insert(m.remote_id.clone(), m.flags);
        }
        self.upserted.extend(messages);
        Ok(())
    }
    async fn update_flags(&mut self, changes: Vec<(String, Flags)>) -> Result<()> {
        for (id, f) in &changes {
            self.cached.insert(id.clone(), *f);
        }
        self.flagged.extend(changes);
        Ok(())
    }
    async fn remove(&mut self, ids: Vec<String>) -> Result<()> {
        for id in &ids {
            self.cached.remove(id);
        }
        self.removed.extend(ids);
        Ok(())
    }
    async fn reset(&mut self) -> Result<()> {
        self.cached.clear();
        Ok(())
    }
    async fn cached_flags(&mut self) -> Result<Vec<(String, Flags)>> {
        Ok(self.cached.iter().map(|(k, v)| (k.clone(), *v)).collect())
    }
    fn progress(&mut self, done: u32, total: Option<u32>) {
        self.progress.push((done, total));
    }
}

fn msg(id: &str, day: u32) -> Value {
    json!({
        "id": id,
        "subject": format!("subject {id}"),
        "from": { "emailAddress": { "name": "Ann", "address": "ann@x.com" } },
        "receivedDateTime": format!("2026-11-{day:02}T09:00:00Z"),
        "isRead": false,
        "flag": { "flagStatus": "notFlagged" },
    })
}

fn folder() -> Folder {
    Folder { id: "F1".into(), name: "Inbox".into(), delimiter: Some("/".into()), special_use: Some("Inbox".into()), unread_count: None, total_count: None, system: false }
}

async fn run(api: &FakeGraph, sink: &mut FakeSink, cursor: Option<Value>, since: Option<NaiveDate>) -> Cursor {
    let f = folder();
    let req = SyncRequest { folder: &f, cursor, since, full_reconcile: false };
    serde_json::from_value(sync_folder(api, req, sink).await.unwrap()).unwrap()
}

fn cursor(link: &str, since: Option<NaiveDate>) -> Option<Value> {
    Some(serde_json::to_value(Cursor { delta_link: link.into(), since, version: CURSOR_VERSION }).unwrap())
}

fn day(d: u32) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(2026, 11, d)
}

#[tokio::test]
async fn fresh_round_pages_through_and_reconciles() {
    let api = FakeGraph::new(|url| {
        Ok(if url.contains("singleValueExtendedProperties") {
            // Pinned in Outlook: only m1.
            json!({ "value": [{ "id": "m1" }] })
        } else if url.contains("%24count=true") {
            json!({ "@odata.count": 3, "value": [] })
        } else if url.contains("/messages/delta") {
            json!({ "value": [msg("m3", 27), msg("m2", 26)], "@odata.nextLink": "https://graph/next-1" })
        } else if url == "https://graph/next-1" {
            json!({ "value": [msg("m1", 25)], "@odata.deltaLink": "https://graph/delta-1" })
        } else {
            anyhow::bail!("unexpected {url}")
        })
    });
    let mut sink = FakeSink::default();
    // A pinned message that's still on the server, and one that's gone.
    sink.cached.insert("m2".into(), Flags { pinned: true, read: true, ..Flags::default() });
    sink.cached.insert("gone".into(), Flags::default());

    let c = run(&api, &mut sink, None, day(1)).await;

    assert_eq!(c, Cursor { delta_link: "https://graph/delta-1".into(), since: day(1), version: CURSOR_VERSION });
    let ids: Vec<_> = sink.upserted.iter().map(|m| m.remote_id.as_str()).collect();
    assert_eq!(ids, ["m3", "m2", "m1"]);
    let m2 = sink.upserted.iter().find(|m| m.remote_id == "m2").unwrap();
    assert!(!m2.flags.read, "read state from server");
    // Pins: the server wins (m1 pinned there; m2's local pin dropped).
    assert!(sink.cached["m1"].pinned);
    assert!(!sink.cached["m2"].pinned);
    assert_eq!(sink.removed, ["gone"]);
    assert_eq!(sink.progress.first(), Some(&(0, Some(3))));
    assert_eq!(sink.progress.last(), Some(&(3, Some(3))));

    let first = &api.requests()[1];
    assert!(first.contains("%24filter=receivedDateTime+ge+2026-11-01T00%3A00%3A00Z"), "{first}");
    assert!(first.contains("%24orderby=receivedDateTime+desc"), "{first}");
}

#[tokio::test]
async fn incremental_round_applies_changes() {
    let api = FakeGraph::new(|url| {
        Ok(match url {
            "https://graph/delta-1" => json!({
                "value": [
                    msg("new", 27),
                    { "id": "old", "isRead": true },
                    { "id": "del", "@removed": { "reason": "deleted" } },
                ],
                "@odata.deltaLink": "https://graph/delta-2",
            }),
            _ => anyhow::bail!("unexpected {url}"),
        })
    });
    let mut sink = FakeSink::default();
    sink.cached.insert("old".into(), Flags { flagged: true, ..Flags::default() });
    sink.cached.insert("del".into(), Flags::default());

    let c = run(&api, &mut sink, cursor("https://graph/delta-1", None), None).await;

    assert_eq!(c.delta_link, "https://graph/delta-2");
    assert_eq!(sink.upserted.len(), 1);
    assert_eq!(sink.flagged, [("old".to_string(), Flags { read: true, flagged: true, ..Flags::default() })]);
    assert_eq!(sink.removed, ["del"]);
    assert!(sink.progress.is_empty(), "no progress bar for small updates");
}

#[tokio::test]
async fn expired_delta_link_starts_over_without_dropping_cache() {
    let api = FakeGraph::new(|url| {
        if url == "https://graph/stale" {
            return Err(response_error(410, r#"{"error":{"code":"SyncStateNotFound","message":"expired"}}"#));
        }
        Ok(if url.contains("/messages/delta") {
            json!({ "value": [msg("m1", 25)], "@odata.deltaLink": "https://graph/delta-new" })
        } else {
            json!({ "totalItemCount": 1 })
        })
    });
    let mut sink = FakeSink::default();
    sink.cached.insert("m1".into(), Flags::default());

    let c = run(&api, &mut sink, cursor("https://graph/stale", None), None).await;

    assert_eq!(c.delta_link, "https://graph/delta-new");
    assert!(sink.removed.is_empty(), "m1 is still there, so nothing is dropped");
}

#[tokio::test]
async fn changed_window_starts_a_fresh_round() {
    let api = FakeGraph::new(|url| {
        Ok(if url.contains("/messages/delta") {
            json!({ "value": [], "@odata.deltaLink": "https://graph/delta-wide" })
        } else {
            json!({ "@odata.count": 0 })
        })
    });
    let mut sink = FakeSink::default();

    let c = run(&api, &mut sink, cursor("https://graph/delta-narrow", day(20)), day(1)).await;

    assert_eq!(c, Cursor { delta_link: "https://graph/delta-wide".into(), since: day(1), version: CURSOR_VERSION });
    assert!(!api.requests().iter().any(|u| u.contains("delta-narrow")));
}

#[tokio::test]
async fn falls_back_when_orderby_is_rejected() {
    let api = FakeGraph::new(|url| {
        if url.contains("orderby") {
            return Err(response_error(400, r#"{"error":{"code":"BadRequest","message":"no orderby"}}"#));
        }
        Ok(if url.contains("/messages/delta") {
            json!({ "value": [msg("m1", 25)], "@odata.deltaLink": "https://graph/d" })
        } else {
            json!({ "totalItemCount": 1 })
        })
    });
    let mut sink = FakeSink::default();

    let c = run(&api, &mut sink, None, None).await;

    assert_eq!(c.delta_link, "https://graph/d");
    assert_eq!(sink.upserted.len(), 1);
}

#[tokio::test]
async fn old_cursor_version_starts_a_fresh_round() {
    let api = FakeGraph::new(|url| {
        Ok(if url.contains("/messages/delta") {
            json!({ "value": [msg("m1", 25)], "@odata.deltaLink": "https://graph/delta-v2" })
        } else {
            json!({ "totalItemCount": 1, "value": [] })
        })
    });
    let mut sink = FakeSink::default();
    // Written before categories were synced (no version field).
    let old = Some(json!({ "delta_link": "https://graph/delta-v1", "since": null }));

    let c = run(&api, &mut sink, old, None).await;

    assert_eq!(c.version, CURSOR_VERSION);
    assert!(!api.requests().iter().any(|u| u.contains("delta-v1")));
}
