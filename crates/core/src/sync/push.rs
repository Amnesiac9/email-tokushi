//! Push: wait on the server for Inbox changes (IMAP IDLE) and ask the
//! account's engine for a quick Inbox sync whenever one arrives, so new mail
//! shows up within seconds instead of at the next poll.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, watch};

use super::engine::{inbox, Trigger};
use crate::account::SyncMode;
use crate::error::{mail_error_kind, ErrorKind};
use crate::provider::MailProvider;
use crate::store::Store;

const MIN_BACKOFF: Duration = Duration::from_secs(15);
const MAX_BACKOFF: Duration = Duration::from_secs(5 * 60);
/// Before the first sync has listed the folders.
const NO_INBOX_RETRY: Duration = Duration::from_secs(10);

pub(super) async fn run(
    account_id: String,
    provider: Arc<dyn MailProvider>,
    store: Store,
    trigger_tx: mpsc::Sender<Trigger>,
    mut cancel_rx: watch::Receiver<bool>,
) {
    if !provider.supports_push() {
        return;
    }
    // Manual accounts sync only when asked.  Changing the mode restarts the
    // account, and this task with it.
    let manual = store.sync_settings(&account_id).await.is_ok_and(|s| s.sync_mode == SyncMode::Manual);
    if manual {
        return;
    }

    let mut backoff = MIN_BACKOFF;
    loop {
        let Some(inbox) = inbox_id(&store, &account_id).await else {
            if wait_or_cancel(NO_INBOX_RETRY, &mut cancel_rx).await {
                return;
            }
            continue;
        };
        let result = tokio::select! {
            r = provider.wait_for_change(&inbox) => r,
            _ = cancel_rx.changed() => return,
        };
        let pause = match result {
            Ok(changed) => {
                backoff = MIN_BACKOFF;
                if changed {
                    tracing::debug!(account_id, "server reported an Inbox change");
                    let _ = trigger_tx.try_send(Trigger::Inbox);
                }
                None
            }
            Err(e) => match mail_error_kind(&e) {
                Some(ErrorKind::Invalid) => {
                    tracing::info!(account_id, error = %format!("{e:#}"), "push unavailable; polling only");
                    return;
                }
                kind => {
                    // Auth failures are reported by the engine's own syncs.
                    tracing::warn!(account_id, error = %format!("{e:#}"), "push connection failed");
                    let pause = if kind == Some(ErrorKind::Auth) { MAX_BACKOFF } else { backoff };
                    backoff = (backoff * 2).min(MAX_BACKOFF);
                    Some(pause)
                }
            },
        };
        if let Some(pause) = pause {
            if wait_or_cancel(pause, &mut cancel_rx).await {
                return;
            }
        }
        if *cancel_rx.borrow() {
            return;
        }
    }
}

async fn inbox_id(store: &Store, account_id: &str) -> Option<String> {
    let folders = store.folders(account_id).await.ok()?;
    inbox(&folders).map(|f| f.id.clone())
}

/// Sleep for `d`; `true` if the account was stopped meanwhile.
async fn wait_or_cancel(d: Duration, cancel_rx: &mut watch::Receiver<bool>) -> bool {
    tokio::select! {
        _ = tokio::time::sleep(d) => *cancel_rx.borrow(),
        _ = cancel_rx.changed() => true,
    }
}
