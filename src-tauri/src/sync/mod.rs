pub mod engine;
pub mod settings;
pub mod status;

use anyhow::Result;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::Arc;
use tauri::AppHandle;
use tokio::sync::{mpsc, watch, Mutex};
use tokio::task::JoinHandle;

use crate::db::queries;
use settings::get_sync_settings;
use status::{SyncStatus, SyncStatusKind, SyncStatusMap};

struct SyncTaskHandle {
    cancel_tx:   watch::Sender<bool>,
    trigger_tx:  mpsc::Sender<()>,
    join_handle: JoinHandle<()>,
}

pub struct SyncManager {
    db:           SqlitePool,
    app:          AppHandle,
    status_map:   SyncStatusMap,
    task_handles: Mutex<HashMap<String, SyncTaskHandle>>,
}

impl SyncManager {
    pub fn new(db: SqlitePool, app: AppHandle) -> Self {
        Self {
            db,
            app,
            status_map: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
            task_handles: Mutex::new(HashMap::new()),
        }
    }

    /// Start sync tasks for all accounts currently in the database.
    pub async fn start_all(&self) -> Result<()> {
        let accounts = queries::get_accounts(&self.db).await?;
        for account in accounts {
            if let Err(e) = self.start_account(&account.id).await {
                eprintln!("[sync] failed to start account {}: {}", account.id, e);
            }
        }
        Ok(())
    }

    /// Start (or restart) the sync task for a single account.
    pub async fn start_account(&self, account_id: &str) -> Result<()> {
        // Look up email for IMAP auth
        let accounts = queries::get_accounts(&self.db).await?;
        let email = accounts
            .iter()
            .find(|a| a.id == account_id)
            .map(|a| a.email.clone())
            .ok_or_else(|| anyhow::anyhow!("account {} not found", account_id))?;

        let settings = get_sync_settings(&self.db, account_id).await?;

        // Cancel any existing task for this account
        {
            let mut handles = self.task_handles.lock().await;
            if let Some(old) = handles.remove(account_id) {
                let _ = old.cancel_tx.send(true);
                let _ = old.join_handle.await;
            }
        }

        let (cancel_tx, cancel_rx) = watch::channel(false);
        let (trigger_tx, trigger_rx) = mpsc::channel::<()>(4);

        let engine = engine::AccountSyncEngine::new(
            account_id.to_string(),
            email,
            self.db.clone(),
            self.app.clone(),
            self.status_map.clone(),
            cancel_rx,
            trigger_rx,
        );

        let join_handle = tokio::spawn(async move {
            engine.run(settings).await;
        });

        let mut handles = self.task_handles.lock().await;
        handles.insert(account_id.to_string(), SyncTaskHandle {
            cancel_tx,
            trigger_tx,
            join_handle,
        });

        Ok(())
    }

    /// Signal an immediate sync for an account (non-blocking).
    pub async fn trigger_sync(&self, account_id: &str) {
        let handles = self.task_handles.lock().await;
        if let Some(h) = handles.get(account_id) {
            let _ = h.trigger_tx.try_send(());
        }
    }

    /// Stop the sync task for an account (used before account removal).
    pub async fn stop_account(&self, account_id: &str) {
        let mut handles = self.task_handles.lock().await;
        if let Some(h) = handles.remove(account_id) {
            let _ = h.cancel_tx.send(true);
            let _ = h.join_handle.await;
        }
    }

    /// Return the current sync status for an account.
    pub async fn get_status(&self, account_id: &str) -> SyncStatus {
        let map = self.status_map.read().await;
        map.get(account_id).cloned().unwrap_or_else(|| SyncStatus {
            account_id:     account_id.to_string(),
            status:         SyncStatusKind::Idle,
            folder:         None,
            last_synced_at: None,
            error:          None,
        })
    }

    pub fn get_db(&self) -> &SqlitePool {
        &self.db
    }
}
