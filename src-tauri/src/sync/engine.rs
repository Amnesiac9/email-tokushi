use anyhow::Result;
use futures::StreamExt;
use sqlx::SqlitePool;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, watch};

use crate::{
    auth::oauth,
    db::queries,
    imap::{client, sync as imap_sync},
    types::Folder,
};
use super::{
    settings::{
        get_sync_state, reset_sync_state_for_folder, upsert_sync_state,
        SyncSettings, SyncState,
    },
    status::{NewMessagesEvent, SyncStatusEvent, SyncStatusKind, SyncStatusMap},
};

pub struct AccountSyncEngine {
    account_id: String,
    email:      String,
    db:         SqlitePool,
    app:        AppHandle,
    status_map: SyncStatusMap,
    cancel_rx:  watch::Receiver<bool>,
    trigger_rx: mpsc::Receiver<()>,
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
        Self { account_id, email, db, app, status_map, cancel_rx, trigger_rx }
    }

    pub async fn run(mut self, settings: SyncSettings) {
        let interval = settings.sync_mode.poll_interval();
        eprintln!("[sync] engine started for {} (interval={:?})", self.account_id, interval);

        // Initial sync immediately on startup
        self.run_sync_cycle(&settings).await;

        loop {
            tokio::select! {
                _ = tokio::time::sleep(interval) => {}
                _ = self.trigger_rx.recv() => {
                    eprintln!("[sync] manual trigger for {}", self.account_id);
                }
                _ = self.cancel_rx.changed() => {
                    eprintln!("[sync] engine cancelled for {}", self.account_id);
                    break;
                }
            }

            if *self.cancel_rx.borrow() {
                break;
            }

            self.run_sync_cycle(&settings).await;
        }

        eprintln!("[sync] engine stopped for {}", self.account_id);
    }

    async fn run_sync_cycle(&self, settings: &SyncSettings) {
        self.emit_status(SyncStatusKind::Syncing, None, None);
        match self.sync_all_folders(settings).await {
            Ok(_) => self.emit_status(SyncStatusKind::Idle, None, None),
            Err(e) => {
                eprintln!("[sync] error for {}: {}", self.account_id, e);
                self.emit_status(SyncStatusKind::Error, None, Some(e.to_string()));
            }
        }
    }

    async fn sync_all_folders(&self, settings: &SyncSettings) -> Result<()> {
        let access_token = oauth::refresh_if_needed(&self.account_id).await?;

        let mut session = tokio::time::timeout(
            Duration::from_secs(20),
            client::connect(&self.email, &access_token),
        )
        .await
        .map_err(|_| anyhow::anyhow!("IMAP connect timed out"))??;

        let folders = queries::get_cached_folders(&self.db, &self.account_id).await?;
        let priority = Self::priority_folders(&folders);

        for folder_name in &priority {
            if *self.cancel_rx.borrow() {
                break;
            }
            self.emit_status(SyncStatusKind::Syncing, Some(folder_name.as_str()), None);
            match self.sync_folder(&mut session, folder_name, settings).await {
                Ok(new_count) if new_count > 0 => {
                    self.app.emit("sync://new-messages", NewMessagesEvent {
                        account_id:  self.account_id.clone(),
                        folder_name: folder_name.clone(),
                        count:       new_count,
                    }).ok();
                }
                Ok(_) => {}
                Err(e) => {
                    eprintln!("[sync] folder '{}' error for {}: {}", folder_name, self.account_id, e);
                }
            }
        }

        let _ = session.logout().await;
        Ok(())
    }

    async fn sync_folder(
        &self,
        session: &mut crate::imap::client::ImapSession,
        folder_name: &str,
        settings: &SyncSettings,
    ) -> Result<usize> {
        let mailbox = session.select(folder_name).await?;
        let server_uid_validity = mailbox.uid_validity.unwrap_or(0);
        let server_uid_next     = mailbox.uid_next.unwrap_or(1);

        let sync_state = get_sync_state(&self.db, &self.account_id, folder_name).await?;

        // UIDVALIDITY mismatch → wipe local cache and treat as first sync
        let last_uid = if let Some(ref s) = sync_state {
            if s.uid_validity != 0 && s.uid_validity != server_uid_validity {
                eprintln!("[sync] UIDVALIDITY changed for {}/{}: {} → {}, resetting",
                    self.account_id, folder_name, s.uid_validity, server_uid_validity);
                reset_sync_state_for_folder(&self.db, &self.account_id, folder_name).await?;
                0
            } else {
                s.last_uid
            }
        } else {
            0
        };

        // Build the UID set to fetch
        let uid_set: Option<String> = if last_uid == 0 {
            match settings.sync_lookback.since_date_string() {
                Some(since) => {
                    // SINCE search to find only messages within the lookback window
                    let uids: std::collections::HashSet<u32> =
                        session.uid_search(format!("SINCE {}", since)).await?;
                    if uids.is_empty() {
                        // Nothing in range; record sync state and bail early
                        let new_state = SyncState {
                            account_id:    self.account_id.clone(),
                            folder_name:   folder_name.to_string(),
                            last_uid:      server_uid_next.saturating_sub(1),
                            uid_validity:  server_uid_validity,
                            last_synced_at: None,
                        };
                        upsert_sync_state(&self.db, &new_state).await?;
                        return Ok(0);
                    }
                    let mut uid_list: Vec<u32> = uids.into_iter().collect();
                    uid_list.sort_unstable();
                    Some(uid_list.iter().map(|u| u.to_string()).collect::<Vec<_>>().join(","))
                }
                None => Some("1:*".to_string()),
            }
        } else {
            let next = last_uid + 1;
            if next >= server_uid_next {
                // Nothing new since last sync
                let new_state = SyncState {
                    account_id:    self.account_id.clone(),
                    folder_name:   folder_name.to_string(),
                    last_uid,
                    uid_validity:  server_uid_validity,
                    last_synced_at: None,
                };
                upsert_sync_state(&self.db, &new_state).await?;
                return Ok(0);
            }
            Some(format!("{}:*", next))
        };

        let uid_set = match uid_set {
            Some(s) => s,
            None    => return Ok(0),
        };

        let stream = session
            .uid_fetch(&uid_set, "(UID FLAGS ENVELOPE BODY.PEEK[TEXT]<0.200>)")
            .await?;
        let fetches: Vec<_> = stream.collect::<Vec<_>>().await;

        let messages: Vec<_> = fetches
            .into_iter()
            .filter_map(|r| r.ok())
            .filter_map(|f| imap_sync::parse_message_meta(&f))
            .collect();

        if messages.is_empty() {
            let new_state = SyncState {
                account_id:    self.account_id.clone(),
                folder_name:   folder_name.to_string(),
                last_uid:      server_uid_next.saturating_sub(1).max(last_uid),
                uid_validity:  server_uid_validity,
                last_synced_at: None,
            };
            upsert_sync_state(&self.db, &new_state).await?;
            return Ok(0);
        }

        let new_max_uid = messages.iter().map(|m| m.uid).max().unwrap_or(last_uid);

        // Count existing rows before upsert to detect actual new insertions
        let before: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM messages WHERE account_id = ? AND folder_name = ?",
        )
        .bind(&self.account_id)
        .bind(folder_name)
        .fetch_one(&self.db)
        .await?;

        queries::cache_messages(&self.db, &self.account_id, folder_name, &messages).await?;

        let after: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM messages WHERE account_id = ? AND folder_name = ?",
        )
        .bind(&self.account_id)
        .bind(folder_name)
        .fetch_one(&self.db)
        .await?;

        let new_count = (after.0 - before.0).max(0) as usize;

        let new_state = SyncState {
            account_id:    self.account_id.clone(),
            folder_name:   folder_name.to_string(),
            last_uid:      new_max_uid,
            uid_validity:  server_uid_validity,
            last_synced_at: None,
        };
        upsert_sync_state(&self.db, &new_state).await?;

        Ok(new_count)
    }

    fn priority_folders(folders: &[Folder]) -> Vec<String> {
        let mut out = Vec::new();
        // Inbox first
        if let Some(f) = folders.iter().find(|f| {
            f.special_use.as_deref() == Some("Inbox") || f.name.to_lowercase() == "inbox"
        }) {
            out.push(f.name.clone());
        }
        // Then Sent
        if let Some(f) = folders.iter().find(|f| f.special_use.as_deref() == Some("Sent")) {
            if !out.contains(&f.name) { out.push(f.name.clone()); }
        }
        // Then Drafts
        if let Some(f) = folders.iter().find(|f| f.special_use.as_deref() == Some("Drafts")) {
            if !out.contains(&f.name) { out.push(f.name.clone()); }
        }
        out
    }

    fn emit_status(&self, kind: SyncStatusKind, folder: Option<&str>, error: Option<String>) {
        let status = match kind {
            SyncStatusKind::Idle    => "idle",
            SyncStatusKind::Syncing => "syncing",
            SyncStatusKind::Error   => "error",
        };

        // Update in-memory status map
        let status_entry = super::status::SyncStatus {
            account_id:     self.account_id.clone(),
            status:         kind,
            folder:         folder.map(|s| s.to_string()),
            last_synced_at: None,
            error:          error.clone(),
        };

        let status_map = self.status_map.clone();
        let account_id = self.account_id.clone();
        tokio::spawn(async move {
            let mut map = status_map.write().await;
            map.insert(account_id, status_entry);
        });

        self.app.emit("sync://status", SyncStatusEvent {
            account_id: self.account_id.clone(),
            status:     status.to_string(),
            folder:     folder.map(|s| s.to_string()),
            error,
        }).ok();
    }
}
