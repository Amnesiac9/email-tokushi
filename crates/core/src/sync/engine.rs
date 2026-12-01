//! Per-account background sync loop.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use chrono::NaiveDate;
use tokio::sync::{mpsc, watch};

use super::sink::StoreSink;
use super::status::StatusBoard;
use crate::error::{mail_error_kind, ErrorKind, MailError};
use crate::events::{CoreEvent, EventSink};
use crate::provider::{MailProvider, SyncRequest};
use crate::store::{now_rfc3339, Store};
use crate::types::{Folder, SyncState};

/// Upper bound for one folder (the first sync of a big folder is slow).
const FOLDER_TIMEOUT: Duration = Duration::from_secs(600);
/// Inbox/Sent/Drafts are fully reconciled every cycle; other folders at most this often.
const SECONDARY_RECONCILE_EVERY: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trigger {
    /// Run a full cycle now.
    All,
    /// Sync this folder as soon as possible (the user opened it).
    Folder(String),
    /// The server reported an Inbox change (push): sync it quietly.
    Inbox,
}

pub struct AccountEngine {
    pub(super) account_id: String,
    pub(super) provider:   Arc<dyn MailProvider>,
    pub(super) store:      Store,
    pub(super) events:     Arc<dyn EventSink>,
    pub(super) status:     StatusBoard,
    pub(super) cancel_rx:  watch::Receiver<bool>,
    pub(super) trigger_rx: mpsc::Receiver<Trigger>,
    pub(super) last_reconciled: HashMap<String, Instant>,
    /// Folders the server refuses to open (e.g. IMAP `\Noselect` parents).
    pub(super) unselectable: HashSet<String>,
    /// Folders synced since the engine started.  The first sync catches up
    /// on mail that came in while Tokushi was closed: not announced.
    pub(super) caught_up: HashSet<String>,
}

