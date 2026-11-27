use anyhow::Result;

use super::Store;
use crate::types::{Draft, DraftInput, OutgoingInput};

type DraftRow = (
    String, String, Option<i64>, Option<String>, String, String, Option<String>,
    String, Option<String>, bool, String, String,
);

impl Store {
    pub async fn upsert_draft(&self, d: &DraftInput) -> Result<()> {
        sqlx::query(
            "INSERT INTO drafts
                (id, account_id, reply_to_id, folder_id, to_address, subject,
                 body_html, body_text, in_reply_to, is_html_capable, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, datetime('now'))
             ON CONFLICT(id) DO UPDATE SET
                -- Sending from another account: the old server copy isn't ours.
                remote_id       = CASE WHEN drafts.account_id = excluded.account_id
                                       THEN drafts.remote_id END,
                account_id      = excluded.account_id,
                to_address      = excluded.to_address,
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

    /// Remember the server id; `false` if the draft was deleted meanwhile.
    pub async fn set_draft_remote_id(&self, id: &str, remote_id: &str) -> Result<bool> {
        let done = sqlx::query("UPDATE drafts SET remote_id = ? WHERE id = ?")
            .bind(remote_id)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn delete_draft(&self, account_id: &str, id: &str) -> Result<()> {
        sqlx::query("DELETE FROM drafts WHERE id = ? AND account_id = ?")
            .bind(id)
            .bind(account_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn drafts(&self, account_id: &str) -> Result<Vec<Draft>> {
        let rows: Vec<DraftRow> = sqlx::query_as(
            "SELECT id, account_id, reply_to_id, folder_id, to_address, subject,
                    body_html, body_text, in_reply_to, is_html_capable, created_at, updated_at
             FROM drafts WHERE account_id = ? ORDER BY updated_at DESC",
        )
        .bind(account_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| Draft {
                id: r.0,
                account_id: r.1,
                reply_to_id: r.2,
                folder_id: r.3,
                to_address: r.4,
                subject: r.5,
                body_html: r.6,
                body_text: r.7,
                in_reply_to: r.8,
                is_html_capable: r.9,
                created_at: r.10,
                updated_at: r.11,
            })
            .collect())
    }

    // ── Outbox ───────────────────────────────────────────────────────────────

    pub async fn outbox_insert(&self, id: &str, m: &OutgoingInput) -> Result<()> {
        sqlx::query(
            "INSERT INTO outbox (id, account_id, to_address, subject, body_html, body_text, in_reply_to, status)
             VALUES (?, ?, ?, ?, ?, ?, ?, 'sending')",
        )
        .bind(id)
        .bind(&m.account_id)
        .bind(&m.to_address)
        .bind(&m.subject)
        .bind(&m.body_html)
        .bind(&m.body_text)
        .bind(&m.in_reply_to)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn outbox_set_status(&self, id: &str, status: &str, error: Option<&str>) -> Result<()> {
        sqlx::query(
            "UPDATE outbox SET status = ?, error_msg = ?,
                    sent_at = CASE WHEN ? = 'sent' THEN datetime('now') ELSE sent_at END
             WHERE id = ?",
        )
        .bind(status)
        .bind(error)
        .bind(status)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
