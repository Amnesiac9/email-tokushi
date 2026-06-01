use std::{collections::HashMap, sync::Arc};
use tokio::sync::Mutex;
use sqlx::SqlitePool;
use async_imap::Session;
use tokio::net::TcpStream;
use tokio_native_tls::TlsStream;

use crate::auth::oauth::{GraphConsentPending, OAuthPending};
use crate::sync::SyncManager;

pub type ImapSession = Session<TlsStream<TcpStream>>;

pub struct AppState {
    pub db:            SqlitePool,
    pub imap_sessions: Arc<Mutex<HashMap<String, ImapSession>>>,
    pub pending_oauth: Arc<Mutex<Option<OAuthPending>>>,
    /// Holds the in-progress Graph consent flow for an existing account.
    pub pending_graph: Arc<Mutex<Option<GraphConsentPending>>>,
    pub sync_manager:  Arc<SyncManager>,
}
