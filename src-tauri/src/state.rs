use std::{collections::HashMap, sync::Arc};
use tokio::sync::Mutex;
use sqlx::SqlitePool;
use async_imap::Session;
use tokio::net::TcpStream;
use tokio_native_tls::TlsStream;

pub type ImapSession = Session<TlsStream<TcpStream>>;

pub struct AppState {
    pub db: SqlitePool,
    pub imap_sessions: Arc<Mutex<HashMap<String, ImapSession>>>,
}
