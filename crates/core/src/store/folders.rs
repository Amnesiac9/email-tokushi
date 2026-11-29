use std::collections::{HashMap, HashSet};

use anyhow::Result;

use super::Store;
use crate::types::{Folder, FolderIdChange};

impl Store {
    pub async fn folders(&self, account_id: &str) -> Result<Vec<Folder>> {
        type Row = (String, String, Option<String>, Option<String>, i64, Option<i64>, Option<i64>, Option<i64>);
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT f.id, f.name, f.delimiter, f.special_use,
                    (SELECT COUNT(*) FROM messages m
                      WHERE m.account_id = f.account_id AND m.folder_id = f.id AND m.is_read = 0),
                    f.server_unread, f.unread_base, f.server_total
             FROM folders f WHERE f.account_id = ? ORDER BY f.name",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await?;
        let mut folders: Vec<Folder> = rows
            .into_iter()
            .map(|(id, name, delimiter, special_use, local, server, base, total)| {
                let unread = match (server, base) {
                    (Some(server), Some(base)) => (server + local - base).max(0),
                    _ => local,
                };
                Folder {
                    id,
                    name,
                    delimiter,
                    special_use,
                    unread_count: Some(unread as u32),
                    total_count: total.map(|t| t.clamp(0, u32::MAX as i64) as u32),
                    system: false,
                }
            })
            .collect();
        mark_system(&mut folders);
        Ok(folders)
    }

    /// Record the server's unread count for a folder just synced; returns
    /// whether the shown count changes.
    pub async fn set_folder_unread(&self, account_id: &str, folder_id: &str, server_unread: u32) -> Result<bool> {
        let done = sqlx::query(
            "UPDATE folders SET server_unread = ?1,
                    unread_base = (SELECT COUNT(*) FROM messages
                                    WHERE account_id = ?2 AND folder_id = ?3 AND is_read = 0)
             WHERE account_id = ?2 AND id = ?3
               AND (server_unread IS NOT ?1 OR unread_base IS NOT
                    (SELECT COUNT(*) FROM messages WHERE account_id = ?2 AND folder_id = ?3 AND is_read = 0))",
        )
        .bind(server_unread as i64)
        .bind(account_id)
        .bind(folder_id)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Record how many messages the server has in a folder; returns whether
    /// it changed.
    pub async fn set_folder_total(&self, account_id: &str, folder_id: &str, total: u32) -> Result<bool> {
        let done = sqlx::query(
            "UPDATE folders SET server_total = ?1 WHERE account_id = ?2 AND id = ?3 AND server_total IS NOT ?1",
        )
        .bind(total as i64)
        .bind(account_id)
        .bind(folder_id)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    /// The account's folder for a special use (one of several: see `mark_system`).
    pub async fn folder_by_special_use(&self, account_id: &str, special_use: &str) -> Result<Option<Folder>> {
        Ok(self
            .folders(account_id)
            .await?
            .into_iter()
            .find(|f| f.system && f.special_use.as_deref() == Some(special_use)))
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
        let mut tx = self.write_tx().await?;

        // Counts aren't part of the folder list's identity.
        let same = |a: &Folder, b: &Folder| {
            a.id == b.id && a.name == b.name && a.delimiter == b.delimiter && a.special_use == b.special_use
        };
        for f in folders {
            if existing.iter().any(|e| same(e, f)) {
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
        // Mail a sync wrote under a folder's old id while it was being
        // renamed has no folder left; drop it (it syncs under the new id).
        for sql in [
            "DELETE FROM messages    WHERE account_id = ?1 AND folder_id NOT IN (SELECT id FROM folders WHERE account_id = ?1)",
            "DELETE FROM folder_sync WHERE account_id = ?1 AND folder_id NOT IN (SELECT id FROM folders WHERE account_id = ?1)",
        ] {
            sqlx::query(sql).bind(account_id).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(changed)
    }

    /// Give cached folders new ids (an IMAP folder renamed or moved, with
    /// its subfolders), keeping their mail, sync cursors and drafts.
    /// Anything cached under a new id already (stale) is dropped first.
    pub async fn remap_folder_ids(&self, account_id: &str, changes: &[FolderIdChange]) -> Result<()> {
        let mut tx = self.write_tx().await?;
        for c in changes {
            for sql in [
                "DELETE FROM folders     WHERE account_id = ? AND id = ?",
                "DELETE FROM messages    WHERE account_id = ? AND folder_id = ?",
                "DELETE FROM folder_sync WHERE account_id = ? AND folder_id = ?",
            ] {
                sqlx::query(sql).bind(account_id).bind(&c.to).execute(&mut *tx).await?;
            }
        }
        for c in changes {
            for sql in [
                "UPDATE folders     SET id = ?3        WHERE account_id = ?1 AND id = ?2",
                "UPDATE messages    SET folder_id = ?3 WHERE account_id = ?1 AND folder_id = ?2",
                "UPDATE folder_sync SET folder_id = ?3 WHERE account_id = ?1 AND folder_id = ?2",
                "UPDATE drafts      SET folder_id = ?3 WHERE account_id = ?1 AND folder_id = ?2",
            ] {
                sqlx::query(sql).bind(account_id).bind(&c.from).bind(&c.to).execute(&mut *tx).await?;
            }
        }
        tx.commit().await?;
        Ok(())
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

/// Gmail's container for its system labels (`[Google Mail]` in some countries).
fn is_gmail_container(name: &str, delimiter: Option<&str>) -> bool {
    ["[Gmail]", "[Google Mail]"].iter().any(|c| {
        name == *c || delimiter.is_some_and(|d| name.strip_prefix(c).is_some_and(|rest| rest.starts_with(d)))
    })
}

/// Flag built-in folders: the Inbox, the folder the app uses for each
/// special use (the least nested, then the first by name; another folder
/// with that use, such as a user's `Projects/Archive`, stays editable),
/// and Gmail's `[Gmail]` with everything in it.  `folders` is sorted by name.
fn mark_system(folders: &mut [Folder]) {
    let depth = |f: &Folder| f.delimiter.as_deref().filter(|d| !d.is_empty()).map_or(0, |d| f.name.matches(d).count());
    let mut chosen: HashMap<&str, usize> = HashMap::new();
    for (i, f) in folders.iter().enumerate() {
        if let Some(special) = f.special_use.as_deref() {
            let best = chosen.entry(special).or_insert(i);
            if depth(f) < depth(&folders[*best]) {
                *best = i;
            }
        }
    }
    let chosen: HashSet<usize> = chosen.into_values().collect();
    for (i, f) in folders.iter_mut().enumerate() {
        f.system = chosen.contains(&i)
            || f.id.eq_ignore_ascii_case("inbox")
            || is_gmail_container(&f.name, f.delimiter.as_deref());
    }
}
