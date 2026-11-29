//! SQLite persistence.  All SQL lives in this module.

mod accounts;
mod calendars;
mod people;
mod drafts;
mod folders;
mod messages;
mod prefs;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::SqlitePool;

pub use calendars::utc_text;
pub use messages::{CachedMessage, PrunedFolder};

#[derive(Clone)]
pub struct Store {
    pool: SqlitePool,
    /// One per account: see [`Store::lock_folders`].
    folder_locks: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
    /// One per account: see [`Store::lock_calendars`].
    calendar_locks: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
}

impl Store {
    /// Open (creating if needed) `tokushi.db` in `dir` and run migrations.
    pub async fn open(dir: &Path) -> Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(dir.join("tokushi.db"))
            .create_if_missing(true)
            .foreign_keys(true)
            .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal)
            .busy_timeout(std::time::Duration::from_secs(5));
        let pool = SqlitePoolOptions::new().max_connections(8).connect_with(options).await?;
        Self::migrate(&pool).await?;
        Ok(Self { pool, folder_locks: Arc::default(), calendar_locks: Arc::default() })
    }

    async fn migrate(pool: &SqlitePool) -> Result<()> {
        sqlx::migrate!("./migrations").run(pool).await?;
        Ok(())
    }

    /// Fresh in-memory database with all migrations applied.
    pub async fn in_memory() -> Result<Self> {
        let options = SqliteConnectOptions::new().in_memory(true).foreign_keys(true);
        let pool = SqlitePoolOptions::new().max_connections(1).connect_with(options).await?;
        Self::migrate(&pool).await?;
        Ok(Self { pool, folder_locks: Arc::default(), calendar_locks: Arc::default() })
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// Held while an account's folder list is read from the server and
    /// cached, and while the user changes folders, so a sync can't cache a
    /// list fetched before a rename over the renamed folders.
    pub async fn lock_folders(&self, account_id: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let lock = self.folder_locks.lock().unwrap().entry(account_id.to_string()).or_default().clone();
        lock.lock_owned().await
    }

    /// Held while a calendar of the account is listed into the cache, and
    /// while the user changes an event or calendar, so a listing fetched
    /// before an edit can't overwrite it.
    pub async fn lock_calendars(&self, account_id: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let lock = self.calendar_locks.lock().unwrap().entry(account_id.to_string()).or_default().clone();
        lock.lock_owned().await
    }

    /// A write transaction.  `BEGIN IMMEDIATE` takes the write lock up
    /// front, so a transaction that reads before it writes waits for other
    /// writers (`busy_timeout`).  A plain `BEGIN` fails at once with
    /// "database is locked" when another connection wrote in between (seen
    /// when two accounts start syncing together).
    pub(crate) async fn write_tx(&self) -> Result<sqlx::Transaction<'static, sqlx::Sqlite>> {
        Ok(self.pool.begin_with("BEGIN IMMEDIATE").await?)
    }
}

/// Current time as RFC 3339 UTC (`2026-01-02T03:04:05Z`).
pub fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

#[cfg(test)]
mod tests;
