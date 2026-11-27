use std::sync::Arc;
use tokio::sync::Mutex;
use sqlx::SqlitePool;

use crate::auth::oauth::{GraphConsentPending, OAuthPending};
use crate::imap::pool::ImapPool;
use crate::sync::SyncManager;

pub struct AppState {
    pub db:            SqlitePool,
    /// One reusable IMAP connection per account for on-demand UI commands.
    pub imap:          Arc<ImapPool>,
    pub pending_oauth: Arc<Mutex<Option<OAuthPending>>>,
    /// Holds the in-progress Graph consent flow for an existing account.
    pub pending_graph: Arc<Mutex<Option<GraphConsentPending>>>,
    pub sync_manager:  Arc<SyncManager>,
}
