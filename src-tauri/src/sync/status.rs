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
    pub account_id: String,
    pub status:     String,
    pub folder:     Option<String>,
    pub error:      Option<String>,
}

/// Emitted on the `sync://new-messages` Tauri event channel.
#[derive(Clone, Serialize)]
pub struct NewMessagesEvent {
    pub account_id:  String,
    pub folder_name: String,
    pub count:       usize,
}
