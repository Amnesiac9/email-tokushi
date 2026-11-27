use std::collections::HashSet;

use anyhow::Result;

use super::Store;
use crate::types::Folder;

impl Store {
    pub async fn folders(&self, account_id: &str) -> Result<Vec<Folder>> {
        let rows: Vec<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT id, name, delimiter, special_use FROM folders WHERE account_id = ? ORDER BY name",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(id, name, delimiter, special_use)| Folder { id, name, delimiter, special_use })
            .collect())
    }

    pub async fn folder_by_special_use(&self, account_id: &str, special_use: &str) -> Result<Option<Folder>> {
        Ok(self.folders(account_id).await?.into_iter().find(|f| f.special_use.as_deref() == Some(special_use)))
    }

    /// Make the cached folder list match the server's.  Folders that vanished
    /// are removed with their messages and sync state.  An empty list is
    /// ignored (almost certainly a server hiccup).  Returns whether anything changed.
    pub async fn replace_folders(&self, account_id: &str, folders: &[Folder]) -> Result<bool> {
        if folders.is_empty() {
            return Ok(false);
        }
        let existing = self.folders(account_id).await?;
        let mut changed = false;
        let mut tx = self.pool.begin().await?;

        for f in folders {
            if existing.iter().any(|e| e == f) {
                continue;
            }
            changed = true;
            sqlx::query(
                "INSERT INTO folders (account_id, id, name, delimiter, special_use) VALUES (?, ?, ?, ?, ?)
                 ON CONFLICT(account_id, id) DO UPDATE SET
                   name = excluded.name, delimiter = excluded.delimiter, special_use = excluded.special_use",
            )
            .bind(account_id)
            .bind(&f.id)
            .bind(&f.name)
            .bind(&f.delimiter)
            .bind(&f.special_use)
            .execute(&mut *tx)
            .await?;
        }

        let keep: HashSet<&str> = folders.iter().map(|f| f.id.as_str()).collect();
        for gone in existing.iter().filter(|f| !keep.contains(f.id.as_str())) {
            changed = true;
            for sql in [
                "DELETE FROM folders     WHERE account_id = ? AND id = ?",
                "DELETE FROM messages    WHERE account_id = ? AND folder_id = ?",
                "DELETE FROM folder_sync WHERE account_id = ? AND folder_id = ?",
            ] {
                sqlx::query(sql).bind(account_id).bind(&gone.id).execute(&mut *tx).await?;
            }
        }
        tx.commit().await?;
        Ok(changed)
    }

    // ── Sync cursor ──────────────────────────────────────────────────────────

    pub async fn folder_cursor(&self, account_id: &str, folder_id: &str) -> Result<Option<serde_json::Value>> {
        let row: Option<(Option<String>,)> = sqlx::query_as(
            "SELECT cursor FROM folder_sync WHERE account_id = ? AND folder_id = ?",
        )
        .bind(account_id)
        .bind(folder_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.and_then(|(c,)| c).and_then(|c| serde_json::from_str(&c).ok()))
    }

    pub async fn set_folder_cursor(
        &self,
        account_id: &str,
        folder_id: &str,
        cursor: Option<&serde_json::Value>,
        synced_at: &str,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO folder_sync (account_id, folder_id, cursor, last_synced_at) VALUES (?, ?, ?, ?)
             ON CONFLICT(account_id, folder_id) DO UPDATE SET
               cursor = excluded.cursor, last_synced_at = excluded.last_synced_at",
        )
        .bind(account_id)
        .bind(folder_id)
        .bind(cursor.map(|c| c.to_string()))
        .bind(synced_at)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Most recent successful folder sync for an account.
    pub async fn last_synced_at(&self, account_id: &str) -> Result<Option<String>> {
        let (v,): (Option<String>,) =
            sqlx::query_as("SELECT MAX(last_synced_at) FROM folder_sync WHERE account_id = ?")
                .bind(account_id)
                .fetch_one(&self.pool)
                .await?;
        Ok(v)
    }
}
