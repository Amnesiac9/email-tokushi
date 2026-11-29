//! Folder sync over Graph delta queries.
//!
//! The cursor is `{ delta_link, since }`.  A *fresh* round walks the whole
//! folder (within the sync window), upserts everything, and removes cached
//! messages it didn't see.  Later rounds follow the delta link and apply only
//! changes.  An expired delta link or a changed window starts a fresh round;
//! cached bodies survive because upserts keep them.

use std::collections::{HashMap, HashSet};

use anyhow::{bail, Result};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use tokushi_core::provider::{SyncRequest, SyncSink};
use tokushi_core::types::Flags;

use crate::client::{get, segment, url_with, GraphError, GraphGet};
use crate::model::{GraphMessage, Page, MESSAGE_SELECT, PINNED_FILTER};

/// Delta pages default to 10 items; ask for bigger ones.
const PAGE_SIZE: &str = "odata.maxpagesize=100";

/// Bump when a round must re-read every message (e.g. a newly synced field):
/// older cursors then start a fresh round.  2: categories.  3: conversationId.
/// 4: recipients.
pub const CURSOR_VERSION: u32 = 4;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cursor {
    pub delta_link: String,
    /// Sync window the delta round was started with.
    pub since:      Option<NaiveDate>,
    #[serde(default)]
    pub version:    u32,
}

pub async fn sync_folder(api: &dyn GraphGet, req: SyncRequest<'_>, sink: &mut dyn SyncSink) -> Result<serde_json::Value> {
    let previous = req
        .cursor
        .and_then(|v| serde_json::from_value::<Cursor>(v).ok())
        .filter(|c| c.since == req.since && c.version == CURSOR_VERSION);

    let delta_link = match previous {
        Some(cursor) => match incremental(api, &cursor.delta_link, sink).await {
            Ok(link) => link,
            Err(e) if expired(&e) => {
                tracing::info!(folder = %req.folder.name, "delta link expired; re-syncing folder");
                fresh(api, &req.folder.id, req.since, sink).await?
            }
            Err(e) => return Err(e),
        },
        None => fresh(api, &req.folder.id, req.since, sink).await?,
    };
    if let Err(e) = reconcile_pins(api, &req.folder.id, sink).await {
        // Some special folders reject the filter; only real failures are news.
        if GraphError::of(&e).is_some_and(|g| g.status == 400) {
            tracing::debug!(folder = %req.folder.name, error = %format!("{e:#}"), "folder can't list pins");
        } else {
            tracing::warn!(folder = %req.folder.name, error = %format!("{e:#}"), "couldn't sync pins");
        }
    }
    let url = url_with(
        &format!("/me/mailFolders/{}", segment(&req.folder.id)),
        &[("$select", "unreadItemCount,totalItemCount")],
    );
    match api.get_value(&url, &[]).await {
        Ok(v) => {
            let count = |key: &str| v[key].as_u64().map(|n| n.min(u32::MAX as u64) as u32);
            if let Some(n) = count("unreadItemCount") {
                sink.set_unread_count(n).await?;
            }
            if let Some(n) = count("totalItemCount") {
                sink.set_total_count(n).await?;
            }
        }
        Err(e) => tracing::debug!(folder = %req.folder.name, error = %format!("{e:#}"), "couldn't read folder counts"),
    }
    Ok(serde_json::to_value(Cursor { delta_link, since: req.since, version: CURSOR_VERSION })?)
}

/// Pins aren't in delta responses (Graph rejects `$expand` there), so ask
/// for the folder's pinned messages each round and make the cache match:
/// the server wins.
async fn reconcile_pins(api: &dyn GraphGet, folder_id: &str, sink: &mut dyn SyncSink) -> Result<()> {
    let mut pinned: HashSet<String> = HashSet::new();
    let mut next = Some(url_with(
        &format!("/me/mailFolders/{}/messages", segment(folder_id)),
        &[("$filter", PINNED_FILTER), ("$select", "id"), ("$top", "200")],
    ));
    while let Some(url) = next.take() {
        let page: Page<serde_json::Value> = get(api, &url, &[]).await?;
        pinned.extend(page.value.iter().filter_map(|m| m["id"].as_str().map(String::from)));
        next = page.next_link;
    }
    let changes: Vec<(String, Flags)> = sink
        .cached_flags()
        .await?
        .into_iter()
        .filter_map(|(id, mut flags)| {
            let want = pinned.contains(&id);
            (flags.pinned != want).then(|| {
                flags.pinned = want;
                (id, flags)
            })
        })
        .collect();
    sink.update_flags(changes).await
}

/// The delta token is gone or invalid; only a new round can recover.
fn expired(e: &anyhow::Error) -> bool {
    GraphError::of(e).is_some_and(|g| {
        g.status == 410
            || ["syncstatenotfound", "syncstateinvalid", "resyncrequired"].contains(&g.code.to_ascii_lowercase().as_str())
    })
}

fn window_filter(since: Option<NaiveDate>) -> Option<String> {
    since.map(|d| format!("receivedDateTime ge {}T00:00:00Z", d.format("%Y-%m-%d")))
}

pub fn initial_delta_url(folder_id: &str, since: Option<NaiveDate>, newest_first: bool) -> String {
    let filter = window_filter(since);
    let mut params = vec![("$select", MESSAGE_SELECT)];
    if let Some(f) = &filter {
        params.push(("$filter", f));
    }
    if newest_first {
        params.push(("$orderby", "receivedDateTime desc"));
    }
    url_with(&format!("/me/mailFolders/{}/messages/delta", segment(folder_id)), &params)
}

