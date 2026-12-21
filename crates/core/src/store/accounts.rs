use anyhow::Result;
use sqlx::AssertSqlSafe;

use super::Store;
use crate::account::{preset_config, Account, ProviderKind, ServerConfig, SyncLookback, SyncMode, SyncSettings};

type AccountRow = (String, String, String, String, Option<String>, Option<String>, bool, bool);

const ACCOUNT_COLUMNS: &str = "id, email, display_name, provider, config, label, use_mail, use_calendar";

fn account_from_row((id, email, display_name, provider, config, label, use_mail, use_calendar): AccountRow) -> Account {
    let provider = ProviderKind::parse(&provider);
    let config = config
        .and_then(|c| serde_json::from_str::<ServerConfig>(&c).ok())
        .unwrap_or_else(|| ServerConfig { username: email.clone(), ..preset_config(provider) });
    Account { id, email, display_name, provider, config, label, use_mail, use_calendar }
}

impl Store {
    pub async fn insert_account(&self, account: &Account) -> Result<()> {
        sqlx::query(
            "INSERT INTO accounts (id, email, display_name, provider, config, label, use_mail, use_calendar)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&account.id)
        .bind(&account.email)
        .bind(&account.display_name)
        .bind(account.provider.as_str())
        .bind(serde_json::to_string(&account.config)?)
        .bind(&account.label)
        .bind(account.use_mail)
        .bind(account.use_calendar)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn accounts(&self) -> Result<Vec<Account>> {
        let rows: Vec<AccountRow> = sqlx::query_as(AssertSqlSafe(format!("SELECT {ACCOUNT_COLUMNS} FROM accounts ORDER BY created_at")))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(account_from_row).collect())
    }

    pub async fn account(&self, id: &str) -> Result<Option<Account>> {
        let row: Option<AccountRow> = sqlx::query_as(AssertSqlSafe(format!("SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE id = ?")))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(account_from_row))
    }

    /// The account of this kind with this address (an address can have one
    /// account of each kind).
    pub async fn account_by_email(&self, email: &str, provider: ProviderKind) -> Result<Option<Account>> {
        let row: Option<AccountRow> =
            sqlx::query_as(AssertSqlSafe(format!("SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE email = ? COLLATE NOCASE AND provider = ?")))
                .bind(email)
                .bind(provider.as_str())
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(account_from_row))
    }

    /// Every account with this address (of any kind).
    pub async fn accounts_with_email(&self, email: &str) -> Result<Vec<Account>> {
        let rows: Vec<AccountRow> =
            sqlx::query_as(AssertSqlSafe(format!("SELECT {ACCOUNT_COLUMNS} FROM accounts WHERE email = ? COLLATE NOCASE ORDER BY created_at")))
                .bind(email)
                .fetch_all(&self.pool)
                .await?;
        Ok(rows.into_iter().map(account_from_row).collect())
    }

    pub async fn set_account_options(&self, id: &str, options: &crate::account::AccountOptions) -> Result<()> {
        let label = options.label.as_deref().map(str::trim).filter(|l| !l.is_empty());
        sqlx::query("UPDATE accounts SET label = ?, use_mail = ?, use_calendar = ? WHERE id = ?")
            .bind(label)
            .bind(options.use_mail)
            .bind(options.use_calendar)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_account_config(&self, id: &str, config: &ServerConfig) -> Result<()> {
        sqlx::query("UPDATE accounts SET config = ? WHERE id = ?")
            .bind(serde_json::to_string(config)?)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Forget an account's downloaded mail (its mail was turned off).
    pub async fn clear_mail(&self, account_id: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        for table in ["messages", "folders", "folder_sync"] {
            sqlx::query(AssertSqlSafe(format!("DELETE FROM {table} WHERE account_id = ?"))).bind(account_id).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn delete_account(&self, id: &str) -> Result<()> {
        sqlx::query("DELETE FROM accounts WHERE id = ?").bind(id).execute(&self.pool).await?;
        Ok(())
    }

    // ── Sync settings ────────────────────────────────────────────────────────

    pub async fn sync_settings(&self, account_id: &str) -> Result<SyncSettings> {
        let row: Option<(String, String)> = sqlx::query_as(
            "SELECT sync_lookback, sync_mode FROM account_settings WHERE account_id = ?",
        )
        .bind(account_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(match row {
            Some((lookback, mode)) => SyncSettings {
                account_id:    account_id.to_string(),
                sync_lookback: SyncLookback::parse(&lookback),
                sync_mode:     SyncMode::parse(&mode),
            },
            None => SyncSettings::defaults(account_id),
        })
    }

    pub async fn set_sync_settings(&self, s: &SyncSettings) -> Result<()> {
        sqlx::query(
            "INSERT INTO account_settings (account_id, sync_lookback, sync_mode, updated_at)
             VALUES (?, ?, ?, datetime('now'))
             ON CONFLICT(account_id) DO UPDATE SET
               sync_lookback = excluded.sync_lookback,
               sync_mode     = excluded.sync_mode,
               updated_at    = excluded.updated_at",
        )
        .bind(&s.account_id)
        .bind(s.sync_lookback.as_str())
        .bind(s.sync_mode.as_str())
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
