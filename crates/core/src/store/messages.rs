use std::collections::HashMap;

use anyhow::Result;
use chrono::NaiveDate;
use sqlx::AssertSqlSafe;

use super::{now_rfc3339, Store};
use crate::events::NewMessage;
use crate::provider::{FlagChange, RemoteMessage};
use crate::types::{
    FolderRef, Flags, MessageAttachment, MessageBody, MessageQuery, MessageSort, MessageSummary, MessageTags, Response,
    ResponseKind,
};

const SUMMARY_COLUMNS: &str = "id, account_id, folder_id, subject, from_name, from_address, date_received,
     is_read, is_flagged, is_pinned, is_completed, has_attachments, preview, internet_message_id, conversation_id,
     to_addresses, cc_addresses";

#[derive(sqlx::FromRow)]
struct SummaryRow {
    id:                  i64,
    account_id:          String,
    folder_id:           String,
    subject:             Option<String>,
    from_name:           Option<String>,
    from_address:        Option<String>,
    date_received:       Option<String>,
    is_read:             bool,
    is_flagged:          bool,
    is_pinned:           bool,
    is_completed:        bool,
    has_attachments:     bool,
    preview:             Option<String>,
    internet_message_id: Option<String>,
    conversation_id:     Option<String>,
    to_addresses:        Option<String>,
    cc_addresses:        Option<String>,
}

#[derive(sqlx::FromRow)]
struct CachedRow {
    #[sqlx(flatten)]
    summary:   SummaryRow,
    remote_id: String,
}

/// A message of a conversation, for `thread_count` and `response`.
struct ThreadEntry {
    /// Message-ID (else the row id): copies in several folders share it.
    key:     String,
    date:    String,
    subject: String,
    /// In Sent, or from the account's address.
    mine:    bool,
}

/// Your reply or forward to `m`: the next message in its conversation, when
/// you sent it (the reading pane's "You replied on ..." reads it the same way).
fn response_to(m: &MessageSummary, thread: &[ThreadEntry]) -> Option<Response> {
    let key = m.internet_message_id.clone().unwrap_or_else(|| m.id.to_string());
    if thread.iter().any(|e| e.key == key && e.mine) {
        return None;
    }
    let next = thread
        .iter()
        .filter(|e| e.key != key && e.date.as_str() > m.date.as_str())
        .min_by(|a, b| a.date.cmp(&b.date))?;
    if !next.mine {
        return None;
    }
    let subject = next.subject.trim_start().to_ascii_lowercase();
    let kind = if subject.starts_with("fw:") || subject.starts_with("fwd:") {
        ResponseKind::Forwarded
    } else {
        ResponseKind::Replied
    };
    Some(Response { kind, date: next.date.clone() })
}

/// Folders whose messages aren't part of a conversation's history.
const NOT_IN_CONVERSATIONS: &str =
    "SELECT id FROM folders WHERE account_id = ? AND special_use IN ('Trash', 'Junk', 'Drafts')";

