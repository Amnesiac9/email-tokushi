//! Cache ↔ server diffing for providers without a change log.

use std::collections::HashMap;
use std::hash::Hash;

use crate::types::Flags;

#[derive(Debug, PartialEq, Eq)]
pub struct ReconcilePlan<K> {
    /// Cached messages that no longer exist on the server (deleted or moved).
    pub deleted: Vec<K>,
    /// Cached messages whose flags changed on the server, with the new flags.
    pub updated: Vec<(K, Flags)>,
}

impl<K> ReconcilePlan<K> {
    pub fn is_empty(&self) -> bool {
        self.deleted.is_empty() && self.updated.is_empty()
    }
}

/// Diff the cache against the server.  `server` must cover every cached key;
/// server keys that aren't cached are ignored (new-mail sync handles those).
pub fn plan<K: Eq + Hash + Clone>(cached: &[(K, Flags)], server: &HashMap<K, Flags>) -> ReconcilePlan<K> {
    let mut plan = ReconcilePlan { deleted: Vec::new(), updated: Vec::new() };
    for (key, local) in cached {
        match server.get(key) {
            None => plan.deleted.push(key.clone()),
            Some(remote) if remote != local => plan.updated.push((key.clone(), *remote)),
            Some(_) => {}
        }
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(read: bool, flagged: bool) -> Flags {
        Flags { read, flagged, ..Default::default() }
    }

    #[test]
    fn detects_deletions_and_flag_changes() {
        let cached = [(1, f(false, false)), (2, f(true, false)), (3, f(false, false))];
        let server = HashMap::from([(1, f(true, false)), (3, f(false, false)), (4, f(false, true))]);
        let plan = plan(&cached, &server);
        assert_eq!(plan.deleted, vec![2]);
        assert_eq!(plan.updated, vec![(1, f(true, false))]);
    }

    #[test]
    fn empty_when_in_sync() {
        let cached = [(10, f(true, true))];
        assert!(plan(&cached, &HashMap::from([(10, f(true, true))])).is_empty());
    }

    #[test]
    fn empty_server_deletes_everything() {
        let cached = [(1, f(false, false)), (2, f(true, true))];
        assert_eq!(plan(&cached, &HashMap::new()).deleted, vec![1, 2]);
    }
}