impl AccountEngine {
    pub async fn run(mut self) {
        tracing::info!(account_id = %self.account_id, "sync engine started");
        let last = self.store.last_synced_at(&self.account_id).await.unwrap_or_default();
        self.publish(|s| s.last_synced_at = last);

        // Manual accounts sync on request only, but need their folder list once.
        let manual = self.poll_interval().await.is_none();
        let has_folders = self.store.folders(&self.account_id).await.is_ok_and(|f| !f.is_empty());
        if !manual || !has_folders {
            self.cycle().await;
        }
        let mut last_full = Instant::now();

        loop {
            // Manual: no timer at all, only triggers (opening a folder, Sync).
            let interval = self.poll_interval().await;
            let wait = interval.map(|interval| {
                let until_full = interval.saturating_sub(last_full.elapsed());
                let check = inbox_check(self.provider.inbox_check_interval(), interval);
                check.map_or(until_full, |c| c.min(until_full))
            });
            let timer = async {
                match wait {
                    Some(wait) => tokio::time::sleep(wait).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                _ = timer => {
                    let interval = interval.expect("timer only fires with an interval");
                    if last_full.elapsed() >= interval {
                        self.cycle().await;
                        last_full = Instant::now();
                    } else {
                        self.check_inbox().await;
                    }
                }
                trigger = self.trigger_rx.recv() => match trigger {
                    Some(first) => self.handle_triggers(first).await,
                    None => break,
                },
                _ = self.cancel_rx.changed() => break,
            }
            if self.cancelled() {
                break;
            }
        }
        tracing::info!(account_id = %self.account_id, "sync engine stopped");
    }

    async fn poll_interval(&self) -> Option<Duration> {
        match self.store.sync_settings(&self.account_id).await {
            Ok(s) => s.sync_mode.poll_interval(),
            Err(_) => Some(Duration::from_secs(1800)),
        }
    }

    fn cancelled(&self) -> bool {
        *self.cancel_rx.borrow()
    }

    fn publish(&self, f: impl FnOnce(&mut crate::types::SyncStatus)) {
        let status = self.status.update(&self.account_id, f);
        self.events.emit(CoreEvent::SyncStatus { status });
    }

    async fn window(&self) -> Option<NaiveDate> {
        self.store
            .sync_settings(&self.account_id)
            .await
            .ok()
            .and_then(|s| s.sync_lookback.since())
    }

    /// Run `first` plus anything queued behind it, once each (a bulk delete
    /// asks for the Trash folder once per message).
    async fn handle_triggers(&mut self, first: Trigger) {
        let mut pending = coalesce(first, std::iter::from_fn(|| self.trigger_rx.try_recv().ok()));
        if pending.contains(&Trigger::All) {
            pending.clear();
            self.cycle().await;
        }
        for trigger in pending {
            match trigger {
                Trigger::Folder(id) => self.sync_single(&id).await,
                Trigger::Inbox => self.check_inbox().await,
                Trigger::All => {}
            }
        }
    }

    /// Quick Inbox sync between full cycles.  Quiet: no "syncing" state, so
    /// the UI doesn't flicker every minute; only failures are reported.
    async fn check_inbox(&mut self) {
        let folders = self.store.folders(&self.account_id).await.unwrap_or_default();
        let Some(inbox) = inbox(&folders).cloned() else { return };
        let since = self.window().await;
        if let Err(e) = self.sync_folder(&inbox, since, true).await {
            tracing::warn!(account_id = %self.account_id, error = %format!("{e:#}"), "inbox check failed");
            if fatal(&e) {
                self.publish(|s| {
                    s.state = SyncState::Error;
                    s.error = Some(format!("{e:#}"));
                });
            }
        }
        self.publish(|s| {
            s.folder_id = None;
            s.progress = None;
        });
    }

    /// One user-requested folder, outside a full cycle.
    async fn sync_single(&mut self, folder_id: &str) {
        let folders = self.store.folders(&self.account_id).await.unwrap_or_default();
        let Some(folder) = folders.into_iter().find(|f| f.id == folder_id) else { return };
        let since = self.window().await;
        self.publish(|s| {
            s.state = SyncState::Syncing;
            s.error = None;
        });
        let result = self.sync_folder(&folder, since, true).await;
        self.publish(|s| {
            s.folder_id = None;
            s.progress = None;
            match &result {
                Ok(()) => s.state = SyncState::Idle,
                Err(e) => {
                    s.state = SyncState::Error;
                    s.error = Some(format!("{e:#}"));
                }
            }
        });
    }

    async fn cycle(&mut self) {
        self.publish(|s| {
            s.state = SyncState::Syncing;
            s.error = None;
        });
        let result = self.sync_all().await;
        if let Err(e) = &result {
            tracing::warn!(account_id = %self.account_id, error = %format!("{e:#}"), "sync cycle failed");
        }
        self.publish(|s| {
            s.folder_id = None;
            s.progress = None;
            match &result {
                Ok(()) => {
                    s.state = SyncState::Idle;
                    s.last_synced_at = Some(now_rfc3339());
                }
                Err(e) => {
                    s.state = SyncState::Error;
                    s.error = Some(format!("{e:#}"));
                }
            }
        });
    }

    async fn sync_all(&mut self) -> Result<()> {
        // Refresh the folder list so new/renamed/deleted folders are picked up.
        let listing = self.store.lock_folders(&self.account_id).await;
        let folders = match self.provider.list_folders().await {
            Ok(list) => {
                if self.store.replace_folders(&self.account_id, &list).await? {
                    self.events.emit(CoreEvent::FoldersChanged {
                        account_id: self.account_id.clone(),
                        renamed:    Vec::new(),
                    });
                }
                list
            }
            Err(e) if fatal(&e) => return Err(e),
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "folder list failed; using cached folders");
                self.store.folders(&self.account_id).await?
            }
        };
        drop(listing);

        // Enforce the sync window.
        let since = self.window().await;
        if let Some(since) = since {
            for pruned in self.store.prune_before(&self.account_id, since).await? {
                tracing::debug!(folder = %pruned.folder_id, removed = pruned.removed, "pruned mail outside sync window");
                self.events.emit(CoreEvent::FolderChanged {
                    account_id:   self.account_id.clone(),
                    folder_id:    pruned.folder_id,
                    new_messages: 0,
                });
            }
        }

        let mut synced: HashSet<String> = HashSet::new();
        let mut priority_error = None;

