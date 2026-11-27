use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::types::SyncStatus;

/// Current sync status of every account, shared by engines and the service.
#[derive(Clone, Default)]
pub struct StatusBoard(Arc<Mutex<HashMap<String, SyncStatus>>>);

impl StatusBoard {
    pub fn get(&self, account_id: &str) -> SyncStatus {
        self.lock().get(account_id).cloned().unwrap_or_else(|| SyncStatus::idle(account_id))
    }

    /// Apply `f` to the account's status and return the result.
    pub fn update(&self, account_id: &str, f: impl FnOnce(&mut SyncStatus)) -> SyncStatus {
        let mut map = self.lock();
        let entry = map.entry(account_id.to_string()).or_insert_with(|| SyncStatus::idle(account_id));
        f(entry);
        entry.clone()
    }

    pub fn remove(&self, account_id: &str) {
        self.lock().remove(account_id);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, SyncStatus>> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
}
