//! SQLite persistence.  All SQL lives in this module.

mod accounts;
mod calendars;
mod people;
mod drafts;
mod folders;
mod messages;
mod outbox;
mod prefs;
mod search;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::SqlitePool;

pub use calendars::utc_text;
pub use messages::{CachedMessage, PrunedFolder};
pub use outbox::OutboxEntry;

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
    /// The database is readable only by you.
    pub async fn open(dir: &Path) -> Result<Self> {
        let path = dir.join("tokushi.db");
        private_files(&path)?;
        let options = SqliteConnectOptions::new()
            .filename(&path)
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
        Self::unique_by_address_and_kind(pool).await?;
        Ok(())
    }

    /// Accounts were unique by address; an address may now be added once per
    /// kind of account (a Zoho mailbox and a Microsoft account sharing an
    /// address).  SQLite can't drop a UNIQUE constraint, so the table is
    /// rebuilt, with foreign keys off so the tables referencing it aren't
    /// emptied.  That can't happen inside a transaction, which is how
    /// migrations run, so it's done here, once.
    async fn unique_by_address_and_kind(pool: &SqlitePool) -> Result<()> {
        let (sql,): (String,) = sqlx::query_as("SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'accounts'")
            .fetch_one(pool)
            .await?;
        if sql.contains("UNIQUE (email, provider)") {
            return Ok(());
        }
        let mut conn = pool.acquire().await?;
        sqlx::query("PRAGMA foreign_keys = OFF").execute(&mut *conn).await?;
        let rebuilt = async {
            let mut tx = sqlx::Connection::begin(&mut *conn).await?;
            sqlx::query(
                "CREATE TABLE accounts_new (
                    id           TEXT PRIMARY KEY,
                    email        TEXT NOT NULL,
                    display_name TEXT NOT NULL,
                    created_at   TEXT NOT NULL DEFAULT (datetime('now')),
                    provider     TEXT NOT NULL DEFAULT 'outlook',
                    config       TEXT,
                    label        TEXT,
                    use_mail     INTEGER NOT NULL DEFAULT 1,
                    use_calendar INTEGER NOT NULL DEFAULT 1,
                    UNIQUE (email, provider)
                )",
            )
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO accounts_new (id, email, display_name, created_at, provider, config, label, use_mail, use_calendar)
                 SELECT id, email, display_name, created_at, provider, config, label, use_mail, use_calendar FROM accounts",
            )
            .execute(&mut *tx)
            .await?;
            sqlx::query("DROP TABLE accounts").execute(&mut *tx).await?;
            sqlx::query("ALTER TABLE accounts_new RENAME TO accounts").execute(&mut *tx).await?;
            let broken: Vec<(String,)> = sqlx::query_as("SELECT \"table\" FROM pragma_foreign_key_check").fetch_all(&mut *tx).await?;
            if !broken.is_empty() {
                anyhow::bail!("rebuilding accounts broke references from {broken:?}");
            }
            tx.commit().await?;
            anyhow::Ok(())
        }
        .await;
        sqlx::query("PRAGMA foreign_keys = ON").execute(&mut *conn).await?;
        rebuilt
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

/// Make the database readable only by you: created that way, and existing
/// ones (made by earlier versions with the default mode) tightened.  SQLite
/// creates the `-wal` and `-shm` files with the database's mode; the ones
/// already there are tightened too.  Windows' per-user AppData already is.
fn private_files(db: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        // An empty file is an empty database.
        match std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(db) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
        for suffix in ["", "-wal", "-shm"] {
            let mut name = db.as_os_str().to_owned();
            name.push(suffix);
            match std::fs::set_permissions(&name, std::fs::Permissions::from_mode(0o600)) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
    #[cfg(not(unix))]
    let _ = db;
    Ok(())
}

/// Current time as RFC 3339 UTC (`2026-01-02T03:04:05Z`).
pub fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

#[cfg(test)]
mod tests;