        for (folder, is_priority) in sync_order(&folders) {
            if self.cancelled() {
                break;
            }
            // Folders the user just opened jump the queue, as does an Inbox
            // the server says changed (even if this cycle already synced it).
            while let Ok(trigger) = self.trigger_rx.try_recv() {
                let (f, again) = match &trigger {
                    Trigger::Folder(id) => (folders.iter().find(|f| &f.id == id), false),
                    Trigger::Inbox => (inbox(&folders), true),
                    Trigger::All => (None, false),
                };
                if let Some(f) = f {
                    if synced.insert(f.id.clone()) || again {
                        self.sync_folder(f, since, true).await.or_else(non_fatal)?;
                    }
                }
            }
            if synced.contains(&folder.id) || self.unselectable.contains(&folder.id) {
                continue;
            }

            let full = is_priority
                || self
                    .last_reconciled
                    .get(&folder.id)
                    .is_none_or(|t| t.elapsed() >= SECONDARY_RECONCILE_EVERY);

            match self.sync_folder(folder, since, full).await {
                Ok(()) => {
                    synced.insert(folder.id.clone());
                }
                Err(e) if fatal(&e) => return Err(e),
                Err(e) => {
                    let kind = mail_error_kind(&e);
                    if !is_priority && matches!(kind, Some(ErrorKind::Invalid | ErrorKind::NotFound)) {
                        tracing::info!(folder = %folder.id, error = %format!("{e:#}"), "folder can't be synced; skipping from now on");
                        self.unselectable.insert(folder.id.clone());
                    } else {
                        tracing::warn!(folder = %folder.id, error = %format!("{e:#}"), "folder sync failed");
                        if is_priority {
                            priority_error = Some(e);
                        }
                    }
                }
            }
        }

        priority_error.map_or(Ok(()), Err)
    }

    async fn sync_folder(&mut self, folder: &Folder, since: Option<NaiveDate>, full: bool) -> Result<()> {
        self.publish(|s| {
            s.folder_id = Some(folder.id.clone());
            s.progress = None;
        });

        let cursor = self.store.folder_cursor(&self.account_id, &folder.id).await?;
        let mut sink = StoreSink::new(
            self.store.clone(),
            self.events.clone(),
            self.status.clone(),
            &self.account_id,
            &folder.id,
            is_inbox(folder) && self.caught_up.contains(&folder.id),
        );
        let request = SyncRequest { folder, cursor, since, full_reconcile: full };

        let new_cursor = tokio::time::timeout(FOLDER_TIMEOUT, self.provider.sync_folder(request, &mut sink))
            .await
            .map_err(|_| anyhow!(MailError::Network(format!("timed out syncing '{}'", folder.name))))??;

        self.store
            .set_folder_cursor(&self.account_id, &folder.id, Some(&new_cursor), &now_rfc3339())
            .await?;
        sink.finish();
        self.caught_up.insert(folder.id.clone());
        if full {
            self.last_reconciled.insert(folder.id.clone(), Instant::now());
        }
        Ok(())
    }
}

/// Interval for quick Inbox checks between full cycles: the provider's, when
/// it's shorter than the full cycle.  Like IMAP IDLE, this runs in every mode
/// but manual (which has no timer at all).
pub(crate) fn inbox_check(provider: Option<Duration>, full_interval: Duration) -> Option<Duration> {
    provider.filter(|c| *c < full_interval)
}

/// `first` followed by `queued`, without repeats, in arrival order.
pub(crate) fn coalesce(first: Trigger, queued: impl Iterator<Item = Trigger>) -> Vec<Trigger> {
    let mut out = vec![first];
    for t in queued {
        if !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

/// Errors that make the rest of the cycle pointless.
fn fatal(e: &anyhow::Error) -> bool {
    matches!(mail_error_kind(e), Some(ErrorKind::Auth | ErrorKind::Network))
}

fn non_fatal(e: anyhow::Error) -> Result<()> {
    if fatal(&e) {
        Err(e)
    } else {
        tracing::warn!(error = %format!("{e:#}"), "folder sync failed");
        Ok(())
    }
}

pub(crate) fn inbox(folders: &[Folder]) -> Option<&Folder> {
    folders.iter().find(|f| is_inbox(f))
}

fn is_inbox(folder: &Folder) -> bool {
    folder.special_use.as_deref() == Some("Inbox") || folder.id.eq_ignore_ascii_case("inbox")
}

/// Inbox, Sent, Drafts first (`true` = priority), then every other folder.
pub fn sync_order(folders: &[Folder]) -> Vec<(&Folder, bool)> {
    let mut out: Vec<(&Folder, bool)> = Vec::new();
    let priority = [
        inbox(folders),
        folders.iter().find(|f| f.special_use.as_deref() == Some("Sent")),
        folders.iter().find(|f| f.special_use.as_deref() == Some("Drafts")),
    ];
    for f in priority.into_iter().flatten() {
        if !out.iter().any(|(o, _)| o.id == f.id) {
            out.push((f, true));
        }
    }
    for f in folders {
        if !out.iter().any(|(o, _)| o.id == f.id) {
            out.push((f, false));
        }
    }
    out
}
