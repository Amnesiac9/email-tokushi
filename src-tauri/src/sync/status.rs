use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncStatusKind {
    Idle,
    Syncing,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncStatus {
    pub account_id:     String,
    pub status:         SyncStatusKind,
    pub folder:         Option<String>,
    pub last_synced_at: Option<String>,
    pub error:          Option<String>,
}

pub type SyncStatusMap = Arc<RwLock<HashMap<String, SyncStatus>>>;

/// Emitted on the `sync://status` Tauri event channel.
#[derive(Clone, Serialize)]
pub struct SyncStatusEvent {
    pub account_id:     String,
    pub status:         SyncStatusKind,
    pub folder:         Option<String>,
    /// RFC 3339 UTC time of the last fully successful sync cycle.
    pub last_synced_at: Option<String>,
    pub error:          Option<String>,
}

impl From<SyncStatus> for SyncStatusEvent {
    fn from(s: SyncStatus) -> Self {
        Self {
            account_id:     s.account_id,
            status:         s.status,
            folder:         s.folder,
            last_synced_at: s.last_synced_at,
            error:          s.error,
        }
    }
}

/// Emitted on the `sync://new-messages` Tauri event channel.
#[derive(Clone, Serialize)]
pub struct NewMessagesEvent {
    pub account_id:  String,
    pub folder_name: String,
    pub count:       usize,
}

/// Emitted on `sync://folder-changed` when cached messages in a folder were
/// deleted or had flags changed by another client.
#[derive(Clone, Serialize)]
pub struct FolderChangedEvent {
    pub account_id:  String,
    pub folder_name: String,
}