/// Best-effort message count for progress.
async fn folder_total(api: &dyn GraphGet, folder_id: &str, since: Option<NaiveDate>) -> Option<u32> {
    let folder = segment(folder_id);
    let result = match window_filter(since) {
        Some(filter) => {
            let url = url_with(
                &format!("/me/mailFolders/{folder}/messages"),
                &[("$filter", &filter), ("$count", "true"), ("$top", "1"), ("$select", "id")],
            );
            api.get_value(&url, &[]).await.map(|v| v["@odata.count"].as_u64())
        }
        None => {
            let url = url_with(&format!("/me/mailFolders/{folder}"), &[("$select", "totalItemCount")]);
            api.get_value(&url, &[]).await.map(|v| v["totalItemCount"].as_u64())
        }
    };
    match result {
        Ok(n) => n.map(|n| n.min(u32::MAX as u64) as u32),
        Err(e) => {
            tracing::debug!(error = %format!("{e:#}"), "couldn't count folder messages");
            None
        }
    }
}

/// Cached flags, loaded on first use (only needed when there are changes).
struct Cached(Option<HashMap<String, Flags>>);

impl Cached {
    async fn get(&mut self, sink: &mut dyn SyncSink) -> Result<&HashMap<String, Flags>> {
        if self.0.is_none() {
            self.0 = Some(sink.cached_flags().await?.into_iter().collect());
        }
        Ok(self.0.as_ref().expect("loaded"))
    }
}

/// Apply one page of changes; returns the ids it upserted.  `arrivals`: the
/// page holds changes since the last round (so possibly new mail).
async fn apply_page(
    page: Vec<GraphMessage>,
    cached: &mut Cached,
    arrivals: bool,
    sink: &mut dyn SyncSink,
) -> Result<Vec<String>> {
    if page.is_empty() {
        return Ok(Vec::new());
    }
    let cache = cached.get(sink).await?;
    let mut upserts = Vec::new();
    let mut flag_changes = Vec::new();
    let mut removed = Vec::new();
    for m in page {
        if m.removed.is_some() {
            removed.push(m.id);
            continue;
        }
        let known = cache.get(&m.id).copied();
        match m.to_remote(known.is_some_and(|f| f.pinned)) {
            Some(remote) => upserts.push(remote),
            // Partial update without metadata: only flags changed.
            None => {
                if let Some(mut flags) = known {
                    m.apply_flags(&mut flags);
                    flag_changes.push((m.id, flags));
                }
            }
        }
    }
    let ids = upserts.iter().map(|r| r.remote_id.clone()).collect();
    if arrivals {
        sink.upsert_arrivals(upserts).await?;
    } else {
        sink.upsert(upserts).await?;
    }
    sink.update_flags(flag_changes).await?;
    sink.remove(removed).await?;
    Ok(ids)
}

/// Follow `nextLink`s to the end; returns the new delta link.  If the first
/// request is rejected (400) and `fallback` is given, start over with that.
/// `arrivals`: following a saved delta link (see [`apply_page`]).
async fn walk(
    api: &dyn GraphGet,
    first: String,
    mut fallback: Option<String>,
    arrivals: bool,
    sink: &mut dyn SyncSink,
    mut on_page: impl FnMut(&[String], &mut dyn SyncSink),
) -> Result<String> {
    let mut cached = Cached(None);
    let mut url = first;
    loop {
        let page: Page<GraphMessage> = match get(api, &url, &[PAGE_SIZE]).await {
            Ok(page) => page,
            Err(e) if fallback.is_some() && GraphError::of(&e).is_some_and(|g| g.status == 400) => {
                tracing::debug!(error = %format!("{e:#}"), "delta request rejected; retrying without $orderby");
                url = fallback.take().expect("checked");
                continue;
            }
            Err(e) => return Err(e),
        };
        fallback = None;
        let ids = apply_page(page.value, &mut cached, arrivals, sink).await?;
        on_page(&ids, sink);
        match (page.next_link, page.delta_link) {
            (Some(next), _) => url = next,
            (None, Some(delta)) => return Ok(delta),
            (None, None) => bail!("Graph delta page had neither a next link nor a delta link"),
        }
    }
}

async fn incremental(api: &dyn GraphGet, delta_link: &str, sink: &mut dyn SyncSink) -> Result<String> {
    walk(api, delta_link.to_string(), None, true, sink, |_, _| {}).await
}

async fn fresh(api: &dyn GraphGet, folder_id: &str, since: Option<NaiveDate>, sink: &mut dyn SyncSink) -> Result<String> {
    let total = folder_total(api, folder_id, since).await;
    sink.progress(0, total);

    // Newest first so recent mail shows up while older mail downloads; if
    // the mailbox rejects $orderby on delta, fall back to server order.
    let first = initial_delta_url(folder_id, since, true);
    let fallback = initial_delta_url(folder_id, since, false);

    let mut seen: HashSet<String> = HashSet::new();
    let delta = walk(api, first, Some(fallback), false, sink, |ids, sink| {
        seen.extend(ids.iter().cloned());
        sink.progress(seen.len() as u32, total.map(|t| t.max(seen.len() as u32)));
    })
    .await?;

    // Anything cached that a full round didn't return is gone from the server.
    let gone: Vec<String> = sink
        .cached_flags()
        .await?
        .into_iter()
        .map(|(id, _)| id)
        .filter(|id| !seen.contains(id))
        .collect();
    if !gone.is_empty() {
        tracing::debug!(removed = gone.len(), "removing messages missing from a full delta round");
        sink.remove(gone).await?;
    }
    Ok(delta)
}
