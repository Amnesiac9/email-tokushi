// ── Per-account IMAP connection pool ─────────────────────────────────────────
//
// One long-lived IMAP connection per account, used by on-demand UI commands
// (folder list, message list, body fetch, flag writes, draft upload).  The
// background sync engine opens its own short-lived connection per cycle so it
// never blocks the UI.
//
// Guarantees:
//   * Accounts never block each other — each has its own lock.
//   * A connection that has been idle for a while is health-checked with NOOP
//     before use and transparently replaced if it is dead (sleep / network
//     change / server idle timeout).
//   * Any operation that times out, loses the connection or desynchronises the
//     protocol stream discards the connection so the next call reconnects.
//   * Operations that fail because the connection dropped are retried once on
//     a fresh connection.  Callers must therefore pass idempotent operations.

use std::{
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{anyhow, Result};
use async_imap::error::Error as ImapError;
use sqlx::SqlitePool;
use tokio::sync::Mutex;

use super::client::{self, ImapSession};
use crate::{auth::oauth, db::queries};

/// Boxed future returned by pool operations; borrows the session for `'s`.
pub type BoxFut<'s, T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 's>>;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// Connections idle longer than this are NOOP-checked before use.
const HEALTH_CHECK_AFTER: Duration = Duration::from_secs(60);
const NOOP_TIMEOUT: Duration = Duration::from_secs(5);
const LOGOUT_TIMEOUT: Duration = Duration::from_secs(2);

struct Conn {
    session:   ImapSession,
    last_used: Instant,
}

type Slot = Arc<Mutex<Option<Conn>>>;

pub struct ImapPool {
    db:    SqlitePool,
    /// Short-lived std lock: only held to look up / insert a slot, never
    /// across an `.await`.
    slots: std::sync::Mutex<HashMap<String, Slot>>,
}

impl ImapPool {
    pub fn new(db: SqlitePool) -> Self {
        Self { db, slots: std::sync::Mutex::new(HashMap::new()) }
    }

    fn slot(&self, account_id: &str) -> Slot {
        let mut slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
        slots.entry(account_id.to_string()).or_default().clone()
    }

    /// Close and forget the connection for an account (account removed or
    /// re-authenticated).
    pub async fn evict(&self, account_id: &str) {
        let slot = {
            let mut slots = self.slots.lock().unwrap_or_else(|p| p.into_inner());
            slots.remove(account_id)
        };
        if let Some(slot) = slot {
            if let Some(mut conn) = slot.lock().await.take() {
                let _ = tokio::time::timeout(LOGOUT_TIMEOUT, conn.session.logout()).await;
            }
        }
    }

    /// Run `op` against the account's connection, (re)connecting as needed.
    ///
    /// `op` may be called twice (once more after a dropped connection), so it
    /// must be idempotent and must own the data it needs (clone inside).
    pub async fn run<T, F>(&self, account_id: &str, op_timeout: Duration, mut op: F) -> Result<T>
    where
        F: for<'s> FnMut(&'s mut ImapSession) -> BoxFut<'s, T>,
    {
        let slot = self.slot(account_id);
        let mut guard = slot.lock().await;

        for attempt in 1..=2 {
            if !Self::healthy(&mut guard).await {
                *guard = None;
            }
            if guard.is_none() {
                let session = self.connect(account_id).await?;
                *guard = Some(Conn { session, last_used: Instant::now() });
            }
            let conn = guard.as_mut().expect("connection was just established");

            match tokio::time::timeout(op_timeout, op(&mut conn.session)).await {
                Ok(Ok(value)) => {
                    conn.last_used = Instant::now();
                    return Ok(value);
                }
                Ok(Err(e)) => {
                    if poisons_session(&e) {
                        *guard = None;
                    } else {
                        conn.last_used = Instant::now();
                    }
                    if attempt == 1 && is_connection_lost(&e) {
                        tracing::warn!(account_id, error = %e, "IMAP connection lost, reconnecting and retrying");
                        continue;
                    }
                    return Err(e);
                }
                Err(_) => {
                    // The command was abandoned mid-flight; the stream state is
                    // unknown, so the connection cannot be reused.
                    *guard = None;
                    return Err(anyhow!(
                        "IMAP operation timed out after {}s",
                        op_timeout.as_secs()
                    ));
                }
            }
        }
        unreachable!("loop always returns by the second attempt")
    }

    /// False if there is a connection that fails a NOOP check.  An absent
    /// connection counts as healthy (nothing to discard).
    async fn healthy(guard: &mut Option<Conn>) -> bool {
        let Some(conn) = guard.as_mut() else { return true };
        if conn.last_used.elapsed() < HEALTH_CHECK_AFTER {
            return true;
        }
        match tokio::time::timeout(NOOP_TIMEOUT, conn.session.noop()).await {
            Ok(Ok(())) => {
                conn.last_used = Instant::now();
                true
            }
            Ok(Err(e)) => {
                tracing::info!(error = %e, "IMAP NOOP failed, replacing idle connection");
                false
            }
            Err(_) => {
                tracing::info!("IMAP NOOP timed out, replacing idle connection");
                false
            }
        }
    }

    async fn connect(&self, account_id: &str) -> Result<ImapSession> {
        let email = queries::get_account_email(&self.db, account_id)
            .await?
            .ok_or_else(|| anyhow!("Account not found"))?;
        let access_token = oauth::refresh_if_needed(account_id).await?;
        tokio::time::timeout(CONNECT_TIMEOUT, client::connect(&email, &access_token))
            .await
            .map_err(|_| anyhow!("IMAP connect timed out after {}s", CONNECT_TIMEOUT.as_secs()))?
    }
}

