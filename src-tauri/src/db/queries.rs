use anyhow::Result;
use sqlx::SqlitePool;
use std::collections::HashMap;
use crate::sync::reconcile::{Flags, ReconcilePlan};
use crate::types::{Account, DraftRow, Folder, MessageBody, MessageMeta, MessageTags, OutboxRow};

// ── Accounts ──────────────────────────────────────────────────────────────────

pub async fn upsert_account(pool: &SqlitePool, account: &Account) -> Result<()> {
    sqlx::query(
        "INSERT INTO accounts (id, email, display_name) VALUES (?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET email=excluded.email, display_name=excluded.display_name",
    )
    .bind(&account.id)
    .bind(&account.email)
    .bind(&account.display_name)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn get_accounts(pool: &SqlitePool) -> Result<Vec<Account>> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT id, email, display_name FROM accounts ORDER BY created_at",
    )
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|(id, email, display_name)| Account { id, email, display_name })
        .collect())
}

pub async fn get_account_email(pool: &SqlitePool, account_id: &str) -> Result<Option<String>> {
    let row: Option<(String,)> = sqlx::query_as("SELECT email FROM accounts WHERE id = ?")
        .bind(account_id)
        .fetch_optional(pool)
        .await?;
    Ok(row.map(|(email,)| email))
}

pub async fn delete_account(pool: &SqlitePool, account_id: &str) -> Result<()> {
    sqlx::query("DELETE FROM accounts WHERE id = ?")
        .bind(account_id)
        .execute(pool)
        .await?;
    Ok(())
}

// ── Folders ───────────────────────────────────────────────────────────────────

/// Upsert the folder list for an account.
pub async fn cache_folders(pool: &SqlitePool, account_id: &str, folders: &[Folder]) -> Result<()> {
    for folder in folders {
        sqlx::query(
            "INSERT INTO folders (account_id, name, delimiter, special_use)
             VALUES (?, ?, ?, ?)
             ON CONFLICT(account_id, name) DO UPDATE SET
               delimiter   = excluded.delimiter,
               special_use = excluded.special_use",
        )
        .bind(account_id)
        .bind(&folder.name)
        .bind(folder.delimiter.as_deref())
        .bind(folder.special_use.as_deref())
        .execute(pool)
        .await?;
    }
    Ok(())
}

/// Make the cached folder list match the server's: upsert every folder and
/// drop folders (plus their cached messages and sync state) that no longer
/// exist on the server.
pub async fn replace_folders(pool: &SqlitePool, account_id: &str, folders: &[Folder]) -> Result<()> {
    if folders.is_empty() {
        // An empty LIST is almost certainly a server hiccup; never wipe the cache on it.
        return Ok(());
    }
    cache_folders(pool, account_id, folders).await?;

    let keep: std::collections::HashSet<&str> = folders.iter().map(|f| f.name.as_str()).collect();
    let cached: Vec<(String,)> = sqlx::query_as("SELECT name FROM folders WHERE account_id = ?")
        .bind(account_id)
        .fetch_all(pool)
        .await?;

    for (name,) in cached.into_iter().filter(|(n,)| !keep.contains(n.as_str())) {
        let mut tx = pool.begin().await?;
        for sql in [
            "DELETE FROM folders        WHERE account_id = ? AND name = ?",
            "DELETE FROM messages       WHERE account_id = ? AND folder_name = ?",
            "DELETE FROM message_images WHERE account_id = ? AND folder_name = ?",
            "DELETE FROM sync_state     WHERE account_id = ? AND folder_name = ?",
            "DELETE FROM message_tags   WHERE account_id = ? AND folder_name = ?",
        ] {
            sqlx::query(sql).bind(account_id).bind(&name).execute(&mut *tx).await?;
        }
        tx.commit().await?;
    }
    Ok(())
}

/// Return the cached folder list for an account (empty vec if none).
pub async fn get_cached_folders(pool: &SqlitePool, account_id: &str) -> Result<Vec<Folder>> {
    let rows: Vec<(String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT name, delimiter, special_use FROM folders WHERE account_id = ? ORDER BY name",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|(name, delimiter, special_use)| Folder { name, delimiter, special_use })
        .collect())
}

// ── Message metadata ──────────────────────────────────────────────────────────

