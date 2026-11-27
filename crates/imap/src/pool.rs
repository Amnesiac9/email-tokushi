//! A reusable, self-healing IMAP connection.
//!
//! Each [`ConnSlot`] holds at most one connection.  [`ConnSlot::lease`] locks
//! it, NOOP-checks it if it has been idle, and reconnects if needed.  A lease
//! that isn't marked [`Lease::ok`] discards its connection when dropped, so a
//! failed, timed-out, or cancelled operation never leaves a half-read stream
//! behind for the next caller.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use async_imap::error::Error as ImapError;
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokushi_core::MailError;

use crate::conn::ImapSession;

pub type BoxFut<'s, T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 's>>;

const HEALTH_CHECK_AFTER: Duration = Duration::from_secs(60);
/// Reconnect sessions older than this, so a session whose view of the
/// mailbox has gone stale can't linger for hours.
const MAX_AGE: Duration = Duration::from_secs(20 * 60);
const NOOP_TIMEOUT: Duration = Duration::from_secs(5);
const LOGOUT_TIMEOUT: Duration = Duration::from_secs(2);

struct Conn {
    session:   ImapSession,
    created:   Instant,
    last_used: Instant,
}

#[derive(Clone, Default)]
pub struct ConnSlot(Arc<Mutex<Option<Conn>>>);

pub struct Lease {
    guard: OwnedMutexGuard<Option<Conn>>,
    ok:    bool,
}

impl ConnSlot {
    /// Lock the slot, making sure it holds a live connection.
    pub async fn lease<C, F>(&self, connect: C) -> Result<Lease>
    where
        C: FnOnce() -> F,
        F: Future<Output = Result<ImapSession>>,
    {
        let mut guard = self.0.clone().lock_owned().await;
        if guard.as_ref().is_some_and(|c| c.created.elapsed() >= MAX_AGE) {
            if let Some(mut old) = guard.take() {
                let _ = tokio::time::timeout(LOGOUT_TIMEOUT, old.session.logout()).await;
            }
        }
        if let Some(conn) = guard.as_mut() {
            if conn.last_used.elapsed() >= HEALTH_CHECK_AFTER {
                match tokio::time::timeout(NOOP_TIMEOUT, conn.session.noop()).await {
                    Ok(Ok(())) => conn.last_used = Instant::now(),
                    _ => {
                        tracing::info!("idle IMAP connection is dead; reconnecting");
                        *guard = None;
                    }
                }
            }
        }
        if guard.is_none() {
            let now = Instant::now();
            *guard = Some(Conn { session: connect().await?, created: now, last_used: now });
        }
        Ok(Lease { guard, ok: false })
    }

    pub async fn close(&self) {
        if let Some(mut conn) = self.0.lock().await.take() {
            let _ = tokio::time::timeout(LOGOUT_TIMEOUT, conn.session.logout()).await;
        }
    }
}

impl Lease {
    pub fn session(&mut self) -> &mut ImapSession {
        &mut self.guard.as_mut().expect("lease always holds a connection").session
    }

    /// Keep the connection for reuse.
    pub fn ok(&mut self) {
        if let Some(conn) = self.guard.as_mut() {
            conn.last_used = Instant::now();
        }
        self.ok = true;
    }

    /// Keep the connection unless `e` means it's unusable.
    pub fn settle(&mut self, e: &anyhow::Error) {
        if !poisons_session(e) {
            self.ok();
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if !self.ok {
            self.guard.take();
        }
    }
}

/// Run an idempotent operation on the slot's connection, retrying once on a
/// fresh connection if the old one had dropped.  `op` must own its data.
pub async fn run<T, C, F, Op>(slot: &ConnSlot, timeout: Duration, connect: C, mut op: Op) -> Result<T>
where
    C: Fn() -> F,
    F: Future<Output = Result<ImapSession>>,
    Op: for<'s> FnMut(&'s mut ImapSession) -> BoxFut<'s, T>,
{
    for attempt in 1..=2 {
        let mut lease = slot.lease(&connect).await?;
        match tokio::time::timeout(timeout, op(lease.session())).await {
            Ok(Ok(value)) => {
                lease.ok();
                return Ok(value);
            }
            Ok(Err(e)) => {
                lease.settle(&e);
                if attempt == 1 && is_connection_lost(&e) {
                    tracing::warn!(error = %e, "IMAP connection lost; retrying on a new connection");
                    continue;
                }
                return Err(classify(e));
            }
            Err(_) => {
                return Err(anyhow!(MailError::Network(format!(
                    "The mail server didn't respond within {}s",
                    timeout.as_secs()
                ))));
            }
        }
    }
    unreachable!("the loop returns by the second attempt")
}

// ── Error classification ─────────────────────────────────────────────────────

/// The TCP/TLS connection is gone — safe to retry on a new connection.
pub fn is_connection_lost(e: &anyhow::Error) -> bool {
    e.chain().any(|cause| {
        if let Some(err) = cause.downcast_ref::<ImapError>() {
            matches!(err, ImapError::Io(_) | ImapError::ConnectionLost)
        } else {
            cause.downcast_ref::<std::io::Error>().is_some()
                || matches!(cause.downcast_ref::<MailError>(), Some(MailError::Network(_)))
        }
    })
}

/// The connection must not be reused: it's gone, or a parse failure means we
/// no longer know where we are in the response stream.
pub fn poisons_session(e: &anyhow::Error) -> bool {
    is_connection_lost(e)
        || e.chain().any(|c| matches!(c.downcast_ref::<ImapError>(), Some(ImapError::Parse(_))))
}

/// Tag low-level IMAP failures with a [`MailError`] kind for the UI.
pub fn classify(e: anyhow::Error) -> anyhow::Error {
    if tokushi_core::error::mail_error_kind(&e).is_some() {
        e
    } else if is_connection_lost(&e) {
        let msg = format!("{e:#}");
        e.context(MailError::Network(format!("Lost connection to the mail server ({msg})")))
    } else {
        e
    }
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
        for e in [
            anyhow::Error::from(ImapError::ConnectionLost),
            anyhow::Error::from(ImapError::Io(io_err())),
            anyhow::Error::from(io_err()),
            anyhow!(MailError::Network("x".into())),
        ] {
            assert!(is_connection_lost(&e));
            assert!(poisons_session(&e));
        }
    }

    #[test]
    fn context_wrapping_is_seen_through() {
        let e = Err::<(), _>(ImapError::ConnectionLost).context("UID STORE").unwrap_err();
        assert!(is_connection_lost(&e));
        assert_eq!(
            tokushi_core::error::mail_error_kind(&classify(e)),
            Some(tokushi_core::ErrorKind::Network)
        );
    }

    #[test]
    fn server_rejections_keep_session() {
        for e in [
            anyhow::Error::from(ImapError::No("no such folder".into())),
            anyhow::Error::from(ImapError::Bad("bad command".into())),
            anyhow!("Message not found"),
        ] {
            assert!(!poisons_session(&e));
        }
    }

    #[test]
    fn parse_errors_poison_but_do_not_retry() {
        let e = anyhow::Error::from(ImapError::Parse(async_imap::error::ParseError::Unexpected("x".into())));
        assert!(poisons_session(&e));
        assert!(!is_connection_lost(&e));
    }
}