// ── Error classification ─────────────────────────────────────────────────────

/// The TCP/TLS connection is gone — safe to retry on a new connection.
pub fn is_connection_lost(e: &anyhow::Error) -> bool {
    e.chain().any(|cause| {
        if let Some(err) = cause.downcast_ref::<ImapError>() {
            matches!(err, ImapError::Io(_) | ImapError::ConnectionLost)
        } else {
            cause.downcast_ref::<std::io::Error>().is_some()
        }
    })
}

/// The connection must not be reused: either it is gone, or a parse failure
/// means we no longer know where we are in the response stream.
pub fn poisons_session(e: &anyhow::Error) -> bool {
    is_connection_lost(e)
        || e.chain().any(|cause| {
            matches!(cause.downcast_ref::<ImapError>(), Some(ImapError::Parse(_)))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    fn io_err() -> std::io::Error {
        std::io::Error::new(std::io::ErrorKind::ConnectionReset, "reset")
    }

    #[test]
    fn connection_errors_are_retryable_and_poison() {
        let e: anyhow::Error = ImapError::ConnectionLost.into();
        assert!(is_connection_lost(&e));
        assert!(poisons_session(&e));

        let e: anyhow::Error = ImapError::Io(io_err()).into();
        assert!(is_connection_lost(&e));

        let e: anyhow::Error = io_err().into();
        assert!(is_connection_lost(&e));
    }

    #[test]
    fn context_wrapping_is_seen_through() {
        let e = Err::<(), _>(ImapError::ConnectionLost)
            .context("UID STORE failed")
            .unwrap_err();
        assert!(is_connection_lost(&e));
    }

    #[test]
    fn server_rejections_keep_session() {
        let e: anyhow::Error = ImapError::No("folder does not exist".into()).into();
        assert!(!is_connection_lost(&e));
        assert!(!poisons_session(&e));

        let e: anyhow::Error = ImapError::Bad("bad command".into()).into();
        assert!(!poisons_session(&e));

        let e = anyhow!("Message not found");
        assert!(!poisons_session(&e));
    }

    #[test]
    fn parse_errors_poison_but_do_not_retry() {
        let e: anyhow::Error =
            ImapError::Parse(async_imap::error::ParseError::Unexpected("x".into())).into();
        assert!(poisons_session(&e));
        assert!(!is_connection_lost(&e));
    }
}
