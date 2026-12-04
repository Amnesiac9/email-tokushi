//! IMAP folder sync: new mail, window back-fill, and reconciliation.
//!
//! The cursor stores UIDVALIDITY, the highest UID considered, and the window
//! start it covers.  Exchange has no CONDSTORE, so deletions and flag changes
//! are found by re-fetching FLAGS for the cached range (`full_reconcile`).

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result};
use chrono::NaiveDate;
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use tokushi_core::provider::{RemoteMessage, SyncRequest, SyncSink};
use tokushi_core::reconcile;
use tokushi_core::types::Flags;
use tokushi_core::MailError;

use crate::conn::ImapSession;
use crate::keywords::tags_from_flags;
use crate::parse::{flags_from_fetch, parse_message_meta, META_FETCH};

/// Messages fetched per round trip; each batch is shown as soon as it lands.
const BATCH: usize = 100;

/// Version of the metadata [`fetch_meta`] produces.  Bump it when parsing
/// improves (e.g. previews): folders synced with an older version re-fetch
/// metadata for their cached messages once.  3: conversation ids (References).
/// 4: recipients.  5: attachment guess (`multipart/mixed`).
const META_VERSION: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "since", rename_all = "snake_case")]
pub enum Window {
    All,
    Since(NaiveDate),
}

impl Window {
    fn from_since(since: Option<NaiveDate>) -> Self {
        since.map_or(Window::All, Window::Since)
    }