pub async fn cache_messages(
    pool: &SqlitePool,
    account_id: &str,
    folder_name: &str,
    messages: &[MessageMeta],
) -> Result<()> {
    for msg in messages {
        sqlx::query(
            "INSERT INTO messages
                (account_id, folder_name, uid, subject, from_address, from_name,
                 date_received, is_read, has_attachments, preview,
                 is_flagged, is_pinned, is_completed, internet_message_id)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(account_id, folder_name, uid) DO UPDATE SET
                subject=excluded.subject,
                from_address=excluded.from_address,
                from_name=excluded.from_name,
                date_received=excluded.date_received,
                is_read=excluded.is_read,
                preview=excluded.preview,
                is_flagged=excluded.is_flagged,
                is_pinned=excluded.is_pinned,
                is_completed=excluded.is_completed,
                internet_message_id=COALESCE(excluded.internet_message_id, internet_message_id)",
        )
        .bind(account_id)
        .bind(folder_name)
        .bind(msg.uid as i64)
        .bind(&msg.subject)
        .bind(&msg.from_address)
        .bind(&msg.from_name)
        .bind(&msg.date)
        .bind(msg.is_read)
        .bind(msg.has_attachments)
        .bind(&msg.preview)
        .bind(msg.is_flagged)
        .bind(msg.is_pinned)
        .bind(msg.is_completed)
        .bind(&msg.internet_message_id)
        .execute(pool)
        .await?;
    }
    Ok(())
}

pub async fn get_cached_messages(
    pool: &SqlitePool,
    account_id: &str,
    folder_name: &str,
    offset: u32,
    limit: u32,
) -> Result<Vec<MessageMeta>> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(
        i64,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        bool,
        bool,
        Option<String>,
        bool,
        bool,
        bool,
        Option<String>,
    )> = sqlx::query_as(
        "SELECT uid, subject, from_address, from_name, date_received,
                is_read, has_attachments, preview, is_flagged, is_pinned, is_completed,
                internet_message_id
         FROM messages
         WHERE account_id = ? AND folder_name = ?
         ORDER BY date_received DESC, uid DESC
         LIMIT ? OFFSET ?",
    )
    .bind(account_id)
    .bind(folder_name)
    .bind(limit as i64)
    .bind(offset as i64)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|(uid, subject, from_address, from_name, date,
               is_read, has_attachments, preview, is_flagged, is_pinned,
               is_completed, internet_message_id)| {
            MessageMeta {
                uid: uid as u32,
                subject: subject.unwrap_or_default(),
                from_name: from_name.unwrap_or_default(),
                from_address: from_address.unwrap_or_default(),
                date: date.unwrap_or_default(),
                is_read,
                has_attachments,
                preview: preview.unwrap_or_default(),
                is_flagged,
                is_pinned,
                is_completed,
                internet_message_id,
            }
        })
        .collect())
}

pub async fn count_messages(pool: &SqlitePool, account_id: &str, folder_name: &str) -> Result<i64> {
    let (n,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM messages WHERE account_id = ? AND folder_name = ?",
    )
    .bind(account_id)
    .bind(folder_name)
    .fetch_one(pool)
    .await?;
    Ok(n)
}

/// UID + mirrored server flags for every cached message in a folder.
pub async fn get_cached_flags(
    pool: &SqlitePool,
    account_id: &str,
    folder_name: &str,
) -> Result<Vec<(u32, Flags)>> {
    let rows: Vec<(i64, bool, bool, bool, bool)> = sqlx::query_as(
        "SELECT uid, is_read, is_flagged, is_pinned, is_completed
         FROM messages WHERE account_id = ? AND folder_name = ?",
    )
    .bind(account_id)
    .bind(folder_name)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(uid, read, flagged, pinned, completed)| {
            (uid as u32, Flags { read, flagged, pinned, completed })
        })
        .collect())
}

