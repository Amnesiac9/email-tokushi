//! Events the core emits for the UI.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::types::{FolderIdChange, SyncStatus};

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CoreEvent {
    /// An account's sync state, current folder, or progress changed.
    SyncStatus { status: SyncStatus },
    /// Cached messages in a folder were added, removed, or changed.
    FolderChanged { account_id: String, folder_id: String, new_messages: u32 },
    /// The folder list of an account changed.  `renamed`: folders whose ids
    /// changed (an IMAP folder renamed or moved), so the UI can carry their
    /// settings over before it sees the new list.
    FoldersChanged {
        account_id: String,
        #[serde(default)]
        renamed:    Vec<FolderIdChange>,
    },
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
