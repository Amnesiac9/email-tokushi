use anyhow::Result;

use super::Store;
use crate::provider::FileAttachment;
use crate::types::{Draft, DraftAttachment, DraftInput};

#[derive(sqlx::FromRow)]
struct DraftRow {
    id:              String,
    account_id:      String,
    reply_to_id:     Option<i64>,
    folder_id:       Option<String>,
    to_address:      String,
    cc_address:      String,
    bcc_address:     String,
    subject:         String,
    body_html:       Option<String>,
    body_text:       String,
    in_reply_to:     Option<String>,
    is_html_capable: bool,
    closed:          bool,
    created_at:      String,
    updated_at:      String,
}

impl Store {
    pub async fn upsert_draft(&self, d: &DraftInput) -> Result<()> {
        sqlx::query(
            "INSERT INTO drafts
                (id, account_id, reply_to_id, folder_id, to_address, cc_address, bcc_address, subject,
                 body_html, body_text, in_reply_to, is_html_capable, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, datetime('now'))
             ON CONFLICT(id) DO UPDATE SET
                -- Sending from another account: the old server copy isn't ours.
                remote_id       = CASE WHEN drafts.account_id = excluded.account_id
                                       THEN drafts.remote_id END,
                account_id      = excluded.account_id,
                to_address      = excluded.to_address,
                cc_address      = excluded.cc_address,
                bcc_address     = excluded.bcc_address,
                subject         = excluded.subject,
                body_html       = excluded.body_html,
                body_text       = excluded.body_text,
                in_reply_to     = excluded.in_reply_to,
                is_html_capable = excluded.is_html_capable,
                updated_at      = datetime('now')",
        )
        .bind(&d.id)
        .bind(&d.account_id)
        .bind(d.reply_to_id)
        .bind(&d.folder_id)
        .bind(&d.to_address)
        .bind(&d.cc_address)
        .bind(&d.bcc_address)
        .bind(&d.subject)
        .bind(&d.body_html)
        .bind(&d.body_text)
        .bind(&d.in_reply_to)
        .bind(d.is_html_capable)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Account and server id of a saved draft.
    pub async fn draft_owner(&self, id: &str) -> Result<Option<(String, Option<String>)>> {
        Ok(sqlx::query_as("SELECT account_id, remote_id FROM drafts WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// The draft's server id: `None` if the draft no longer exists locally,
    /// `Some(None)` if it has no server copy yet.
    pub async fn draft_remote_id(&self, id: &str) -> Result<Option<Option<String>>> {
        let row: Option<(Option<String>,)> = sqlx::query_as("SELECT remote_id FROM drafts WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|r| r.0))
    }

    /// The local draft whose server copy this is, if any.
    pub async fn draft_with_remote(&self, account_id: &str, remote_id: &str) -> Result<Option<String>> {
        let row: Option<(String,)> = sqlx::query_as("SELECT id FROM drafts WHERE account_id = ? AND remote_id = ?")
            .bind(account_id)
            .bind(remote_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|r| r.0))
    }

    /// Remember the server id; `false` if the draft was deleted meanwhile.
    pub async fn set_draft_remote_id(&self, id: &str, remote_id: &str) -> Result<bool> {
        let done = sqlx::query("UPDATE drafts SET remote_id = ? WHERE id = ?")
            .bind(remote_id)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Closed with Save (out of the draft bar), or open again.
    pub async fn set_draft_closed(&self, id: &str, closed: bool) -> Result<()> {
        sqlx::query("UPDATE drafts SET closed = ? WHERE id = ?").bind(closed).bind(id).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn delete_draft(&self, account_id: &str, id: &str) -> Result<()> {
        self.delete_draft_keeping_files(account_id, id).await?;
        sqlx::query("DELETE FROM draft_attachments WHERE draft_id = ?").bind(id).execute(&self.pool).await?;
        Ok(())
    }

    /// Delete a draft but keep its files, so it can be restored whole this
    /// session (they go at the next start: `drop_unclaimed_draft_files`).
    pub async fn delete_draft_keeping_files(&self, account_id: &str, id: &str) -> Result<()> {
        sqlx::query("DELETE FROM drafts WHERE id = ? AND account_id = ?")
            .bind(id)
            .bind(account_id)
            .execute(&self.pool)
            .await?;
        // A failed attempt to send it is moot now.
        sqlx::query("DELETE FROM outbox WHERE draft_id = ? AND status = 'failed'").bind(id).execute(&self.pool).await?;
        Ok(())
    }

    /// At startup: files of drafts that no longer exist (deleted drafts
    /// kept for Undo, files attached to a draft never saved).
    pub async fn drop_unclaimed_draft_files(&self) -> Result<u64> {
        let done = sqlx::query("DELETE FROM draft_attachments WHERE draft_id NOT IN (SELECT id FROM drafts)")
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected())
    }

    /// Drafts whose server copy has left the Drafts folder: sent or deleted
    /// in another app (the copy is now in Sent Items or Deleted Items), so
    /// they're no longer drafts.  Only for servers whose message ids follow
    /// a message between folders (Graph); IMAP UIDs are per folder.  Drafts
    /// waiting in the outbox are left alone (a scheduled one sits in the
    /// server's Outbox).
    pub async fn drafts_gone_from_server(&self, account_id: &str) -> Result<Vec<String>> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT d.id FROM drafts d
             WHERE d.account_id = ?1 AND d.remote_id IS NOT NULL
               AND EXISTS (SELECT 1 FROM messages m
                           WHERE m.account_id = ?1 AND m.remote_id = d.remote_id
                             AND m.folder_id NOT IN (SELECT id FROM folders
                                                     WHERE account_id = ?1 AND special_use = 'Drafts'))
               AND NOT EXISTS (SELECT 1 FROM outbox o
                               WHERE o.draft_id = d.id AND o.status IN ('queued', 'sending'))",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| r.0).collect())
    }

    pub async fn drafts(&self, account_id: &str) -> Result<Vec<Draft>> {
        let rows: Vec<DraftRow> = sqlx::query_as(
            "SELECT id, account_id, reply_to_id, folder_id, to_address, cc_address, bcc_address, subject,
                    body_html, body_text, in_reply_to, is_html_capable, closed, created_at, updated_at
             FROM drafts
             -- Drafts waiting to be sent aren't drafts to the user.
             WHERE account_id = ?
               AND NOT EXISTS (SELECT 1 FROM outbox o
                               WHERE o.draft_id = drafts.id AND o.status IN ('queued', 'sending'))
             ORDER BY updated_at DESC",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await?;
        let mut drafts = Vec::with_capacity(rows.len());
        for r in rows {
            let attachments = self.draft_attachments(&r.id).await?;
            drafts.push(Draft {
                id: r.id,
                account_id: r.account_id,
                reply_to_id: r.reply_to_id,
                folder_id: r.folder_id,
                to_address: r.to_address,
                cc_address: r.cc_address,
                bcc_address: r.bcc_address,
                attachments,
                subject: r.subject,
                body_html: r.body_html,
                body_text: r.body_text,
                in_reply_to: r.in_reply_to,
                is_html_capable: r.is_html_capable,
                closed: r.closed,
                created_at: r.created_at,
                updated_at: r.updated_at,
            });
        }
        Ok(drafts)
    }

    // ── Draft attachments ────────────────────────────────────────────────────

    pub async fn add_draft_attachment(&self, draft_id: &str, file: &FileAttachment) -> Result<DraftAttachment> {
        let att = DraftAttachment {
            id:           uuid::Uuid::new_v4().to_string(),
            draft_id:     draft_id.to_string(),
            name:         file.name.clone(),
            content_type: file.content_type.clone(),
            size:         file.data.len().min(u32::MAX as usize) as u32,
        };
        sqlx::query(
            "INSERT INTO draft_attachments (id, draft_id, name, content_type, size, data) VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(&att.id)
        .bind(&att.draft_id)
        .bind(&att.name)
        .bind(&att.content_type)
        .bind(att.size as i64)
        .bind(&file.data)
        .execute(&self.pool)
        .await?;
        Ok(att)
    }

    pub async fn remove_draft_attachment(&self, id: &str) -> Result<()> {
        sqlx::query("DELETE FROM draft_attachments WHERE id = ?").bind(id).execute(&self.pool).await?;
        Ok(())
    }

    /// A draft's attachments, without their data, in the order added.
    pub async fn draft_attachments(&self, draft_id: &str) -> Result<Vec<DraftAttachment>> {
        let rows: Vec<(String, String, String, String, i64)> = sqlx::query_as(
            "SELECT id, draft_id, name, content_type, size FROM draft_attachments
             WHERE draft_id = ? ORDER BY created_at, rowid",
        )
        .bind(draft_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(id, draft_id, name, content_type, size)| DraftAttachment {
                id,
                draft_id,
                name,
                content_type,
                size: size.clamp(0, u32::MAX as i64) as u32,
            })
            .collect())
    }

    /// A draft's attachments with their data (for saving or sending).
    pub async fn draft_files(&self, draft_id: &str) -> Result<Vec<FileAttachment>> {
        let rows: Vec<(String, String, Vec<u8>)> = sqlx::query_as(
            "SELECT name, content_type, data FROM draft_attachments WHERE draft_id = ? ORDER BY created_at, rowid",
        )
        .bind(draft_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|(name, content_type, data)| FileAttachment { name, content_type, data }).collect())
    }
}
