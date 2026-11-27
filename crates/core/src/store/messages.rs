use std::collections::HashMap;

use anyhow::Result;
use chrono::NaiveDate;

use super::{now_rfc3339, Store};
use crate::provider::{FlagChange, RemoteMessage};
use crate::types::{Flags, MessageBody, MessageQuery, MessageSort, MessageSummary, MessageTags};

const SUMMARY_COLUMNS: &str = "id, account_id, folder_id, subject, from_name, from_address, date_received,
     is_read, is_flagged, is_pinned, is_completed, has_attachments, preview, internet_message_id";

type SummaryRow = (
    i64, String, String, Option<String>, Option<String>, Option<String>, Option<String>,
    bool, bool, bool, bool, bool, Option<String>, Option<String>,
);

fn summary_from_row(r: SummaryRow) -> MessageSummary {
    MessageSummary {
        id:                  r.0,
        account_id:          r.1,
        folder_id:           r.2,
        subject:             r.3.unwrap_or_default(),
        from_name:           r.4.unwrap_or_default(),
        from_address:        r.5.unwrap_or_default(),
        date:                r.6.unwrap_or_default(),
        is_read:             r.7,
        is_flagged:          r.8,
        is_pinned:           r.9,
        is_completed:        r.10,
        has_attachments:     r.11,
        preview:             r.12.unwrap_or_default(),
        internet_message_id: r.13,
        tags:                Vec::new(),
    }
}

/// FTS5 query for free text: each word as a quoted prefix term (so
/// punctuation can't be read as FTS syntax), all required.
fn fts_query(text: &str) -> Option<String> {
    let terms: Vec<String> = text
        .split_whitespace()
        .map(|w| format!("\"{}\"*", w.replace('"', "\"\"")))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

/// Same tags, ignoring order (server order needn't match the local one).
fn same_tag_set(a: &[String], b: &[String]) -> bool {
    let mut a: Vec<&str> = a.iter().map(String::as_str).collect();
    let mut b: Vec<&str> = b.iter().map(String::as_str).collect();
    a.sort_unstable();
    a.dedup();
    b.sort_unstable();
    b.dedup();
    a == b
}

async fn replace_tags(tx: &mut sqlx::SqliteConnection, message_id: i64, tags: &[String]) -> Result<()> {
    sqlx::query("DELETE FROM message_tags WHERE message_id = ?").bind(message_id).execute(&mut *tx).await?;
    for (position, tag) in tags.iter().enumerate() {
        sqlx::query("INSERT OR IGNORE INTO message_tags (message_id, tag, position) VALUES (?, ?, ?)")
            .bind(message_id)
            .bind(tag)
            .bind(position as i64)
            .execute(&mut *tx)
            .await?;
    }
    Ok(())
}

/// A cached message plus its provider identity.
#[derive(Debug, Clone)]
pub struct CachedMessage {
    pub summary:   MessageSummary,
    pub remote_id: String,
}

/// Messages removed from one folder by [`Store::prune_before`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrunedFolder {
    pub folder_id: String,
    pub removed:   u64,
}

impl Store {
    // ── Reads ────────────────────────────────────────────────────────────────

