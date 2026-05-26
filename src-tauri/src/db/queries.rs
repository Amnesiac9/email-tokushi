use anyhow::Result;
use sqlx::SqlitePool;
use crate::types::{Account, MessageMeta};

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

pub async fn delete_account(pool: &SqlitePool, account_id: &str) -> Result<()> {
    sqlx::query("DELETE FROM accounts WHERE id = ?")
        .bind(account_id)
        .execute(pool)
        .await?;
    Ok(())
}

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
                 date_received, is_read, has_attachments, preview)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(account_id, folder_name, uid) DO UPDATE SET
                subject=excluded.subject,
                from_address=excluded.from_address,
                from_name=excluded.from_name,
                date_received=excluded.date_received,
                is_read=excluded.is_read,
                preview=excluded.preview",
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
    let rows: Vec<(i64, Option<String>, Option<String>, Option<String>, Option<String>, bool, bool, Option<String>)> =
        sqlx::query_as(
            "SELECT uid, subject, from_address, from_name, date_received,
                    is_read, has_attachments, preview
             FROM messages
             WHERE account_id = ? AND folder_name = ?
             ORDER BY date_received DESC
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
        .map(|(uid, subject, from_address, from_name, date, is_read, has_attachments, preview)| {
            MessageMeta {
                uid: uid as u32,
                subject: subject.unwrap_or_default(),
                from_name: from_name.unwrap_or_default(),
                from_address: from_address.unwrap_or_default(),
                date: date.unwrap_or_default(),
                is_read,
                has_attachments,
                preview: preview.unwrap_or_default(),
            }
        })
        .collect())
}
