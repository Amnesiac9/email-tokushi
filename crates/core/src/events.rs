//! Events the core emits for the UI.

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::calendar::{CalendarStatus, ReminderNotice};
use crate::types::{FolderIdChange, OutboxItem, SyncStatus};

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
    /// Mark all as read is running on the server: `done` of `total`
    /// messages (`total` grows while they're counted).  The last one has
    /// `finished`, with `stopped` (the user's Stop) or `error`.
    MarkReadProgress {
        account_id: String,
        folder_id:  String,
        done:       u32,
        total:      u32,
        finished:   bool,
        stopped:    bool,
        error:      Option<String>,
    },
    /// Unread mail just arrived in an account's Inbox (not mail downloaded by
    /// a first sync, a back-fill or "Load older", nor what came in while
    /// Tokushi was closed), for notifications.
    NewMail { account_id: String, folder_id: String, messages: Vec<NewMessage> },
    /// An account's calendar sync started, finished or failed.
    CalendarStatus { status: CalendarStatus },
    /// An account's cached calendars or events changed.
    CalendarChanged { account_id: String },
    /// Event reminders came due (each once).
    Reminders { reminders: Vec<ReminderNotice> },
    /// A message in the outbox started sending, was sent, or failed.
    OutboxChanged { item: OutboxItem },
    /// Translation models are downloading: `done` of `total` bytes.
    TranslationDownload { done: u64, total: u64 },
}

/// A message announced by [`CoreEvent::NewMail`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, sqlx::FromRow)]
pub struct NewMessage {
    /// Local message id.
    pub id:           i64,
    pub from_name:    String,
    pub from_address: String,
    pub subject:      String,
    pub preview:      String,
    /// When it was received (RFC 3339).
    pub date:         String,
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