    pub async fn list_messages(
        &self,
        account_id: &str,
        folder_id: &str,
        query: MessageQuery,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<MessageSummary>> {
        self.query_messages(account_id, Some(folder_id), None, query, offset, limit).await
    }

    /// Messages in any of the account's folders matching `text` (words are
    /// prefix-matched, all must appear), sorted and filtered by `query`.
    pub async fn search_messages(
        &self,
        account_id: &str,
        text: &str,
        query: MessageQuery,
        limit: u32,
    ) -> Result<Vec<MessageSummary>> {
        let Some(fts) = fts_query(text) else { return Ok(Vec::new()) };
        self.query_messages(account_id, None, Some(&fts), query, 0, limit).await
    }

    async fn query_messages(
        &self,
        account_id: &str,
        folder_id: Option<&str>,
        fts: Option<&str>,
        query: MessageQuery,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<MessageSummary>> {
        let mut filter = String::new();
        if folder_id.is_some() {
            filter.push_str(" AND folder_id = ?");
        }
        if fts.is_some() {
            filter.push_str(" AND id IN (SELECT rowid FROM messages_fts WHERE messages_fts MATCH ?)");
        }
        if query.unread_only {
            filter.push_str(" AND is_read = 0");
        }
        if query.flagged_only {
            filter.push_str(" AND is_flagged = 1");
        }
        let order = match query.sort {
            MessageSort::Newest => "date_received DESC, id DESC",
            MessageSort::Oldest => "date_received ASC, id ASC",
            MessageSort::Sender => {
                "lower(COALESCE(NULLIF(trim(from_name), ''), from_address, '')) ASC, date_received DESC, id DESC"
            }
            MessageSort::Subject => "lower(COALESCE(subject, '')) ASC, date_received DESC, id DESC",
        };
        // Pinned first (as in Outlook), so they're in the first page however
        // old they are.
        let sql = format!(
            "SELECT {SUMMARY_COLUMNS} FROM messages
             WHERE account_id = ?{filter}
             ORDER BY is_pinned DESC, {order}
             LIMIT ? OFFSET ?"
        );
        let mut q = sqlx::query_as::<_, SummaryRow>(&sql).bind(account_id);
        if let Some(folder_id) = folder_id {
            q = q.bind(folder_id);
        }
        if let Some(fts) = fts {
            q = q.bind(fts);
        }
        let rows = q.bind(limit as i64).bind(offset as i64).fetch_all(&self.pool).await?;
        let mut list: Vec<MessageSummary> = rows.into_iter().map(summary_from_row).collect();
        self.attach_tags(&mut list).await?;
        Ok(list)
    }

    /// Fill in `tags` for summaries read from `messages`.
    async fn attach_tags(&self, list: &mut [MessageSummary]) -> Result<()> {
        if list.is_empty() {
            return Ok(());
        }
        let placeholders = vec!["?"; list.len()].join(",");
        let sql = format!(
            "SELECT message_id, tag FROM message_tags WHERE message_id IN ({placeholders}) ORDER BY message_id, position"
        );
        let mut query = sqlx::query_as::<_, (i64, String)>(&sql);
        for m in list.iter() {
            query = query.bind(m.id);
        }
        let mut tags: HashMap<i64, Vec<String>> = HashMap::new();
        for (id, tag) in query.fetch_all(&self.pool).await? {
            tags.entry(id).or_default().push(tag);
        }
        for m in list.iter_mut() {
            m.tags = tags.remove(&m.id).unwrap_or_default();
        }
        Ok(())
    }

    pub async fn has_remote(&self, account_id: &str, folder_id: &str, remote_id: &str) -> Result<bool> {
        let row: Option<(i64,)> =
            sqlx::query_as("SELECT id FROM messages WHERE account_id = ? AND folder_id = ? AND remote_id = ?")
                .bind(account_id)
                .bind(folder_id)
                .bind(remote_id)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.is_some())
    }

    pub async fn message(&self, id: i64) -> Result<Option<CachedMessage>> {
        let sql = format!("SELECT {SUMMARY_COLUMNS}, remote_id FROM messages WHERE id = ?");
        let row: Option<(i64, String, String, Option<String>, Option<String>, Option<String>, Option<String>,
                         bool, bool, bool, bool, bool, Option<String>, Option<String>, String)> =
            sqlx::query_as(&sql).bind(id).fetch_optional(&self.pool).await?;
        let Some(r) = row else { return Ok(None) };
        let mut summary = [summary_from_row((r.0, r.1, r.2, r.3, r.4, r.5, r.6, r.7, r.8, r.9, r.10, r.11, r.12, r.13))];
        self.attach_tags(&mut summary).await?;
        let [summary] = summary;
        Ok(Some(CachedMessage { remote_id: r.14, summary }))
    }

    pub async fn count_messages(&self, account_id: &str, folder_id: &str) -> Result<i64> {
        let (n,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM messages WHERE account_id = ? AND folder_id = ?")
                .bind(account_id)
                .bind(folder_id)
                .fetch_one(&self.pool)
                .await?;
        Ok(n)
    }

    pub async fn cached_flags(&self, account_id: &str, folder_id: &str) -> Result<Vec<(String, Flags)>> {
        let rows: Vec<(String, bool, bool, bool, bool)> = sqlx::query_as(
            "SELECT remote_id, is_read, is_flagged, is_pinned, is_completed
             FROM messages WHERE account_id = ? AND folder_id = ?",
        )
        .bind(account_id)
        .bind(folder_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(id, read, flagged, pinned, completed)| (id, Flags { read, flagged, pinned, completed }))
            .collect())
    }

    // ── Sync writes ──────────────────────────────────────────────────────────

    /// Insert or update messages from the server.  Returns how many were new.
    pub async fn upsert_remote(&self, account_id: &str, folder_id: &str, msgs: &[RemoteMessage]) -> Result<u32> {
        let mut tx = self.pool.begin().await?;
        let (before,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM messages WHERE account_id = ? AND folder_id = ?")
                .bind(account_id)
                .bind(folder_id)
                .fetch_one(&mut *tx)
                .await?;
        for m in msgs {
            sqlx::query(
                "INSERT INTO messages
                    (account_id, folder_id, remote_id, subject, from_name, from_address, date_received,
                     is_read, is_flagged, is_pinned, is_completed, has_attachments, preview, internet_message_id)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT(account_id, folder_id, remote_id) DO UPDATE SET
                    subject = excluded.subject,
                    from_name = excluded.from_name,
                    from_address = excluded.from_address,
                    date_received = excluded.date_received,
                    is_read = excluded.is_read,
                    is_flagged = excluded.is_flagged,
                    is_pinned = excluded.is_pinned,
                    is_completed = excluded.is_completed,
                    has_attachments = excluded.has_attachments,
                    preview = excluded.preview,
                    internet_message_id = COALESCE(excluded.internet_message_id, internet_message_id)",
            )
            .bind(account_id)
            .bind(folder_id)
            .bind(&m.remote_id)
            .bind(&m.subject)
            .bind(&m.from_name)
            .bind(&m.from_address)
            .bind(&m.date)
            .bind(m.flags.read)
            .bind(m.flags.flagged)
            .bind(m.flags.pinned)
            .bind(m.flags.completed)
            .bind(m.has_attachments)
            .bind(&m.preview)
            .bind(&m.internet_message_id)
            .execute(&mut *tx)
            .await?;

            // Server tags (Graph categories) win; keep the local order when
            // only the order differs.
            if let Some(categories) = &m.categories {
                let (id,): (i64,) =
                    sqlx::query_as("SELECT id FROM messages WHERE account_id = ? AND folder_id = ? AND remote_id = ?")
                        .bind(account_id)
                        .bind(folder_id)
                        .bind(&m.remote_id)
                        .fetch_one(&mut *tx)
                        .await?;
                let current: Vec<(String,)> =
                    sqlx::query_as("SELECT tag FROM message_tags WHERE message_id = ? ORDER BY position")
                        .bind(id)
                        .fetch_all(&mut *tx)
                        .await?;
                let have: Vec<String> = current.into_iter().map(|t| t.0).collect();
                if !same_tag_set(&have, categories) {
                    replace_tags(&mut tx, id, categories).await?;
                }
            }
        }
        let (after,): (i64,) =
            sqlx::query_as("SELECT COUNT(*) FROM messages WHERE account_id = ? AND folder_id = ?")
                .bind(account_id)
                .bind(folder_id)
                .fetch_one(&mut *tx)
                .await?;
        tx.commit().await?;
        Ok((after - before).max(0) as u32)
    }

    /// Move a cached message to another folder (after a server move whose
    /// destination id is known), keeping its local id, tags and body.  Drops
    /// any copy sync may already have added there.
    pub async fn move_local(&self, id: i64, to_folder_id: &str, remote_id: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "DELETE FROM messages WHERE id != ?1 AND folder_id = ?2 AND remote_id = ?3
               AND account_id = (SELECT account_id FROM messages WHERE id = ?1)",
        )
        .bind(id)
        .bind(to_folder_id)
        .bind(remote_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE messages SET folder_id = ?, remote_id = ? WHERE id = ?")
            .bind(to_folder_id)
            .bind(remote_id)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Apply server tags to cached messages (by `remote_id`) where they
    /// differ.  Returns whether anything changed.
    pub async fn update_remote_tags(&self, account_id: &str, folder_id: &str, tags: &[(String, Vec<String>)]) -> Result<bool> {
        if tags.is_empty() {
            return Ok(false);
        }
        let rows: Vec<(String, i64, Option<String>)> = sqlx::query_as(
            "SELECT m.remote_id, m.id, t.tag FROM messages m
             LEFT JOIN message_tags t ON t.message_id = m.id
             WHERE m.account_id = ? AND m.folder_id = ? ORDER BY m.id, t.position",
        )
        .bind(account_id)
        .bind(folder_id)
        .fetch_all(&self.pool)
        .await?;
        let mut current: HashMap<String, (i64, Vec<String>)> = HashMap::new();
        for (remote_id, id, tag) in rows {
            let entry = current.entry(remote_id).or_insert((id, Vec::new()));
            entry.1.extend(tag);
        }
        let mut tx = self.pool.begin().await?;
        let mut changed = false;
        for (remote_id, want) in tags {
            if let Some((id, have)) = current.get(remote_id) {
                if !same_tag_set(have, want) {
                    replace_tags(&mut tx, *id, want).await?;
                    changed = true;
                }
            }
        }
        tx.commit().await?;
        Ok(changed)
    }

    pub async fn update_remote_flags(&self, account_id: &str, folder_id: &str, changes: &[(String, Flags)]) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        for (remote_id, f) in changes {
            sqlx::query(
                "UPDATE messages SET is_read = ?, is_flagged = ?, is_pinned = ?, is_completed = ?
                 WHERE account_id = ? AND folder_id = ? AND remote_id = ?",
            )
            .bind(f.read)
            .bind(f.flagged)
            .bind(f.pinned)
            .bind(f.completed)
            .bind(account_id)
            .bind(folder_id)
            .bind(remote_id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Remove messages (images and tags cascade).
    pub async fn remove_remote(&self, account_id: &str, folder_id: &str, remote_ids: &[String]) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        for remote_id in remote_ids {
            sqlx::query("DELETE FROM messages WHERE account_id = ? AND folder_id = ? AND remote_id = ?")
                .bind(account_id)
                .bind(folder_id)
                .bind(remote_id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Forget everything cached for a folder, including its sync cursor.
    pub async fn reset_folder(&self, account_id: &str, folder_id: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        for sql in [
            "DELETE FROM messages    WHERE account_id = ? AND folder_id = ?",
            "DELETE FROM folder_sync WHERE account_id = ? AND folder_id = ?",
        ] {
            sqlx::query(sql).bind(account_id).bind(folder_id).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Drop cached mail older than the sync window.  Returns per-folder counts.
    pub async fn prune_before(&self, account_id: &str, since: NaiveDate) -> Result<Vec<PrunedFolder>> {
        // Dates are stored as RFC 3339 UTC, so a string comparison is a time comparison.
        let cutoff = format!("{}T00:00:00+00:00", since.format("%Y-%m-%d"));
        let mut tx = self.pool.begin().await?;
        let folders: Vec<(String, i64)> = sqlx::query_as(
            "SELECT folder_id, COUNT(*) FROM messages
             WHERE account_id = ? AND date_received < ? AND date_received GLOB '[0-9]*'
             GROUP BY folder_id",
        )
        .bind(account_id)
        .bind(&cutoff)
        .fetch_all(&mut *tx)
        .await?;
        sqlx::query(
            "DELETE FROM messages WHERE account_id = ? AND date_received < ? AND date_received GLOB '[0-9]*'",
        )
        .bind(account_id)
        .bind(&cutoff)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(folders
            .into_iter()
            .map(|(folder_id, n)| PrunedFolder { folder_id, removed: n as u64 })
            .collect())
    }

    // ── Local edits (optimistic, before the server write) ────────────────────

    pub async fn apply_flag_change(&self, id: i64, change: FlagChange) -> Result<()> {
        let (sql, value) = match change {
            FlagChange::Read(v)       => ("UPDATE messages SET is_read = ? WHERE id = ?", v),
            FlagChange::Flagged(v)    => ("UPDATE messages SET is_flagged = ? WHERE id = ?", v),
            FlagChange::Pinned(v)     => ("UPDATE messages SET is_pinned = ? WHERE id = ?", v),
            FlagChange::Completed(true) => {
                ("UPDATE messages SET is_completed = ?, is_flagged = 0 WHERE id = ?", true)
            }
            FlagChange::Completed(false) => ("UPDATE messages SET is_completed = ? WHERE id = ?", false),
        };
        sqlx::query(sql).bind(value).bind(id).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn delete_message(&self, id: i64) -> Result<()> {
        sqlx::query("DELETE FROM messages WHERE id = ?").bind(id).execute(&self.pool).await?;
        Ok(())
    }

    // ── Bodies and inline images ─────────────────────────────────────────────

    pub async fn cached_body(&self, id: i64) -> Result<Option<MessageBody>> {
        let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT body_html, body_text FROM messages
             WHERE id = ? AND (COALESCE(body_html, '') != '' OR COALESCE(body_text, '') != '')",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|(html, text)| MessageBody { html, text }))
    }

    /// Cache a fetched body and its inline images.  Empty bodies are not cached.
    pub async fn cache_body(&self, id: i64, body: &MessageBody, images: &HashMap<String, String>) -> Result<()> {
        let has_content = body.html.as_deref().is_some_and(|s| !s.is_empty())
            || body.text.as_deref().is_some_and(|s| !s.is_empty());
        if !has_content {
            return Ok(());
        }
        let mut tx = self.pool.begin().await?;
        sqlx::query("UPDATE messages SET body_html = ?, body_text = ?, fetched_at = ? WHERE id = ?")
            .bind(&body.html)
            .bind(&body.text)
            .bind(now_rfc3339())
            .bind(id)
            .execute(&mut *tx)
            .await?;
        for (cid, uri) in images {
            sqlx::query(
                "INSERT INTO message_images (message_id, content_id, data_uri) VALUES (?, ?, ?)
                 ON CONFLICT(message_id, content_id) DO UPDATE SET data_uri = excluded.data_uri",
            )
            .bind(id)
            .bind(cid)
            .bind(uri)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn set_preview(&self, id: i64, preview: &str) -> Result<()> {
        sqlx::query("UPDATE messages SET preview = ? WHERE id = ?")
            .bind(preview)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn images(&self, id: i64) -> Result<HashMap<String, String>> {
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT content_id, data_uri FROM message_images WHERE message_id = ?")
                .bind(id)
                .fetch_all(&self.pool)
                .await?;
        Ok(rows.into_iter().collect())
    }

    /// Clear cached bodies, previews and inline images; metadata is kept.
    pub async fn clear_body_cache(&self, account_id: &str) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "DELETE FROM message_images WHERE message_id IN (SELECT id FROM messages WHERE account_id = ?)",
        )
        .bind(account_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE messages SET body_html = NULL, body_text = NULL, preview = NULL WHERE account_id = ?")
            .bind(account_id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    // ── Tags ─────────────────────────────────────────────────────────────────

    pub async fn all_tags(&self) -> Result<Vec<MessageTags>> {
        let rows: Vec<(i64, String)> =
            sqlx::query_as("SELECT message_id, tag FROM message_tags ORDER BY message_id, position")
                .fetch_all(&self.pool)
                .await?;
        let mut out: Vec<MessageTags> = Vec::new();
        for (message_id, tag) in rows {
            match out.last_mut() {
                Some(last) if last.message_id == message_id => last.tags.push(tag),
                _ => out.push(MessageTags { message_id, tags: vec![tag] }),
            }
        }
        Ok(out)
    }

    /// Replace a message's tags (empty removes them).
    pub async fn set_tags(&self, message_id: i64, tags: &[String]) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM message_tags WHERE message_id = ?")
            .bind(message_id)
            .execute(&mut *tx)
            .await?;
        for (position, tag) in tags.iter().enumerate() {
            sqlx::query("INSERT OR IGNORE INTO message_tags (message_id, tag, position) VALUES (?, ?, ?)")
                .bind(message_id)
                .bind(tag)
                .bind(position as i64)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}