fn summary_from_row(r: SummaryRow) -> MessageSummary {
    MessageSummary {
        id:                  r.id,
        account_id:          r.account_id,
        folder_id:           r.folder_id,
        subject:             r.subject.unwrap_or_default(),
        from_name:           r.from_name.unwrap_or_default(),
        from_address:        r.from_address.unwrap_or_default(),
        date:                r.date_received.unwrap_or_default(),
        is_read:             r.is_read,
        is_flagged:          r.is_flagged,
        is_pinned:           r.is_pinned,
        is_completed:        r.is_completed,
        has_attachments:     r.has_attachments,
        preview:             r.preview.unwrap_or_default(),
        internet_message_id: r.internet_message_id,
        tags:                Vec::new(),
        conversation_id:     r.conversation_id,
        thread_count:        1,
        response:            None,
        to_addresses:        r.to_addresses.unwrap_or_default(),
        cc_addresses:        r.cc_addresses.unwrap_or_default(),
    }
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

/// Which messages a list reads.
#[derive(Clone, Copy)]
pub(super) enum Scope<'a> {
    /// Messages in these folders (one, or several for a unified inbox).
    Folders(&'a [FolderRef]),
    /// Messages in any folder of these accounts (search).
    Accounts(&'a [String]),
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
        let folder = [FolderRef { account_id: account_id.into(), folder_id: folder_id.into() }];
        self.query_messages(Scope::Folders(&folder), None, query, offset, limit).await
    }

    /// Several folders as one list (the unified inbox).
    pub async fn list_folders_messages(
        &self,
        folders: &[FolderRef],
        query: MessageQuery,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<MessageSummary>> {
        self.query_messages(Scope::Folders(folders), None, query, offset, limit).await
    }

    /// Messages in any of the account's folders matching `text` (as the
    /// search box reads it: `crate::search`), sorted and filtered by `query`.
    pub async fn search_messages(
        &self,
        account_id: &str,
        text: &str,
        query: MessageQuery,
        limit: u32,
    ) -> Result<Vec<MessageSummary>> {
        self.search_accounts(&[account_id.to_string()], text, query, limit).await
    }

    /// [`Self::search_messages`] across several accounts.
    pub async fn search_accounts(
        &self,
        account_ids: &[String],
        text: &str,
        query: MessageQuery,
        limit: u32,
    ) -> Result<Vec<MessageSummary>> {
        let parsed = crate::search::ParsedSearch::parse(text);
        if parsed.is_empty() {
            return Ok(Vec::new());
        }
        self.query_messages(Scope::Accounts(account_ids), Some(&parsed.sql(false)), query, 0, limit).await
    }

    pub(super) async fn query_messages(
        &self,
        scope: Scope<'_>,
        search: Option<&crate::search::SqlFilter>,
        query: MessageQuery,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<MessageSummary>> {
        let mut filter = match scope {
            Scope::Folders([]) | Scope::Accounts([]) => return Ok(Vec::new()),
            Scope::Folders(folders) => {
                format!("({})", vec!["(account_id = ? AND folder_id = ?)"; folders.len()].join(" OR "))
            }
            Scope::Accounts(accounts) => format!("account_id IN ({})", vec!["?"; accounts.len()].join(",")),
        };
        if let Some(search) = search {
            filter.push_str(&format!(" AND ({})", search.sql));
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
        // old they are; a pinned message's whole conversation (in its
        // folder) too, so the newest reply heads its row from the start.
        let sql = format!(
            "SELECT {SUMMARY_COLUMNS} FROM messages
             WHERE {filter}
             ORDER BY (is_pinned OR (conversation_id IS NOT NULL AND EXISTS (
                         SELECT 1 FROM messages p
                         WHERE p.account_id = messages.account_id AND p.conversation_id = messages.conversation_id
                           AND p.folder_id = messages.folder_id AND p.is_pinned = 1))) DESC,
                      {order}
             LIMIT ? OFFSET ?"
        );
        let mut q = sqlx::query_as::<_, SummaryRow>(AssertSqlSafe(sql));
        match scope {
            Scope::Folders(folders) => {
                for f in folders {
                    q = q.bind(&f.account_id).bind(&f.folder_id);
                }
            }
            Scope::Accounts(accounts) => {
                for a in accounts {
                    q = q.bind(a);
                }
            }
        }
        for value in search.map(|s| s.binds.as_slice()).unwrap_or_default() {
            q = match value {
                crate::search::SqlValue::Text(t) => q.bind(t.clone()),
                crate::search::SqlValue::Int(i) => q.bind(*i),
            };
        }
        let rows = q.bind(limit as i64).bind(offset as i64).fetch_all(&self.pool).await?;
        let mut list: Vec<MessageSummary> = rows.into_iter().map(summary_from_row).collect();
        self.attach_tags(&mut list).await?;
        self.attach_thread_counts(&mut list).await?;
        Ok(list)
    }

    /// Every message of a conversation in the account (Sent included;
    /// Trash, Junk and Drafts not), newest first.
    pub async fn conversation(&self, account_id: &str, conversation_id: &str) -> Result<Vec<MessageSummary>> {
        let sql = format!(
            "SELECT {SUMMARY_COLUMNS} FROM messages
             WHERE account_id = ? AND conversation_id = ? AND folder_id NOT IN ({NOT_IN_CONVERSATIONS})
             ORDER BY date_received DESC, id DESC"
        );
        let rows = sqlx::query_as::<_, SummaryRow>(AssertSqlSafe(sql))
            .bind(account_id)
            .bind(conversation_id)
            .bind(account_id)
            .fetch_all(&self.pool)
            .await?;
        let mut list: Vec<MessageSummary> = rows.into_iter().map(summary_from_row).collect();
        self.attach_tags(&mut list).await?;
        self.attach_thread_counts(&mut list).await?;
        Ok(list)
    }

    /// Drafts in a conversation that weren't written here (another device,
    /// another app), newest first: in the Drafts folder, and no local
    /// draft's server copy.
    pub async fn conversation_drafts(&self, account_id: &str, conversation_id: &str) -> Result<Vec<MessageSummary>> {
        let sql = format!(
            "SELECT {SUMMARY_COLUMNS} FROM messages
             WHERE account_id = ? AND conversation_id = ?
               AND folder_id IN (SELECT id FROM folders WHERE account_id = ? AND special_use = 'Drafts')
               AND remote_id NOT IN (SELECT remote_id FROM drafts WHERE account_id = ? AND remote_id IS NOT NULL)
             ORDER BY date_received DESC, id DESC"
        );
        let rows = sqlx::query_as::<_, SummaryRow>(AssertSqlSafe(sql))
            .bind(account_id)
            .bind(conversation_id)
            .bind(account_id)
            .bind(account_id)
            .fetch_all(&self.pool)
            .await?;
        let mut list: Vec<MessageSummary> = rows.into_iter().map(summary_from_row).collect();
        self.attach_tags(&mut list).await?;
        Ok(list)
    }

    /// Fill in `thread_count` (copies of one message in several folders,
    /// e.g. Gmail labels, count once) and `response`.
    async fn attach_thread_counts(&self, list: &mut [MessageSummary]) -> Result<()> {
        let mut accounts: Vec<String> = list.iter().map(|m| m.account_id.clone()).collect();
        accounts.sort_unstable();
        accounts.dedup();
        for account_id in accounts {
            self.attach_account_thread_counts(&account_id, list).await?;
        }
        Ok(())
    }

    async fn attach_account_thread_counts(&self, account_id: &str, list: &mut [MessageSummary]) -> Result<()> {
        let mut ids: Vec<&str> = list
            .iter()
            .filter(|m| m.account_id == account_id)
            .filter_map(|m| m.conversation_id.as_deref())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            return Ok(());
        }
        let placeholders = vec!["?"; ids.len()].join(",");
        // Each message of those conversations, and whether you sent it (in
        // Sent, or from the account's address).
        let sql = format!(
            "SELECT conversation_id, COALESCE(internet_message_id, CAST(id AS TEXT)), date_received, subject,
                    COALESCE(folder_id IN (SELECT id FROM folders WHERE account_id = ? AND special_use = 'Sent')
                             OR LOWER(from_address) = (SELECT LOWER(email) FROM accounts WHERE id = ?), 0)
             FROM messages
             WHERE account_id = ? AND conversation_id IN ({placeholders})
               AND folder_id NOT IN ({NOT_IN_CONVERSATIONS})"
        );
        let mut query = sqlx::query_as::<_, (String, String, Option<String>, Option<String>, bool)>(AssertSqlSafe(sql))
            .bind(account_id)
            .bind(account_id)
            .bind(account_id);
        for id in &ids {
            query = query.bind(*id);
        }
        let mut threads: HashMap<String, Vec<ThreadEntry>> = HashMap::new();
        for (conversation, key, date, subject, mine) in query.bind(account_id).fetch_all(&self.pool).await? {
            threads.entry(conversation).or_default().push(ThreadEntry {
                key,
                date: date.unwrap_or_default(),
                subject: subject.unwrap_or_default(),
                mine,
            });
        }
        for m in list.iter_mut().filter(|m| m.account_id == account_id) {
            let Some(thread) = m.conversation_id.as_ref().and_then(|c| threads.get(c)) else { continue };
            let mut keys: Vec<&str> = thread.iter().map(|e| e.key.as_str()).collect();
            keys.sort_unstable();
            keys.dedup();
            m.thread_count = keys.len().clamp(1, u32::MAX as usize) as u32;
            m.response = response_to(m, thread);
        }
        Ok(())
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
        let mut query = sqlx::query_as::<_, (i64, String)>(AssertSqlSafe(sql));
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
        let row: Option<CachedRow> = sqlx::query_as(AssertSqlSafe(sql)).bind(id).fetch_optional(&self.pool).await?;
        let Some(r) = row else { return Ok(None) };
        let mut summary = [summary_from_row(r.summary)];
        self.attach_tags(&mut summary).await?;
        self.attach_thread_counts(&mut summary).await?;
        let [summary] = summary;
        Ok(Some(CachedMessage { remote_id: r.remote_id, summary }))
    }

    /// Recheck deferred notifications. Mail may have been read, moved or
    /// deleted on another device while this one was locked.
    pub async fn unread_arrivals(&self, account_id: &str, folder_id: &str, ids: &[i64]) -> Result<Vec<NewMessage>> {
        Ok(sqlx::query_as(
            "SELECT id, coalesce(from_name, '') AS from_name, coalesce(from_address, '') AS from_address,
                    coalesce(subject, '') AS subject, coalesce(preview, '') AS preview, coalesce(date_received, '') AS date
             FROM messages WHERE account_id = ? AND folder_id = ? AND is_read = 0
               AND id IN (SELECT value FROM json_each(?))
             ORDER BY id DESC",
        )
        .bind(account_id)
        .bind(folder_id)
        .bind(serde_json::to_string(ids)?)
        .fetch_all(&self.pool)
        .await?)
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

    /// Insert or update messages from the server.  Returns the rows that
    /// were new: `(index in msgs, local id)`.
    pub async fn upsert_remote(&self, account_id: &str, folder_id: &str, msgs: &[RemoteMessage]) -> Result<Vec<(usize, i64)>> {
        let mut tx = self.write_tx().await?;
        let mut inserted = Vec::new();
        for (i, m) in msgs.iter().enumerate() {
            let known: Option<(i64,)> =
                sqlx::query_as("SELECT id FROM messages WHERE account_id = ? AND folder_id = ? AND remote_id = ?")
                    .bind(account_id)
                    .bind(folder_id)
                    .bind(&m.remote_id)
                    .fetch_optional(&mut *tx)
                    .await?;
            let (id,): (i64,) = sqlx::query_as(
                "INSERT INTO messages
                    (account_id, folder_id, remote_id, subject, from_name, from_address, date_received,
                     is_read, is_flagged, is_pinned, is_completed, has_attachments, preview, internet_message_id,
                     conversation_id, to_addresses, cc_addresses)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT(account_id, folder_id, remote_id) DO UPDATE SET
                    subject = excluded.subject,
                    from_name = excluded.from_name,
                    from_address = excluded.from_address,
                    date_received = excluded.date_received,
                    is_read = excluded.is_read,
                    is_flagged = excluded.is_flagged,
                    is_pinned = excluded.is_pinned,
                    is_completed = excluded.is_completed,
                    -- Once the files are listed (body fetched), the list is the truth.
                    has_attachments = CASE WHEN attachments IS NOT NULL THEN attachments != '[]'
                                           ELSE excluded.has_attachments END,
                    preview = excluded.preview,
                    internet_message_id = COALESCE(excluded.internet_message_id, internet_message_id),
                    conversation_id = COALESCE(excluded.conversation_id, conversation_id),
                    to_addresses = COALESCE(excluded.to_addresses, to_addresses),
                    cc_addresses = COALESCE(excluded.cc_addresses, cc_addresses)
                 RETURNING id",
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
            .bind(&m.conversation_id)
            .bind(&m.to)
            .bind(&m.cc)
            .fetch_one(&mut *tx)
            .await?;
            if known.is_none() {
                inserted.push((i, id));
            }

            // Server tags (Graph categories) win; keep the local order when
            // only the order differs.
            if let Some(categories) = &m.categories {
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
        tx.commit().await?;
        Ok(inserted)
    }

    /// The local id of a cached message, by its folder and server id.
    pub async fn message_in_folder(&self, account_id: &str, folder_id: &str, remote_id: &str) -> Result<Option<i64>> {
        let row: Option<(i64,)> =
            sqlx::query_as("SELECT id FROM messages WHERE account_id = ? AND folder_id = ? AND remote_id = ?")
                .bind(account_id)
                .bind(folder_id)
                .bind(remote_id)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(|r| r.0))
    }

    /// Move a cached message to another folder (after a server move whose
    /// destination id is known), keeping its local id, tags and body.  Drops
    /// any copy sync may already have added there.
    pub async fn move_local(&self, id: i64, to_folder_id: &str, remote_id: &str) -> Result<()> {
        let mut tx = self.write_tx().await?;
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
        let mut tx = self.write_tx().await?;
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
        let mut tx = self.write_tx().await?;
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
        let mut tx = self.write_tx().await?;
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
        let mut tx = self.write_tx().await?;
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
        let now = now_rfc3339();
        // Mail loaded from beyond the window on request stays until `keep_until`.
        const OUTSIDE: &str = "account_id = ? AND date_received < ? AND date_received GLOB '[0-9]*'
                               AND (keep_until IS NULL OR keep_until < ?)";
        let mut tx = self.write_tx().await?;
        let folders: Vec<(String, i64)> =
            sqlx::query_as(AssertSqlSafe(format!("SELECT folder_id, COUNT(*) FROM messages WHERE {OUTSIDE} GROUP BY folder_id")))
                .bind(account_id)
                .bind(&cutoff)
                .bind(&now)
                .fetch_all(&mut *tx)
                .await?;
        sqlx::query(AssertSqlSafe(format!("DELETE FROM messages WHERE {OUTSIDE}")))
            .bind(account_id)
            .bind(&cutoff)
            .bind(&now)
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

    /// Mark every cached message in a folder read.
    pub async fn mark_folder_read(&self, account_id: &str, folder_id: &str) -> Result<()> {
        sqlx::query("UPDATE messages SET is_read = 1 WHERE account_id = ? AND folder_id = ? AND is_read = 0")
            .bind(account_id)
            .bind(folder_id)
            .execute(&self.pool)
            .await?;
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

    /// The meeting message found in a message's body: `Some("")` when it
    /// has none, `None` when that isn't known (cached before it was recorded).
    pub async fn calendar_data(&self, id: i64) -> Result<Option<String>> {
        let row: Option<(Option<String>,)> = sqlx::query_as("SELECT calendar_data FROM messages WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.and_then(|(d,)| d))
    }

    pub async fn set_calendar_data(&self, id: i64, data: &str) -> Result<()> {
        sqlx::query("UPDATE messages SET calendar_data = ? WHERE id = ?").bind(data).bind(id).execute(&self.pool).await?;
        Ok(())
    }

    /// Cache a fetched body and its inline images.  Empty bodies are not cached.
    pub async fn cache_body(&self, id: i64, body: &MessageBody, images: &HashMap<String, String>) -> Result<()> {
        let has_content = body.html.as_deref().is_some_and(|s| !s.is_empty())
            || body.text.as_deref().is_some_and(|s| !s.is_empty());
        if !has_content {
            return Ok(());
        }
        let mut tx = self.write_tx().await?;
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

    /// The message's attached files, if they've been listed.
    pub async fn cached_attachments(&self, id: i64) -> Result<Option<Vec<MessageAttachment>>> {
        let row: Option<(Option<String>,)> = sqlx::query_as("SELECT attachments FROM messages WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.and_then(|(json,)| json).and_then(|json| serde_json::from_str(&json).ok()))
    }

    /// Record the message's attached files (and whether it has any).
    /// Returns whether `has_attachments` changed.
    pub async fn set_attachments(&self, id: i64, files: &[MessageAttachment]) -> Result<bool> {
        let has = !files.is_empty();
        let (before,): (bool,) = match sqlx::query_as("SELECT has_attachments FROM messages WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
        {
            Some(row) => row,
            None => return Ok(false),
        };
        sqlx::query("UPDATE messages SET attachments = ?, has_attachments = ? WHERE id = ?")
            .bind(serde_json::to_string(files)?)
            .bind(has)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(before != has)
    }

    /// Date of the oldest cached message in a folder (RFC 3339 UTC).
    pub async fn oldest_date(&self, account_id: &str, folder_id: &str) -> Result<Option<String>> {
        let (date,): (Option<String>,) = sqlx::query_as(
            "SELECT MIN(date_received) FROM messages
             WHERE account_id = ? AND folder_id = ? AND date_received GLOB '[0-9]*'",
        )
        .bind(account_id)
        .bind(folder_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(date)
    }

    /// Keep these messages through prunes until `until` (RFC 3339 UTC).
    pub async fn keep_until(&self, account_id: &str, folder_id: &str, remote_ids: &[String], until: &str) -> Result<()> {
        let mut tx = self.write_tx().await?;
        for remote_id in remote_ids {
            sqlx::query("UPDATE messages SET keep_until = ? WHERE account_id = ? AND folder_id = ? AND remote_id = ?")
                .bind(until)
                .bind(account_id)
                .bind(folder_id)
                .bind(remote_id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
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
        let mut tx = self.write_tx().await?;
        sqlx::query(
            "DELETE FROM message_images WHERE message_id IN (SELECT id FROM messages WHERE account_id = ?)",
        )
        .bind(account_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE messages SET body_html = NULL, body_text = NULL, preview = NULL, attachments = NULL,
               calendar_data = NULL
             WHERE account_id = ?",
        )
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
        let mut tx = self.write_tx().await?;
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
