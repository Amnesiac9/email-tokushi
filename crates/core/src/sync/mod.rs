//! Background sync: one [`engine::AccountEngine`] task per account.

pub mod engine;
mod push;
pub mod sink;
pub mod status;

use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::{mpsc, watch, Mutex};
use tokio::task::JoinHandle;

pub use engine::Trigger;
use status::StatusBoard;

use crate::events::EventSink;
use crate::provider::MailProvider;
use crate::store::Store;
use crate::types::SyncStatus;

struct Task {
    cancel_tx:  watch::Sender<bool>,
    trigger_tx: mpsc::Sender<Trigger>,
    handle:     JoinHandle<()>,
    /// Waits on the server for Inbox changes (IMAP IDLE).
    push:       JoinHandle<()>,
}

pub struct SyncManager {
    store:  Store,
    events: Arc<dyn EventSink>,
    status: StatusBoard,
    tasks:  Mutex<HashMap<String, Task>>,
}

impl SyncManager {
    pub fn new(store: Store, events: Arc<dyn EventSink>) -> Self {
        Self { store, events, status: StatusBoard::default(), tasks: Mutex::new(HashMap::new()) }
    }

    /// Start (or restart) the sync task for an account.
    pub async fn start(&self, account_id: &str, provider: Arc<dyn MailProvider>) {
        self.stop(account_id).await;

        let (cancel_tx, cancel_rx) = watch::channel(false);
        let (trigger_tx, trigger_rx) = mpsc::channel(16);
        let push = tokio::spawn(push::run(
            account_id.to_string(),
            provider.clone(),
            self.store.clone(),
            trigger_tx.clone(),
            cancel_rx.clone(),
        ));
        let engine = engine::AccountEngine {
            account_id: account_id.to_string(),
            provider,
            store: self.store.clone(),
            events: self.events.clone(),
            status: self.status.clone(),
            cancel_rx,
            trigger_rx,
            last_reconciled: HashMap::new(),
            unselectable: Default::default(),
            caught_up: Default::default(),
        };
        let handle = tokio::spawn(engine.run());
        self.tasks
            .lock()
            .await
            .insert(account_id.to_string(), Task { cancel_tx, trigger_tx, handle, push });
    }

    pub async fn stop(&self, account_id: &str) {
        let task = self.tasks.lock().await.remove(account_id);
        if let Some(task) = task {
            let _ = task.cancel_tx.send(true);
            // Dropping a wait mid-IDLE just closes that connection.
            task.push.abort();
            // The engine checks for cancellation between folders; don't wait forever.
            let mut handle = task.handle;
            if tokio::time::timeout(std::time::Duration::from_secs(5), &mut handle).await.is_err() {
                tracing::warn!(account_id, "sync task did not stop in time; aborting it");
                handle.abort();
            }
        }
        self.status.remove(account_id);
    }

    /// Ask an account's engine to sync now (non-blocking; dropped if busy and queue full).
    pub async fn trigger(&self, account_id: &str, trigger: Trigger) {
        if let Some(task) = self.tasks.lock().await.get(account_id) {
            let _ = task.trigger_tx.try_send(trigger);
        }
    }

    pub fn status(&self, account_id: &str) -> SyncStatus {
        self.status.get(account_id)
    }
}

#[cfg(test)]
mod tests;