/// Apply a reconcile plan atomically: drop deleted messages (and their
/// cached images) and update changed flags.
pub async fn apply_reconcile(
    pool: &SqlitePool,
    account_id: &str,
    folder_name: &str,
    plan: &ReconcilePlan,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    for &uid in &plan.deleted {
        for sql in [
            "DELETE FROM messages       WHERE account_id = ? AND folder_name = ? AND uid = ?",
            "DELETE FROM message_images WHERE account_id = ? AND folder_name = ? AND uid = ?",
            "DELETE FROM message_tags   WHERE account_id = ? AND folder_name = ? AND uid = ?",
        ] {
            sqlx::query(sql)
                .bind(account_id)
                .bind(folder_name)
                .bind(uid as i64)
                .execute(&mut *tx)
                .await?;
        }
    }
    for &(uid, f) in &plan.updated {
        sqlx::query(
            "UPDATE messages SET is_read = ?, is_flagged = ?, is_pinned = ?, is_completed = ?
             WHERE account_id = ? AND folder_name = ? AND uid = ?",
        )
        .bind(f.read)
        .bind(f.flagged)
        .bind(f.pinned)
        .bind(f.completed)
        .bind(account_id)
        .bind(folder_name)
        .bind(uid as i64)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Update the cached `is_flagged` for a single message (called after IMAP STORE).
pub async fn update_message_flagged(
    pool: &SqlitePool,
    account_id: &str,
    folder_name: &str,
    uid: u32,
    is_flagged: bool,
) -> Result<()> {
    sqlx::query(
        "UPDATE messages SET is_flagged = ?
         WHERE account_id = ? AND folder_name = ? AND uid = ?",
    )
    .bind(is_flagged)
    .bind(account_id)
    .bind(folder_name)
    .bind(uid as i64)
    .execute(pool)
    .await?;
    Ok(())
}

/// Update the cached `is_read` for a single message (called before IMAP STORE).
pub async fn update_message_read(
    pool: &SqlitePool,
    account_id: &str,
    folder_name: &str,
    uid: u32,
    is_read: bool,
) -> Result<()> {
    sqlx::query(
        "UPDATE messages SET is_read = ?
         WHERE account_id = ? AND folder_name = ? AND uid = ?",
    )
    .bind(is_read)
    .bind(account_id)
    .bind(folder_name)
    .bind(uid as i64)
    .execute(pool)
    .await?;
    Ok(())
}

/// Update the cached `is_pinned` for a single message (called after IMAP STORE).
pub async fn update_message_pinned(
    pool: &SqlitePool,
    account_id: &str,
    folder_name: &str,
    uid: u32,
    is_pinned: bool,
) -> Result<()> {
    sqlx::query(
        "UPDATE messages SET is_pinned = ?
         WHERE account_id = ? AND folder_name = ? AND uid = ?",
    )
    .bind(is_pinned)
    .bind(account_id)
    .bind(folder_name)
    .bind(uid as i64)
    .execute(pool)
    .await?;
    Ok(())
}

/// Retrieve the stored RFC 2822 Message-ID for a message so it can be looked
/// up via Microsoft Graph API without an extra IMAP round-trip.
pub async fn get_internet_message_id(
    pool: &SqlitePool,
    account_id: &str,
    folder_name: &str,
    uid: u32,
) -> Result<Option<String>> {
    let row: Option<(Option<String>,)> = sqlx::query_as(
        "SELECT internet_message_id FROM messages
         WHERE account_id = ? AND folder_name = ? AND uid = ?",
    )
    .bind(account_id)
    .bind(folder_name)
    .bind(uid as i64)
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(|(v,)| v))
}

/// Mark a message as completed (Exchange Online `$FollowUpComplete`).
///
/// When completing we also clear `is_flagged` in the cache because Exchange
/// removes `\Flagged` when "Mark as Complete" is applied — the two states are
/// mutually exclusive in Outlook's UI.
pub async fn update_message_completed(
    pool: &SqlitePool,
    account_id: &str,
    folder_name: &str,
    uid: u32,
    is_completed: bool,
) -> Result<()> {
    if is_completed {
        sqlx::query(
            "UPDATE messages SET is_completed = 1, is_flagged = 0
             WHERE account_id = ? AND folder_name = ? AND uid = ?",
        )
    } else {
        sqlx::query(
            "UPDATE messages SET is_completed = 0
             WHERE account_id = ? AND folder_name = ? AND uid = ?",
        )
    }
    .bind(account_id)
    .bind(folder_name)
    .bind(uid as i64)
    .execute(pool)
    .await?;
    Ok(())
}

// ── Message bodies ────────────────────────────────────────────────────────────

/// Persist the decoded HTML/text body for a message.
/// Uses INSERT-or-update so it works whether or not the metadata row exists.
/// Skips the write if both fields are empty/None — empty bodies from failed
/// fetches must not pollute the cache.
pub async fn cache_body(
    pool: &SqlitePool,
    account_id: &str,
    folder_name: &str,
    uid: u32,
    html: Option<&str>,
    text: Option<&str>,
) -> Result<()> {
    let has_content = html.map(|s| !s.is_empty()).unwrap_or(false)
        || text.map(|s| !s.is_empty()).unwrap_or(false);
    if !has_content {
        return Ok(()); // nothing worth caching
    }
    sqlx::query(
        "INSERT INTO messages (account_id, folder_name, uid, body_html, body_text, fetched_at)
         VALUES (?, ?, ?, ?, ?, datetime('now'))
         ON CONFLICT(account_id, folder_name, uid) DO UPDATE SET
           body_html  = excluded.body_html,
           body_text  = excluded.body_text,
           fetched_at = datetime('now')",
    )
    .bind(account_id)
    .bind(folder_name)
    .bind(uid as i64)
    .bind(html)
    .bind(text)
    .execute(pool)
    .await?;
    Ok(())
}

// ── Inline images (cid: map) ──────────────────────────────────────────────────

/// Persist the CID-to-data-URI map for a message's inline images.
pub async fn cache_images(
    pool: &SqlitePool,
    account_id: &str,
    folder_name: &str,
    uid: u32,
    images: &HashMap<String, String>,
) -> Result<()> {
    for (content_id, data_uri) in images {
        sqlx::query(
            "INSERT INTO message_images (account_id, folder_name, uid, content_id, data_uri)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT(account_id, folder_name, uid, content_id)
             DO UPDATE SET data_uri = excluded.data_uri",
        )
        .bind(account_id)
        .bind(folder_name)
        .bind(uid as i64)
        .bind(content_id)
        .bind(data_uri)
        .execute(pool)
        .await?;
    }
    Ok(())
}

/// Return the cached inline-image map for a message (empty map = no images or not yet fetched).
pub async fn get_cached_images(
    pool: &SqlitePool,
    account_id: &str,
    folder_name: &str,
    uid: u32,
) -> Result<HashMap<String, String>> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT content_id, data_uri FROM message_images
         WHERE account_id = ? AND folder_name = ? AND uid = ?",
    )
    .bind(account_id)
    .bind(folder_name)
    .bind(uid as i64)
    .fetch_all(pool)
    .await?;

    Ok(rows.into_iter().collect())
}

