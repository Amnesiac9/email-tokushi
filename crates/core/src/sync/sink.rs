//! [`SyncSink`] over the local store: persists each batch and tells the UI.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use async_trait::async_trait;

use super::status::StatusBoard;
use crate::events::{CoreEvent, EventSink};
use crate::provider::{RemoteMessage, SyncSink};
use crate::store::Store;
use crate::types::{Flags, SyncProgress};

/// Minimum gap between progress events.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

pub struct StoreSink {
    store:         Store,
    events:        Arc<dyn EventSink>,
    status:        StatusBoard,
    account_id:    String,
    folder_id:     String,
    changed:       bool,
    last_progress: Option<Instant>,
}

impl StoreSink {
    pub fn new(store: Store, events: Arc<dyn EventSink>, status: StatusBoard, account_id: &str, folder_id: &str) -> Self {
        Self {
            store,
            events,
            status,
            account_id: account_id.to_string(),
            folder_id: folder_id.to_string(),
            changed: false,
            last_progress: None,
        }
    }

    fn folder_changed(&self, new_messages: u32) {
        self.events.emit(CoreEvent::FolderChanged {
            account_id:   self.account_id.clone(),
            folder_id:    self.folder_id.clone(),
            new_messages,
        });
    }

    /// Flush the final "changed" notification for anything not yet announced.
    pub fn finish(self) {
        if self.changed {
            self.folder_changed(0);
        }
    }
}

#[async_trait]
impl SyncSink for StoreSink {
    async fn upsert(&mut self, messages: Vec<RemoteMessage>) -> Result<()> {
        if messages.is_empty() {
            return Ok(());
        }
        let new = self.store.upsert_remote(&self.account_id, &self.folder_id, &messages).await?;
        // Announce each batch right away so the list fills in as mail arrives.
        self.folder_changed(new);
        self.changed = false;
        Ok(())
    }

    async fn update_flags(&mut self, changes: Vec<(String, Flags)>) -> Result<()> {
        if !changes.is_empty() {
            self.store.update_remote_flags(&self.account_id, &self.folder_id, &changes).await?;
            self.changed = true;
        }
        Ok(())
    }

    async fn remove(&mut self, remote_ids: Vec<String>) -> Result<()> {
        if !remote_ids.is_empty() {
            self.store.remove_remote(&self.account_id, &self.folder_id, &remote_ids).await?;
            self.changed = true;
        }
        Ok(())
    }

    async fn reset(&mut self) -> Result<()> {
        self.store.reset_folder(&self.account_id, &self.folder_id).await?;
        self.changed = true;
        Ok(())
    }

    async fn update_tags(&mut self, tags: Vec<(String, Vec<String>)>) -> Result<()> {
        if self.store.update_remote_tags(&self.account_id, &self.folder_id, &tags).await? {
            self.changed = true;
        }
        Ok(())
    }

    async fn set_unread_count(&mut self, unread: u32) -> Result<()> {
        if self.store.set_folder_unread(&self.account_id, &self.folder_id, unread).await? {
            self.changed = true;
        }
        Ok(())
    }

    async fn set_total_count(&mut self, total: u32) -> Result<()> {
        if self.store.set_folder_total(&self.account_id, &self.folder_id, total).await? {
            self.changed = true;
        }
        Ok(())
    }

    async fn cached_flags(&mut self) -> Result<Vec<(String, Flags)>> {
        self.store.cached_flags(&self.account_id, &self.folder_id).await
    }

    fn progress(&mut self, done: u32, total: Option<u32>) {
        let finished = total.is_some_and(|t| done >= t);
        let due = self.last_progress.is_none_or(|t| t.elapsed() >= PROGRESS_EVERY);
        if !(due || finished) {
            return;
        }
        self.last_progress = Some(Instant::now());
        let status = self.status.update(&self.account_id, |s| {
            s.progress = Some(SyncProgress { done, total });
        });
        self.events.emit(CoreEvent::SyncStatus { status });
    }
}
