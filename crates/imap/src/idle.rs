//! Push over IMAP IDLE (RFC 2177), on a connection of its own so a long wait
//! never blocks syncing or the UI.

use std::future::Future;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use async_imap::extensions::idle::IdleResponse;
use tokushi_core::MailError;

use crate::conn::ImapSession;

/// Leave IDLE and re-enter it this often.  The RFC allows 29 minutes, but
/// routers and NATs drop quiet connections sooner, and a dead connection is
/// only noticed when we next talk to the server.
const REARM: Duration = Duration::from_secs(5 * 60);
/// Any single command (EXAMINE, IDLE, DONE).
const STEP_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Default)]
pub struct PushState {
    /// Idle between waits, with `folder` selected.
    session: Option<(ImapSession, String)>,
    /// The folder's message count when it was last selected, kept across
    /// reconnects so mail that arrived while disconnected counts as a change.
    exists:  Option<(String, u32)>,
}

impl PushState {
    pub fn take_session(&mut self) -> Option<ImapSession> {
        self.session.take().map(|(s, _)| s)
    }
}

/// Wait for a change in `folder`: `Ok(true)` when the server reported one,
/// `Ok(false)` after [`REARM`] without one.
pub async fn wait<C, F>(state: &mut PushState, folder: &str, connect: C) -> Result<bool>
where
    C: FnOnce() -> F,
    F: Future<Output = Result<ImapSession>>,
{
    let session = match state.session.take() {
        Some((session, selected)) if selected == folder => session,
        _ => {
            let mut session = connect().await?;
            let caps = step(session.capabilities()).await.context("CAPABILITY")?;
            if !caps.has_str("IDLE") {
                return Err(anyhow!(MailError::Invalid("The server doesn't support IDLE".into())));
            }
            let mailbox = step(session.examine(folder)).await.context("EXAMINE")?;
            let before = state.exists.replace((folder.to_string(), mailbox.exists));
            let session = (session, folder.to_string());
            if before.is_some_and(|(f, n)| f == folder && n != mailbox.exists) {
                // Changed while we weren't listening.
                state.session = Some(session);
                return Ok(true);
            }
            session.0
        }
    };

    let mut idle = session.idle();
    step(idle.init()).await.context("IDLE")?;
    let response = {
        // Dropping `_stop` would end the wait at once.
        let (wait, _stop) = idle.wait_with_timeout(REARM);
        wait.await.context("IDLE")?
    };
    let changed = match response {
        IdleResponse::NewData(data) => {
            tracing::trace!(response = ?data.parsed(), "IDLE");
            true
        }
        IdleResponse::Timeout => false,
        // The stream ended: the server closed the connection.
        IdleResponse::ManualInterrupt => {
            return Err(anyhow!(MailError::Network("The mail server closed the push connection".into())));
        }
    };
    match step(idle.done()).await.context("DONE") {
        Ok(session) => state.session = Some((session, folder.to_string())),
        // The server may have said goodbye (BYE counts as new data); report
        // the change and reconnect next time.
        Err(_) if changed => {}
        Err(e) => return Err(e),
    }
    Ok(changed)
}

async fn step<T>(fut: impl Future<Output = async_imap::error::Result<T>>) -> Result<T> {
    match tokio::time::timeout(STEP_TIMEOUT, fut).await {
        Ok(result) => Ok(result?),
        Err(_) => Err(anyhow!(MailError::Network("The mail server stopped responding".into()))),
    }
}
