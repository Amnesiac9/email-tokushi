//! Events the core emits for the UI.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::types::SyncStatus;

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CoreEvent {
    /// An account's sync state, current folder, or progress changed.
    SyncStatus { status: SyncStatus },
    /// Cached messages in a folder were added, removed, or changed.
    FolderChanged { account_id: String, folder_id: String, new_messages: u32 },
    /// The folder list of an account changed.
    FoldersChanged { account_id: String },
    /// Unread mail just arrived in an account's Inbox (not mail downloaded by
    /// a first sync, a back-fill or "Load older"), for notifications.
    NewMail { account_id: String, folder_id: String, messages: Vec<NewMessage> },
}

/// A message announced by [`CoreEvent::NewMail`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct NewMessage {
    /// Local message id.
    pub id:           i64,
    pub from_name:    String,
    pub from_address: String,
    pub subject:      String,
    pub preview:      String,
}

/// Where the core sends events (the Tauri shell forwards them to the webview).
pub trait EventSink: Send + Sync {
    fn emit(&self, event: CoreEvent);
}

/// Discards events (tests, headless use).
pub struct NullEvents;

impl EventSink for NullEvents {
    fn emit(&self, _event: CoreEvent) {}
}