// ── Preferences ──────────────────────────────────────────────────────────────

pub async fn get_all_prefs(pool: &SqlitePool) -> Result<HashMap<String, serde_json::Value>> {
    let rows: Vec<(String, String)> = sqlx::query_as("SELECT key, value FROM app_prefs")
        .fetch_all(pool)
        .await?;
    let mut out = HashMap::with_capacity(rows.len());
    for (key, value) in rows {
        match serde_json::from_str(&value) {
            Ok(v) => { out.insert(key, v); }
            Err(e) => tracing::warn!(key, error = %e, "ignoring unparseable preference"),
        }
    }
    Ok(out)
}

pub async fn set_pref(pool: &SqlitePool, key: &str, value: &serde_json::Value) -> Result<()> {
    sqlx::query(
        "INSERT INTO app_prefs (key, value, updated_at)
         VALUES (?, ?, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'))
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
    )
    .bind(key)
    .bind(serde_json::to_string(value)?)
    .execute(pool)
    .await?;
    Ok(())
}

// ── Message tags ─────────────────────────────────────────────────────────────

pub async fn list_message_tags(pool: &SqlitePool) -> Result<Vec<MessageTags>> {
    let rows: Vec<(String, String, i64, String)> = sqlx::query_as(
        "SELECT account_id, folder_name, uid, tag FROM message_tags
         ORDER BY account_id, folder_name, uid, position",
    )
    .fetch_all(pool)
    .await?;

    let mut out: Vec<MessageTags> = Vec::new();
    for (account_id, folder_name, uid, tag) in rows {
        let uid = uid as u32;
        match out.last_mut() {
            Some(last) if last.account_id == account_id && last.folder_name == folder_name && last.uid == uid => {
                last.tags.push(tag);
            }
            _ => out.push(MessageTags { account_id, folder_name, uid, tags: vec![tag] }),
        }
    }
    Ok(out)
}

pub async fn set_message_tags(
    pool: &SqlitePool,
    account_id: &str,
    folder_name: &str,
    uid: u32,
    tags: &[String],
) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM message_tags WHERE account_id = ? AND folder_name = ? AND uid = ?")
        .bind(account_id)
        .bind(folder_name)
        .bind(uid as i64)
        .execute(&mut *tx)
        .await?;
    for (position, tag) in tags.iter().enumerate() {
        sqlx::query(
            "INSERT OR IGNORE INTO message_tags (account_id, folder_name, uid, tag, position)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(account_id)
        .bind(folder_name)
        .bind(uid as i64)
        .bind(tag)
        .bind(position as i64)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

// ── Drafts ───────────────────────────────────────────────────────────────────

/// Insert or update a draft (upsert on id).
#[allow(clippy::too_many_arguments)]
pub async fn draft_upsert(
    pool: &SqlitePool,
    id: &str,
    account_id: &str,
    reply_to_uid: Option<i64>,
    folder_name: Option<&str>,
    to_address: &str,
    subject: &str,
    body_html: Option<&str>,
    body_text: &str,
    in_reply_to: Option<&str>,
    is_html_capable: bool,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO drafts
            (id, account_id, reply_to_uid, folder_name, to_address, subject,
             body_html, body_text, in_reply_to, is_html_capable, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, datetime('now'))
         ON CONFLICT(id) DO UPDATE SET
            to_address      = excluded.to_address,
            subject         = excluded.subject,
            body_html       = excluded.body_html,
            body_text       = excluded.body_text,
            in_reply_to     = excluded.in_reply_to,
            is_html_capable = excluded.is_html_capable,
            updated_at      = datetime('now')",
    )
    .bind(id)
    .bind(account_id)
    .bind(reply_to_uid)
    .bind(folder_name)
    .bind(to_address)
    .bind(subject)
    .bind(body_html)
    .bind(body_text)
    .bind(in_reply_to)
    .bind(is_html_capable)
    .execute(pool)
    .await?;
    Ok(())
}

/// Delete a draft by id.
pub async fn draft_delete(pool: &SqlitePool, id: &str, account_id: &str) -> Result<()> {
    sqlx::query("DELETE FROM drafts WHERE id = ? AND account_id = ?")
        .bind(id)
        .bind(account_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Return all drafts for an account, newest first.
pub async fn drafts_for_account(pool: &SqlitePool, account_id: &str) -> Result<Vec<DraftRow>> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(
        String,
        String,
        Option<i64>,
        Option<String>,
        String,
        String,
        Option<String>,
        String,
        Option<String>,
        bool,
        String,
        String,
    )> = sqlx::query_as(
        "SELECT id, account_id, reply_to_uid, folder_name, to_address, subject,
                body_html, body_text, in_reply_to, is_html_capable, created_at, updated_at
         FROM drafts WHERE account_id = ?
         ORDER BY updated_at DESC",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(
            |(id, account_id, reply_to_uid, folder_name, to_address, subject,
              body_html, body_text, in_reply_to, is_html_capable, created_at, updated_at)| {
                DraftRow {
                    id,
                    account_id,
                    reply_to_uid,
                    folder_name,
                    to_address,
                    subject,
                    body_html,
                    body_text,
                    in_reply_to,
                    is_html_capable,
                    created_at,
                    updated_at,
                }
            },
        )
        .collect())
}

// ── Outbox ────────────────────────────────────────────────────────────────────

/// Insert a new outbox row with status `pending`.
#[allow(clippy::too_many_arguments)]
pub async fn outbox_insert(
    pool: &SqlitePool,
    id: &str,
    account_id: &str,
    to_address: &str,
    subject: &str,
    body_html: Option<&str>,
    body_text: &str,
    in_reply_to: Option<&str>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO outbox (id, account_id, to_address, subject, body_html, body_text, in_reply_to, status)
         VALUES (?, ?, ?, ?, ?, ?, ?, 'pending')",
    )
    .bind(id)
    .bind(account_id)
    .bind(to_address)
    .bind(subject)
    .bind(body_html)
    .bind(body_text)
    .bind(in_reply_to)
    .execute(pool)
    .await?;
    Ok(())
}

/// Update the status (and optional error message / sent_at) of an outbox row.
pub async fn outbox_set_status(
    pool: &SqlitePool,
    id: &str,
    status: &str,
    error_msg: Option<&str>,
) -> Result<()> {
    let sent_at = if status == "sent" { Some("datetime('now')") } else { None };
    if sent_at.is_some() {
        sqlx::query(
            "UPDATE outbox SET status = ?, error_msg = ?, sent_at = datetime('now') WHERE id = ?",
        )
        .bind(status)
        .bind(error_msg)
        .bind(id)
        .execute(pool)
        .await?;
    } else {
        sqlx::query("UPDATE outbox SET status = ?, error_msg = ? WHERE id = ?")
            .bind(status)
            .bind(error_msg)
            .bind(id)
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// Return all non-sent outbox rows for an account (pending/sending/failed).
pub async fn outbox_get_pending(pool: &SqlitePool, account_id: &str) -> Result<Vec<OutboxRow>> {
    let rows: Vec<(String, String, String, String, Option<String>, String)> = sqlx::query_as(
        "SELECT id, to_address, subject, status, error_msg, created_at
         FROM outbox
         WHERE account_id = ? AND status != 'sent'
         ORDER BY created_at DESC",
    )
    .bind(account_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|(id, to_address, subject, status, error_msg, created_at)| OutboxRow {
            id,
            to_address,
            subject,
            status,
            error_msg,
            created_at,
        })
        .collect())
}

/// Clear cached message bodies, previews, and inline images for an account.
///
/// Message *metadata* (UID, subject, sender, date, read/flagged state) is kept
/// so the folder list continues to show messages immediately.  Only the parsed
/// content is cleared so that the next `get_message_body` call re-parses from
/// IMAP and the next `get_messages` call re-builds previews.
pub async fn clear_message_cache(pool: &SqlitePool, account_id: &str) -> Result<()> {
    // Null out parsed content; keep metadata
    sqlx::query(
        "UPDATE messages
         SET body_html = NULL, body_text = NULL, preview = NULL
         WHERE account_id = ?",
    )
    .bind(account_id)
    .execute(pool)
    .await?;

    // Purge inline images (they are re-populated on next body fetch)
    sqlx::query("DELETE FROM message_images WHERE account_id = ?")
        .bind(account_id)
        .execute(pool)
        .await?;

    Ok(())
}

/// Return a cached body, or `None` if it has never been fetched.
pub async fn get_cached_body(
    pool: &SqlitePool,
    account_id: &str,
    folder_name: &str,
    uid: u32,
) -> Result<Option<MessageBody>> {
    let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT body_html, body_text
         FROM messages
         WHERE account_id = ? AND folder_name = ? AND uid = ?
           AND (
             (body_html IS NOT NULL AND body_html != '') OR
             (body_text IS NOT NULL AND body_text != '')
           )",
    )
    .bind(account_id)
    .bind(folder_name)
    .bind(uid as i64)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(|(html, text)| MessageBody { html, text }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::test_pool;

    fn meta(uid: u32, date: &str) -> MessageMeta {
        MessageMeta {
            uid,
            subject: format!("msg {uid}"),
            from_name: String::new(),
            from_address: String::new(),
            date: date.to_string(),
            is_read: false,
            has_attachments: false,
            preview: String::new(),
            is_flagged: false,
            is_pinned: false,
            is_completed: false,
            internet_message_id: None,
        }
    }

    async fn seed_account(pool: &SqlitePool) {
        upsert_account(pool, &Account {
            id: "a".into(),
            email: "a@example.com".into(),
            display_name: "A".into(),
        })
        .await
        .unwrap();
    }

    fn folder(name: &str) -> Folder {
        Folder { name: name.into(), delimiter: Some("/".into()), special_use: None }
    }

    #[tokio::test]
    async fn apply_reconcile_deletes_and_updates() {
        let pool = test_pool().await;
        seed_account(&pool).await;
        let msgs = [meta(1, "2026-01-01T00:00:00+00:00"), meta(2, "2026-01-02T00:00:00+00:00")];
        cache_messages(&pool, "a", "INBOX", &msgs).await.unwrap();
        cache_images(&pool, "a", "INBOX", 2, &HashMap::from([("cid".into(), "data:".into())]))
            .await
            .unwrap();

        let read = Flags { read: true, ..Default::default() };
        let plan = ReconcilePlan { deleted: vec![2], updated: vec![(1, read)] };
        apply_reconcile(&pool, "a", "INBOX", &plan).await.unwrap();

        assert_eq!(get_cached_flags(&pool, "a", "INBOX").await.unwrap(), vec![(1, read)]);
        assert!(get_cached_images(&pool, "a", "INBOX", 2).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn replace_folders_prunes_removed_folders_and_their_messages() {
        let pool = test_pool().await;
        seed_account(&pool).await;
        replace_folders(&pool, "a", &[folder("INBOX"), folder("Old")]).await.unwrap();
        cache_messages(&pool, "a", "Old", &[meta(1, "2026-01-01T00:00:00+00:00")]).await.unwrap();

        replace_folders(&pool, "a", &[folder("INBOX"), folder("New")]).await.unwrap();

        let names: Vec<_> = get_cached_folders(&pool, "a").await.unwrap().into_iter().map(|f| f.name).collect();
        assert_eq!(names, vec!["INBOX", "New"]);
        assert_eq!(count_messages(&pool, "a", "Old").await.unwrap(), 0);
    }

    #[tokio::test]
    async fn prefs_round_trip_and_overwrite() {
        let pool = test_pool().await;
        set_pref(&pool, "settings", &serde_json::json!({ "a": 1 })).await.unwrap();
        set_pref(&pool, "settings", &serde_json::json!({ "a": 2 })).await.unwrap();
        let prefs = get_all_prefs(&pool).await.unwrap();
        assert_eq!(prefs.len(), 1);
        assert_eq!(prefs["settings"], serde_json::json!({ "a": 2 }));
    }

    #[tokio::test]
    async fn message_tags_keep_order_and_follow_message_deletion() {
        let pool = test_pool().await;
        seed_account(&pool).await;
        let tags = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();

        set_message_tags(&pool, "a", "INBOX", 7, &tags(&["work", "urgent"])).await.unwrap();
        set_message_tags(&pool, "a", "INBOX", 8, &tags(&["home"])).await.unwrap();
        set_message_tags(&pool, "a", "INBOX", 8, &tags(&["home", "bills"])).await.unwrap();

        let rows = list_message_tags(&pool).await.unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].tags, tags(&["work", "urgent"]));
        assert_eq!(rows[1].tags, tags(&["home", "bills"]));

        let plan = ReconcilePlan { deleted: vec![7], updated: vec![] };
        apply_reconcile(&pool, "a", "INBOX", &plan).await.unwrap();
        let rows = list_message_tags(&pool).await.unwrap();
        assert_eq!(rows.iter().map(|r| r.uid).collect::<Vec<_>>(), vec![8]);

        set_message_tags(&pool, "a", "INBOX", 8, &[]).await.unwrap();
        assert!(list_message_tags(&pool).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn replace_folders_ignores_empty_list() {
        let pool = test_pool().await;
        seed_account(&pool).await;
        replace_folders(&pool, "a", &[folder("INBOX")]).await.unwrap();
        replace_folders(&pool, "a", &[]).await.unwrap();
        assert_eq!(get_cached_folders(&pool, "a").await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn utc_migration_fixes_mixed_offset_ordering() {
        let pool = test_pool().await;
        seed_account(&pool).await;
        // 09:00-08:00 == 17:00 UTC, which is *later* than 10:00 UTC, but sorts
        // first as a raw string.
        let msgs = [meta(1, "2026-01-01T09:00:00-08:00"), meta(2, "2026-01-01T10:00:00+00:00")];
        cache_messages(&pool, "a", "INBOX", &msgs).await.unwrap();

        sqlx::raw_sql(include_str!("migrations/014_utc_timestamps.sql"))
            .execute(&pool)
            .await
            .unwrap();

        let list = get_cached_messages(&pool, "a", "INBOX", 0, 10).await.unwrap();
        assert_eq!(list.iter().map(|m| m.uid).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(list[0].date, "2026-01-01T17:00:00+00:00");
    }
}