    /// IMAP SEARCH criteria for messages inside the window.
    fn criteria(self) -> Option<String> {
        match self {
            Window::All => None,
            Window::Since(d) => Some(format!("SINCE {}", imap_date(d))),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cursor {
    pub uid_validity: u32,
    pub last_uid:     u32,
    /// Window this folder has been downloaded for.  Missing in cursors from
    /// before windows were tracked; those are assumed to match the current one.
    #[serde(default)]
    pub window:       Option<Window>,
    /// [`META_VERSION`] the cached metadata was produced with.
    #[serde(default)]
    pub meta_version: u32,
}

pub(crate) fn imap_date(d: NaiveDate) -> String {
    d.format("%-d-%b-%Y").to_string()
}

/// Criteria for mail inside `new` but not `old` (when the window grew).
fn backfill_criteria(old: Window, new: Window) -> Option<String> {
    match (old, new) {
        (Window::Since(o), Window::All) => Some(format!("BEFORE {}", imap_date(o))),
        (Window::Since(o), Window::Since(n)) if n < o => {
            Some(format!("SINCE {} BEFORE {}", imap_date(n), imap_date(o)))
        }
        _ => None,
    }
}

/// Render UIDs as a compact sequence set: `[1,2,3,5,7,8]` → `"1:3,5,7:8"`.
pub fn compress_uids(uids: impl IntoIterator<Item = u32>) -> String {
    let mut sorted: Vec<u32> = uids.into_iter().collect();
    sorted.sort_unstable();
    sorted.dedup();
    let mut parts = Vec::new();
    let mut iter = sorted.into_iter();
    let Some(first) = iter.next() else { return String::new() };
    let (mut start, mut end) = (first, first);
    let range = |s: u32, e: u32| if s == e { s.to_string() } else { format!("{s}:{e}") };
    for uid in iter {
        if uid == end + 1 {
            end = uid;
        } else {
            parts.push(range(start, end));
            (start, end) = (uid, uid);
        }
    }
    parts.push(range(start, end));
    parts.join(",")
}

pub async fn sync_folder(session: &mut ImapSession, req: SyncRequest<'_>, sink: &mut dyn SyncSink) -> Result<serde_json::Value> {
    let folder_id = &req.folder.id;
    let mailbox = session.select(folder_id).await.map_err(|e| match e {
        async_imap::error::Error::No(msg) => {
            anyhow::anyhow!(MailError::Invalid(format!("Can't open folder '{folder_id}': {}", msg.trim())))
        }
        other => anyhow::Error::new(other).context(format!("SELECT {folder_id}")),
    })?;
    // Every SELECT must report UIDVALIDITY.  Without it this session's view
    // can't be trusted (seen with a new Zoho account: OK replies carrying no
    // data, so folders looked empty).  A network error drops the connection
    // instead of recording the folder as empty.
    let Some(validity) = mailbox.uid_validity else {
        return Err(anyhow::anyhow!(MailError::Network(format!(
            "The server didn't describe folder '{folder_id}'; will retry on a new connection"
        ))));
    };
    let uid_next = mailbox.uid_next;
    let window = Window::from_since(req.since);
    // Tags are kept as keywords where the folder accepts new ones (`\*`).
    let keywords = mailbox.permanent_flags.iter().any(|f| matches!(f, async_imap::types::Flag::MayCreate));

    // Cursors with UIDVALIDITY 0 were saved from such empty replies: start over.
    let mut cursor: Option<Cursor> =
        req.cursor.and_then(|c| serde_json::from_value::<Cursor>(c).ok()).filter(|c| c.uid_validity != 0);
    if let Some(c) = &cursor {
        if c.uid_validity != validity {
            tracing::info!(folder = %folder_id, old = c.uid_validity, new = validity, "UIDVALIDITY changed; resyncing folder");
            sink.reset().await?;
            cursor = None;
        }
    }

    let last_uid = match cursor {
        None => {
            // ── Initial download of everything inside the window ─────────────
            let criteria = window.criteria().unwrap_or_else(|| "ALL".into());
            let uids = search(session, &criteria).await?;
            let max = uids.iter().copied().max().unwrap_or(0);
            fetch_into(session, uids, keywords, Batch::Cached, sink).await?;
            max.max(uid_next.unwrap_or(1).saturating_sub(1))
        }
        Some(c) => {
            // ── Back-fill if the window grew ─────────────────────────────────
            if let Some(criteria) = backfill_criteria(c.window.unwrap_or(window), window) {
                let uids: Vec<u32> = search(session, &criteria).await?.into_iter().filter(|u| *u <= c.last_uid).collect();
                fetch_into(session, uids, keywords, Batch::Cached, sink).await?;
            }

            // ── Re-fetch cached metadata after a parser upgrade ──────────────
            if c.meta_version < META_VERSION {
                let cached: Vec<u32> = sink.cached_flags().await?.into_iter().filter_map(|(id, _)| id.parse().ok()).collect();
                tracing::info!(folder = %folder_id, messages = cached.len(), "refreshing cached message metadata");
                fetch_into(session, cached, keywords, Batch::Cached, sink).await?;
            }

            // ── New mail ─────────────────────────────────────────────────────
            let mut last_uid = c.last_uid;
            if uid_next.is_none_or(|next| c.last_uid + 1 < next) {
                let mut criteria = format!("UID {}:*", c.last_uid + 1);
                if let Some(w) = window.criteria() {
                    criteria = format!("{criteria} {w}");
                }
                // `n:*` matches the newest message even when its UID < n.
                let uids: Vec<u32> = search(session, &criteria).await?.into_iter().filter(|u| *u > c.last_uid).collect();
                last_uid = uids.iter().copied().max().unwrap_or(last_uid);
                fetch_into(session, uids, keywords, Batch::Arrivals, sink).await?;
            }
            last_uid = last_uid.max(uid_next.unwrap_or(1).saturating_sub(1));

            // ── Deletions, moves, flag changes ───────────────────────────────
            if req.full_reconcile {
                reconcile_folder(session, mailbox.exists, keywords, Recover { up_to: last_uid, window }, sink).await?;
            }
            last_uid
        }
    };

    // Server counts (including mail outside the window): unread for the
    // folder badge, total to offer older mail.
    sink.set_total_count(mailbox.exists).await?;
    match session.search("UNSEEN").await {
        Ok(unseen) => sink.set_unread_count(unseen.len() as u32).await?,
        Err(e) => tracing::debug!(folder = %folder_id, error = %e, "couldn't count unread messages"),
    }

    Ok(serde_json::to_value(Cursor {
        uid_validity: validity,
        last_uid,
        window: Some(window),
        meta_version: META_VERSION,
    })?)
}

async fn search(session: &mut ImapSession, criteria: &str) -> Result<Vec<u32>> {
    let uids = session.uid_search(criteria).await.with_context(|| format!("UID SEARCH {criteria}"))?;
    Ok(uids.into_iter().collect())
}

/// Fetch metadata newest-first in batches, handing each batch to the sink.
/// What a download is: mail above the last UID seen (may just have arrived),
/// or anything else (first download, back-fill, metadata refresh).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Batch {
    Arrivals,
    Cached,
}

async fn fetch_into(
    session: &mut ImapSession,
    mut uids: Vec<u32>,
    keywords: bool,
    batch: Batch,
    sink: &mut dyn SyncSink,
) -> Result<()> {
    if uids.is_empty() {
        return Ok(());
    }
    uids.sort_unstable_by(|a, b| b.cmp(a));
    let total = uids.len() as u32;
    let mut done = 0;
    sink.progress(0, Some(total));
    for chunk in uids.chunks(BATCH) {
        let messages = fetch_meta(session, &compress_uids(chunk.iter().copied()), keywords).await?;
        done += chunk.len() as u32;
        match batch {
            Batch::Arrivals => sink.upsert_arrivals(messages).await?,
            Batch::Cached => sink.upsert(messages).await?,
        }
        sink.progress(done, Some(total));
    }
    Ok(())
}

/// UID FETCH envelopes + a preview snippet (and tags, when `keywords`).
/// Fails if any item fails, so a partial result never advances the cursor.
pub async fn fetch_meta(session: &mut ImapSession, uid_set: &str, keywords: bool) -> Result<Vec<RemoteMessage>> {
    let fetches = session
        .uid_fetch(uid_set, META_FETCH)
        .await
        .context("UID FETCH")?
        .collect::<Vec<_>>()
        .await;
    let mut out = Vec::with_capacity(fetches.len());
    for fetch in fetches {
        let fetch = fetch.context("UID FETCH")?;
        if let Some(mut meta) = parse_message_meta(&fetch) {
            meta.categories = keywords.then(|| tags_from_flags(fetch.flags()));
            out.push(meta);
        }
    }
    Ok(out)
}

/// Which server messages missing from the cache a reconcile fetches again.
#[derive(Clone, Copy)]
struct Recover {
    /// Above this, new-mail sync fetches them (and announces them).
    up_to:  u32,
    window: Window,
}

async fn reconcile_folder(
    session: &mut ImapSession,
    exists: u32,
    keywords: bool,
    recover: Recover,
    sink: &mut dyn SyncSink,
) -> Result<()> {
    let cached: Vec<(u32, Flags)> = sink
        .cached_flags()
        .await?
        .into_iter()
        .filter_map(|(id, f)| id.parse().ok().map(|uid| (uid, f)))
        .collect();
    let Some(min_uid) = cached.iter().map(|(uid, _)| *uid).min() else { return Ok(()) };

    let server = if exists == 0 { HashMap::new() } else { fetch_flags(session, min_uid).await? };
    if keywords {
        let tags = server.iter().map(|(uid, (_, tags))| (uid.to_string(), tags.clone())).collect();
        sink.update_tags(tags).await?;
    }
    let server: HashMap<u32, Flags> = server.into_iter().map(|(uid, (flags, _))| (uid, flags)).collect();
    let plan = reconcile::plan(&cached, &server);
    if !plan.is_empty() {
        tracing::debug!(deleted = plan.deleted.len(), updated = plan.updated.len(), "reconciled folder");
    }
    sink.remove(plan.deleted.iter().map(u32::to_string).collect()).await?;
    sink.update_flags(plan.updated.into_iter().map(|(uid, f)| (uid.to_string(), f)).collect()).await?;

    let known: HashSet<u32> = cached.iter().map(|(uid, _)| *uid).collect();
    let missing: Vec<u32> = server.keys().copied().filter(|uid| *uid <= recover.up_to && !known.contains(uid)).collect();
    recover_missing(session, missing, recover.window, keywords, sink).await
}

/// Fetch again messages the server has (at or below the cursor) that the
/// cache lost: new-mail sync only looks above the cursor, so a row dropped
/// by mistake (a download that missed a message which had only just
/// arrived) never came back.  Only mail inside the window, as new-mail sync
/// would fetch it.
async fn recover_missing(
    session: &mut ImapSession,
    missing: Vec<u32>,
    window: Window,
    keywords: bool,
    sink: &mut dyn SyncSink,
) -> Result<()> {
    if missing.is_empty() {
        return Ok(());
    }
    let wanted: Vec<u32> = match window.criteria() {
        None => missing,
        Some(w) => {
            let set: HashSet<u32> = missing.iter().copied().collect();
            let criteria = format!("UID {} {w}", compress_uids(missing));
            search(session, &criteria).await?.into_iter().filter(|u| set.contains(u)).collect()
        }
    };
    if wanted.is_empty() {
        return Ok(());
    }
    // The window prunes by the Date header, SEARCH SINCE goes by arrival:
    // skip what pruning would drop again, or it would come back every time.
    let cutoff = match window {
        Window::Since(d) => Some(format!("{}T00:00:00+00:00", d.format("%Y-%m-%d"))),
        Window::All => None,
    };
    let mut recovered = 0;
    for chunk in wanted.chunks(BATCH) {
        let messages: Vec<RemoteMessage> = fetch_meta(session, &compress_uids(chunk.iter().copied()), keywords)
            .await?
            .into_iter()
            .filter(|m| !outside_window(&m.date, cutoff.as_deref()))
            .collect();
        recovered += messages.len();
        sink.upsert(messages).await?;
    }
    if recovered > 0 {
        tracing::info!(recovered, "fetched messages missing from the cache again");
    }
    Ok(())
}

/// What `Store::prune_before` drops: an RFC 3339 date before the cutoff.
fn outside_window(date: &str, cutoff: Option<&str>) -> bool {
    cutoff.is_some_and(|c| date.starts_with(|ch: char| ch.is_ascii_digit()) && date < c)
}

/// Current flags and tags of every message with UID ≥ `min_uid`.  Must be
/// complete: a UID missing from the result is treated as deleted.
async fn fetch_flags(session: &mut ImapSession, min_uid: u32) -> Result<HashMap<u32, (Flags, Vec<String>)>> {
    let fetches = session
        .uid_fetch(format!("{min_uid}:*"), "(UID FLAGS)")
        .await
        .context("UID FETCH FLAGS")?
        .collect::<Vec<_>>()
        .await;
    let mut out = HashMap::with_capacity(fetches.len());
    for fetch in fetches {
        let fetch = fetch.context("UID FETCH FLAGS")?;
        // Responses to UID FETCH always carry UID; anything else is unsolicited.
        if let Some(uid) = fetch.uid {
            out.insert(uid, (flags_from_fetch(&fetch), tags_from_flags(fetch.flags())));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn compress_uids_builds_ranges() {
        assert_eq!(compress_uids([5, 1, 2, 3, 8, 7, 3]), "1:3,5,7:8");
        assert_eq!(compress_uids([42]), "42");
        assert_eq!(compress_uids([]), "");
    }

    #[test]
    fn backfill_only_when_window_grows() {
        let jan = Window::Since(d("2026-01-01"));
        let mar = Window::Since(d("2026-03-01"));
        assert_eq!(backfill_criteria(mar, jan).as_deref(), Some("SINCE 1-Jan-2026 BEFORE 1-Mar-2026"));
        assert_eq!(backfill_criteria(mar, Window::All).as_deref(), Some("BEFORE 1-Mar-2026"));
        assert_eq!(backfill_criteria(jan, mar), None, "shrinking is handled by pruning");
        assert_eq!(backfill_criteria(Window::All, jan), None);
    }

    #[test]
    fn recovery_skips_what_pruning_drops() {
        let cutoff = Some("2026-09-01T00:00:00+00:00");
        assert!(outside_window("2026-08-31T23:59:59+00:00", cutoff));
        assert!(!outside_window("2026-09-01T00:00:00+00:00", cutoff));
        assert!(!outside_window("2026-12-03T19:12:00+00:00", cutoff));
        // Unparsed dates are kept by pruning, so recovered too.
        assert!(!outside_window("Wed, 3 Dec 2026 (garbled)", cutoff));
        assert!(!outside_window("2020-01-01T00:00:00+00:00", None), "no window");
    }

    #[test]
    fn legacy_cursor_without_window_parses() {
        let c: Cursor = serde_json::from_value(serde_json::json!({"uid_validity": 9, "last_uid": 70})).unwrap();
        assert_eq!((c.uid_validity, c.last_uid, c.window, c.meta_version), (9, 70, None, 0));
        let round: Cursor = serde_json::from_value(serde_json::to_value(Cursor {
            window: Some(Window::Since(d("2026-02-03"))),
            ..c
        }).unwrap()).unwrap();
        assert_eq!(round.window, Some(Window::Since(d("2026-02-03"))));
    }
}
