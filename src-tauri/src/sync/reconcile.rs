// ── Cache ↔ server reconciliation (pure logic) ───────────────────────────────
//
// Exchange Online doesn't support CONDSTORE/QRESYNC, so the only way to see
// deletions, moves, and flag changes made by other clients is to fetch the
// current FLAGS for every cached UID and diff against the local cache.

use std::collections::HashMap;

use async_imap::types::{Fetch, Flag};

/// The server-side message state Tokushi mirrors locally.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Flags {
    pub read:      bool,
    pub flagged:   bool,
    /// Exchange Online `$Pinned` keyword.
    pub pinned:    bool,
    /// Exchange Online `$FollowUpComplete` keyword.
    pub completed: bool,
}

impl Flags {
    pub fn from_fetch(fetch: &Fetch) -> Self {
        Self::from_iter(fetch.flags())
    }

    fn from_iter<'a>(flags: impl Iterator<Item = Flag<'a>>) -> Self {
        let mut out = Self::default();
        for flag in flags {
            match flag {
                Flag::Seen    => out.read = true,
                Flag::Flagged => out.flagged = true,
                Flag::Custom(name) if name.eq_ignore_ascii_case("$Pinned") => out.pinned = true,
                Flag::Custom(name) if name.eq_ignore_ascii_case("$FollowUpComplete") => {
                    out.completed = true
                }
                _ => {}
            }
        }
        out
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ReconcilePlan {
    /// Cached UIDs that no longer exist on the server (deleted or moved).
    pub deleted: Vec<u32>,
    /// Cached UIDs whose flags changed on the server, with the new flags.
    pub updated: Vec<(u32, Flags)>,
}

impl ReconcilePlan {
    pub fn is_empty(&self) -> bool {
        self.deleted.is_empty() && self.updated.is_empty()
    }
}

/// Diff the cache against the server.  `server` must cover every cached UID
/// (i.e. come from a successful `UID FETCH <min cached>:* (FLAGS)`); server
/// UIDs that aren't cached are ignored — new-mail sync handles those.
pub fn plan(cached: &[(u32, Flags)], server: &HashMap<u32, Flags>) -> ReconcilePlan {
    let mut plan = ReconcilePlan::default();
    for &(uid, local) in cached {
        match server.get(&uid) {
            None => plan.deleted.push(uid),
            Some(&remote) if remote != local => plan.updated.push((uid, remote)),
            Some(_) => {}
        }
    }
    plan
}

/// Render UIDs as a compact IMAP sequence set, e.g. `[1,2,3,5,7,8]` →
/// `"1:3,5,7:8"`.  Keeps commands short for large initial syncs.
pub fn compress_uids(uids: impl IntoIterator<Item = u32>) -> String {
    let mut sorted: Vec<u32> = uids.into_iter().collect();
    sorted.sort_unstable();
    sorted.dedup();

    let mut parts = Vec::new();
    let mut iter = sorted.into_iter();
    let Some(first) = iter.next() else { return String::new() };
    let (mut start, mut end) = (first, first);
    for uid in iter {
        if uid == end + 1 {
            end = uid;
        } else {
            parts.push(range(start, end));
            start = uid;
            end = uid;
        }
    }
    parts.push(range(start, end));
    parts.join(",")
}

fn range(start: u32, end: u32) -> String {
    if start == end { start.to_string() } else { format!("{start}:{end}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::borrow::Cow;

    fn f(read: bool, flagged: bool) -> Flags {
        Flags { read, flagged, ..Default::default() }
    }

    #[test]
    fn plan_detects_deletions_and_flag_changes() {
        let cached = [(1, f(false, false)), (2, f(true, false)), (3, f(false, false))];
        let server = HashMap::from([(1, f(true, false)), (3, f(false, false)), (4, f(false, true))]);

        let plan = plan(&cached, &server);
        assert_eq!(plan.deleted, vec![2]);
        assert_eq!(plan.updated, vec![(1, f(true, false))]);
    }

    #[test]
    fn plan_is_empty_when_in_sync() {
        let cached = [(10, f(true, true))];
        let server = HashMap::from([(10, f(true, true))]);
        assert!(plan(&cached, &server).is_empty());
    }

    #[test]
    fn empty_server_deletes_everything_cached() {
        let cached = [(1, f(false, false)), (2, f(true, true))];
        assert_eq!(plan(&cached, &HashMap::new()).deleted, vec![1, 2]);
    }

    #[test]
    fn flags_parse_exchange_keywords() {
        let flags = Flags::from_iter(
            [
                Flag::Seen,
                Flag::Custom(Cow::Borrowed("$pinned")),
                Flag::Custom(Cow::Borrowed("$FollowUpComplete")),
                Flag::Custom(Cow::Borrowed("$Other")),
            ]
            .into_iter(),
        );
        assert_eq!(flags, Flags { read: true, flagged: false, pinned: true, completed: true });
    }

    #[test]
    fn compress_uids_builds_ranges() {
        assert_eq!(compress_uids([5, 1, 2, 3, 8, 7, 3]), "1:3,5,7:8");
        assert_eq!(compress_uids([42]), "42");
        assert_eq!(compress_uids([]), "");
    }
}
