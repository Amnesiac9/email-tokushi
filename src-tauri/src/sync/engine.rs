use anyhow::{anyhow, Result};
use futures::StreamExt;
use sqlx::SqlitePool;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, watch};

use crate::{
    auth::oauth,
    db::queries,
    imap::{client, client::ImapSession, pool, sync as imap_sync},
    types::{Folder, MessageMeta},
};
use super::{
    reconcile::{self, Flags},
    settings::{
        get_last_synced_at, get_sync_state, now_rfc3339, reset_sync_state_for_folder,
        upsert_sync_state, SyncSettings, SyncState,
    },
    status::{FolderChangedEvent, NewMessagesEvent, SyncStatus, SyncStatusEvent, SyncStatusKind, SyncStatusMap},
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// Upper bound for one folder (the first sync of a large folder can be slow).
const FOLDER_TIMEOUT: Duration = Duration::from_secs(300);
const LOGOUT_TIMEOUT: Duration = Duration::from_secs(5);
/// Inbox/Sent/Drafts are reconciled every cycle; other folders at most this often.
const SECONDARY_RECONCILE_EVERY: Duration = Duration::from_secs(300);

#[derive(Debug, Default)]
struct FolderOutcome {
    /// Messages newly added to the cache.
    new_messages: usize,
    /// Cached messages were deleted or had their flags changed.
    changed: bool,
}

pub struct AccountSyncEngine {
    account_id: String,
    email:      String,
    db:         SqlitePool,
    app:        AppHandle,
    status_map: SyncStatusMap,
    cancel_rx:  watch::Receiver<bool>,
    trigger_rx: mpsc::Receiver<()>,
    last_synced_at:  Option<String>,
    last_reconciled: HashMap<String, Instant>,
    /// Folders the server refused to SELECT (e.g. `\Noselect` parents).
    unselectable:    HashSet<String>,
}

impl AccountSyncEngine {
    pub fn new(
        account_id: String,
        email:      String,
        db:         SqlitePool,
        app:        AppHandle,
        status_map: SyncStatusMap,
        cancel_rx:  watch::Receiver<bool>,
        trigger_rx: mpsc::Receiver<()>,
    ) -> Self {
        Self {
            account_id, email, db, app, status_map, cancel_rx, trigger_rx,
            last_synced_at:  None,
            last_reconciled: HashMap::new(),
            unselectable:    HashSet::new(),
        }
    }

    pub async fn run(mut self, settings: SyncSettings) {
        let interval = settings.sync_mode.poll_interval();
        tracing::info!(account_id = %self.account_id, ?interval, "sync engine started");

        self.last_synced_at = get_last_synced_at(&self.db, &self.account_id)
            .await
            .unwrap_or_default();

        // Initial sync immediately on startup
        self.run_sync_cycle(&settings).await;

        loop {
            tokio::select! {
                _ = tokio::time::sleep(interval) => {}
                _ = self.trigger_rx.recv() => {
                    tracing::debug!(account_id = %self.account_id, "manual sync trigger");
                }
                _ = self.cancel_rx.changed() => break,
            }

            if *self.cancel_rx.borrow() {
                break;
            }

            self.run_sync_cycle(&settings).await;
        }

        tracing::info!(account_id = %self.account_id, "sync engine stopped");
    }

    async fn run_sync_cycle(&mut self, settings: &SyncSettings) {
        self.emit_status(SyncStatusKind::Syncing, None, None).await;
        match self.sync_account(settings).await {
            Ok(()) => {
                self.last_synced_at = Some(now_rfc3339());
                self.emit_status(SyncStatusKind::Idle, None, None).await;
            }
            Err(e) => {
                tracing::warn!(account_id = %self.account_id, error = %e, "sync cycle failed");
                self.emit_status(SyncStatusKind::Error, None, Some(e.to_string())).await;
            }
        }
    }

    async fn sync_account(&mut self, settings: &SyncSettings) -> Result<()> {
        let access_token = oauth::refresh_if_needed(&self.account_id).await?;

        let mut session = tokio::time::timeout(
            CONNECT_TIMEOUT,
            client::connect(&self.email, &access_token),
        )
        .await
        .map_err(|_| anyhow!("IMAP connect timed out"))??;

        let result = self.sync_folders(&mut session, settings).await;
        let _ = tokio::time::timeout(LOGOUT_TIMEOUT, session.logout()).await;
        result
    }

    async fn sync_folders(&mut self, session: &mut ImapSession, settings: &SyncSettings) -> Result<()> {
        // Refresh the folder list so new/renamed/deleted folders are picked up.
        let folders = match imap_sync::list_folders(session).await {
            Ok(list) if !list.is_empty() => {
                queries::replace_folders(&self.db, &self.account_id, &list).await?;
                list
            }
            Ok(_) => queries::get_cached_folders(&self.db, &self.account_id).await?,
            Err(e) if pool::poisons_session(&e) => return Err(e),
            Err(e) => {
                tracing::warn!(error = %e, "IMAP LIST failed during sync; using cached folders");
                queries::get_cached_folders(&self.db, &self.account_id).await?
            }
        };

        let mut priority_error = None;

        for (folder_name, is_priority) in Self::sync_order(&folders) {
            if *self.cancel_rx.borrow() {
                break;
            }
            if self.unselectable.contains(&folder_name) {
                continue;
            }

            let reconcile = is_priority
                || self
                    .last_reconciled
                    .get(&folder_name)
                    .map_or(true, |t| t.elapsed() >= SECONDARY_RECONCILE_EVERY);

            self.emit_status(SyncStatusKind::Syncing, Some(&folder_name), None).await;

            let result = tokio::time::timeout(
                FOLDER_TIMEOUT,
                self.sync_folder(session, &folder_name, settings, reconcile),
            )
            .await;

            match result {
                Ok(Ok(outcome)) => {
                    if reconcile {
                        self.last_reconciled.insert(folder_name.clone(), Instant::now());
                    }
                    if outcome.new_messages > 0 {
                        self.app.emit("sync://new-messages", NewMessagesEvent {
                            account_id:  self.account_id.clone(),
                            folder_name: folder_name.clone(),
                            count:       outcome.new_messages,
                        }).ok();
                    }
                    if outcome.changed {
                        self.app.emit("sync://folder-changed", FolderChangedEvent {
                            account_id:  self.account_id.clone(),
                            folder_name: folder_name.clone(),
                        }).ok();
                    }
                }
                Ok(Err(e)) if pool::poisons_session(&e) => return Err(e),
                Ok(Err(e)) => {
                    if is_no_response(&e) && !is_priority {
                        tracing::info!(folder = %folder_name, error = %e, "folder not selectable; skipping from now on");
                        self.unselectable.insert(folder_name);
                    } else {
                        tracing::warn!(folder = %folder_name, error = %e, "folder sync failed");
                        if is_priority {
                            priority_error = Some(e);
                        }
                    }
                }
                // The connection is mid-command and unusable; abort this cycle.
                Err(_) => return Err(anyhow!("timed out syncing folder '{}'", folder_name)),
            }
        }

        match priority_error {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    async fn sync_folder(
        &self,
        session: &mut ImapSession,
        folder_name: &str,
        settings: &SyncSettings,
        reconcile: bool,
    ) -> Result<FolderOutcome> {
        let mut outcome = FolderOutcome::default();

        let mailbox = session.select(folder_name).await?;
        let server_uid_validity = mailbox.uid_validity.unwrap_or(0);
        let server_uid_next     = mailbox.uid_next.unwrap_or(1);

        let sync_state = get_sync_state(&self.db, &self.account_id, folder_name).await?;

        // UIDVALIDITY mismatch → wipe local cache and treat as first sync
        let mut last_uid = match sync_state {
            Some(s) if s.uid_validity != 0 && s.uid_validity != server_uid_validity => {
                tracing::info!(
                    folder = folder_name, old = s.uid_validity, new = server_uid_validity,
                    "UIDVALIDITY changed, resetting folder cache",
                );
                reset_sync_state_for_folder(&self.db, &self.account_id, folder_name).await?;
                outcome.changed = true;
                0
            }
            Some(s) => s.last_uid,
            None => 0,
        };
        let first_sync = last_uid == 0;

        // ── 1. New messages ──────────────────────────────────────────────────
        let uid_set: Option<String> = if first_sync {
            match settings.sync_lookback.since_date_string() {
                Some(since) => {
                    let uids = session.uid_search(format!("SINCE {}", since)).await?;
                    (!uids.is_empty()).then(|| reconcile::compress_uids(uids))
                }
                None => (mailbox.exists > 0).then(|| "1:*".to_string()),
            }
        } else if last_uid + 1 < server_uid_next {
            Some(format!("{}:*", last_uid + 1))
        } else {
            None
        };

        if let Some(uid_set) = uid_set {
            let messages: Vec<MessageMeta> = fetch_meta(session, &uid_set)
                .await?
                .into_iter()
                // `n:*` returns the newest message even when its UID < n.
                .filter(|m| first_sync || m.uid > last_uid)
                .collect();

            if !messages.is_empty() {
                let before = queries::count_messages(&self.db, &self.account_id, folder_name).await?;
                queries::cache_messages(&self.db, &self.account_id, folder_name, &messages).await?;
                let after = queries::count_messages(&self.db, &self.account_id, folder_name).await?;
                outcome.new_messages = (after - before).max(0) as usize;

                let max_uid = messages.iter().map(|m| m.uid).max().unwrap_or(last_uid);
                last_uid = last_uid.max(max_uid);
            }
        }
        // Everything below UIDNEXT has now been considered.
        last_uid = last_uid.max(server_uid_next.saturating_sub(1));

        // ── 2. Reconcile cached messages (deletions, moves, flag changes) ────
        if reconcile && !first_sync {
            let cached = queries::get_cached_flags(&self.db, &self.account_id, folder_name).await?;
            if let Some(min_uid) = cached.iter().map(|(uid, _)| *uid).min() {
                let server = if mailbox.exists == 0 {
                    HashMap::new()
                } else {
                    fetch_flags(session, min_uid).await?
                };
                let plan = reconcile::plan(&cached, &server);
                if !plan.is_empty() {
                    tracing::debug!(
                        folder = folder_name,
                        deleted = plan.deleted.len(),
                        updated = plan.updated.len(),
                        "reconciled folder",
                    );
                    queries::apply_reconcile(&self.db, &self.account_id, folder_name, &plan).await?;
                    outcome.changed = true;
                }
            }
        }

        upsert_sync_state(&self.db, &SyncState {
            account_id:     self.account_id.clone(),
            folder_name:    folder_name.to_string(),
            last_uid,
            uid_validity:   server_uid_validity,
            last_synced_at: Some(now_rfc3339()),
        }).await?;

        Ok(outcome)
    }

    /// Inbox, Sent, Drafts first (flagged `true` = priority), then every other folder.
    fn sync_order(folders: &[Folder]) -> Vec<(String, bool)> {
        let mut out: Vec<(String, bool)> = Vec::new();
        let priority = [
            folders.iter().find(|f| {
                f.special_use.as_deref() == Some("Inbox") || f.name.eq_ignore_ascii_case("inbox")
            }),
            folders.iter().find(|f| f.special_use.as_deref() == Some("Sent")),
            folders.iter().find(|f| f.special_use.as_deref() == Some("Drafts")),
        ];
        for f in priority.into_iter().flatten() {
            if !out.iter().any(|(n, _)| n == &f.name) {
                out.push((f.name.clone(), true));
            }
        }
        for f in folders {
            if !out.iter().any(|(n, _)| n == &f.name) {
                out.push((f.name.clone(), false));
            }
        }
        out
    }

    async fn emit_status(&self, kind: SyncStatusKind, folder: Option<&str>, error: Option<String>) {
        let status = SyncStatus {
            account_id:     self.account_id.clone(),
            status:         kind,
            folder:         folder.map(str::to_string),
            last_synced_at: self.last_synced_at.clone(),
            error,
        };

        self.status_map
            .write()
            .await
            .insert(self.account_id.clone(), status.clone());

        self.app.emit("sync://status", SyncStatusEvent::from(status)).ok();
    }
}

/// UID FETCH envelopes + preview.  Fails if any response item fails, so a
/// partial result never advances the sync state.
async fn fetch_meta(session: &mut ImapSession, uid_set: &str) -> Result<Vec<MessageMeta>> {
    let fetches = session
        .uid_fetch(uid_set, "(UID FLAGS ENVELOPE BODY.PEEK[TEXT]<0.200>)")
        .await?
        .collect::<Vec<_>>()
        .await;
    let mut out = Vec::with_capacity(fetches.len());
    for fetch in fetches {
        if let Some(meta) = imap_sync::parse_message_meta(&fetch?) {
            out.push(meta);
        }
    }
    Ok(out)
}

/// Current flags for every message with UID ≥ `min_uid`.  Must be complete:
/// a UID missing from the result is treated as deleted.
async fn fetch_flags(session: &mut ImapSession, min_uid: u32) -> Result<HashMap<u32, Flags>> {
    let fetches = session
        .uid_fetch(format!("{}:*", min_uid), "(UID FLAGS)")
        .await?
        .collect::<Vec<_>>()
        .await;
    let mut out = HashMap::with_capacity(fetches.len());
    for fetch in fetches {
        let fetch = fetch?;
        // Responses to UID FETCH always carry UID; anything else is unsolicited.
        if let Some(uid) = fetch.uid {
            out.insert(uid, Flags::from_fetch(&fetch));
        }
    }
    Ok(out)
}

fn is_no_response(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        matches!(c.downcast_ref::<async_imap::error::Error>(), Some(async_imap::error::Error::No(_)))
    })
}
