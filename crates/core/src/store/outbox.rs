//! Messages waiting to be sent (delayed send) or being sent.  A row lives
//! from Send until the message is sent (then it's removed) or fails (kept,
//! with the error); its draft stays until then.

use anyhow::Result;
use sqlx::AssertSqlSafe;

use super::Store;
use crate::error::{ApiError, ErrorKind};
use crate::types::{OutboxItem, OutboxStatus, OutgoingInput};

#[derive(sqlx::FromRow)]
struct OutboxRow {
    id:          String,
    account_id:  String,
    to_address:  String,
    cc_address:  String,
    bcc_address: String,
    subject:     String,
    body_html:   Option<String>,
    body_text:   String,
    in_reply_to: Option<String>,
    reply_to_id: Option<i64>,
    draft_id:    Option<String>,
    status:      String,
    error_msg:   Option<String>,
    send_at:     Option<String>,
    created_at:  String,
    scheduled:   bool,
    remote_id:   Option<String>,
    held:        bool,
}

const COLUMNS: &str = "id, account_id, to_address, cc_address, bcc_address, subject, body_html, body_text,
                       in_reply_to, reply_to_id, draft_id, status, error_msg, send_at, created_at, scheduled, remote_id, held";

/// A message in the outbox, with what's needed to send it.
pub struct OutboxEntry {
    pub item:      OutboxItem,
    pub input:     OutgoingInput,
    /// Its server id once the server has it (`MailProvider::prepare_scheduled`).
    pub remote_id: Option<String>,
    /// Submitted: the server sends it itself.
    pub held:      bool,
}

impl OutboxRow {
    fn into_entry(self) -> OutboxEntry {
        let status = match self.status.as_str() {
            "queued" => OutboxStatus::Queued,
            "sending" => OutboxStatus::Sending,
            "sent" => OutboxStatus::Sent,
            _ => OutboxStatus::Failed,
        };
        let send_at = self.send_at.unwrap_or(self.created_at);
        let item = OutboxItem {
            id: self.id,
            account_id: self.account_id.clone(),
            draft_id: self.draft_id.clone(),
            reply_to_id: self.reply_to_id,
            is_reply: self.in_reply_to.is_some(),
            to_address: self.to_address.clone(),
            subject: self.subject.clone(),
            preview: crate::preview::snippet(&self.body_text),
            send_at: send_at.clone(),
            scheduled: self.scheduled,
            on_server: self.remote_id.is_some() && self.held,
            status,
            error: self.error_msg.map(|m| ApiError::new(ErrorKind::Other, m)),
        };
        let input = OutgoingInput {
            account_id:  self.account_id,
            to_address:  self.to_address,
            cc_address:  self.cc_address,
            bcc_address: self.bcc_address,
            subject:     self.subject,
            body_html:   self.body_html,
            body_text:   self.body_text,
            in_reply_to: self.in_reply_to,
            reply_to_id: self.reply_to_id,
            draft_id:    self.draft_id,
            send_at:     Some(send_at),
            scheduled:   self.scheduled,
        };
        OutboxEntry { item, input, remote_id: self.remote_id, held: self.held }
    }
}

impl Store {
    /// Queue a message to go at `send_at`.  `None` if its draft is already
    /// waiting or being sent.
    pub async fn outbox_insert(&self, id: &str, m: &OutgoingInput, send_at: &str) -> Result<Option<OutboxItem>> {
        let mut tx = self.pool.begin().await?;
        if let Some(draft_id) = &m.draft_id {
            let busy: Option<(String,)> = sqlx::query_as(
                "SELECT id FROM outbox WHERE draft_id = ? AND status IN ('queued', 'sending')",
            )
            .bind(draft_id)
            .fetch_optional(&mut *tx)
            .await?;
            if busy.is_some() {
                return Ok(None);
            }
            // An earlier failed attempt is replaced by this one.
            sqlx::query("DELETE FROM outbox WHERE draft_id = ? AND status = 'failed'")
                .bind(draft_id)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query(
            "INSERT INTO outbox (id, account_id, to_address, cc_address, bcc_address, subject, body_html, body_text,
                                 in_reply_to, reply_to_id, draft_id, status, send_at, scheduled)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'queued', ?, ?)",
        )
        .bind(id)
        .bind(&m.account_id)
        .bind(&m.to_address)
        .bind(&m.cc_address)
        .bind(&m.bcc_address)
        .bind(&m.subject)
        .bind(&m.body_html)
        .bind(&m.body_text)
        .bind(&m.in_reply_to)
        .bind(m.reply_to_id)
        .bind(&m.draft_id)
        .bind(send_at)
        .bind(m.scheduled)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(self.outbox_entry(id).await?.map(|e| e.item))
    }

    pub async fn outbox_entry(&self, id: &str) -> Result<Option<OutboxEntry>> {
        let row: Option<OutboxRow> = sqlx::query_as(AssertSqlSafe(format!("SELECT {COLUMNS} FROM outbox WHERE id = ?")))
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(OutboxRow::into_entry))
    }

    /// Messages waiting or being sent, the next to go first.
    pub async fn outbox_pending(&self) -> Result<Vec<OutboxItem>> {
        let rows: Vec<OutboxRow> = sqlx::query_as(AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM outbox WHERE status IN ('queued', 'sending') ORDER BY send_at, created_at"
        )))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| r.into_entry().item).collect())
    }

    /// Take a waiting message (to send it, hand it to the server, or take
    /// it back); `false` if it was cancelled or someone else has it.
    pub async fn outbox_claim(&self, id: &str) -> Result<bool> {
        let done = sqlx::query("UPDATE outbox SET status = 'sending' WHERE id = ? AND status = 'queued'")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Give back a message taken with `outbox_claim`, unchanged.
    pub async fn outbox_unclaim(&self, id: &str) -> Result<()> {
        sqlx::query("UPDATE outbox SET status = 'queued' WHERE id = ? AND status = 'sending'")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Back to waiting (after `outbox_claim`), optionally at a new time
    /// and with its Send later mark changed.
    pub async fn outbox_requeue(&self, id: &str, send_at: Option<&str>, scheduled: Option<bool>) -> Result<()> {
        sqlx::query(
            "UPDATE outbox SET status = 'queued', send_at = COALESCE(?, send_at), scheduled = COALESCE(?, scheduled)
             WHERE id = ? AND status = 'sending'",
        )
        .bind(send_at)
        .bind(scheduled)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The server has the message (as a draft to go at its time) under `remote_id`.
    pub async fn outbox_prepared(&self, id: &str, remote_id: &str) -> Result<()> {
        sqlx::query("UPDATE outbox SET remote_id = ?, held = 0 WHERE id = ?")
            .bind(remote_id)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// The server took the message: it sends it itself.
    pub async fn outbox_held(&self, id: &str) -> Result<()> {
        sqlx::query("UPDATE outbox SET held = 1 WHERE id = ? AND remote_id IS NOT NULL")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// The server no longer has this message (it was taken back).
    pub async fn outbox_forget_remote(&self, id: &str) -> Result<()> {
        sqlx::query("UPDATE outbox SET remote_id = NULL, held = 0 WHERE id = ?").bind(id).execute(&self.pool).await?;
        Ok(())
    }

    /// Remove a message that went (or was taken back after `outbox_claim`).
    pub async fn outbox_sent(&self, id: &str) -> Result<()> {
        sqlx::query("DELETE FROM outbox WHERE id = ?").bind(id).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn outbox_failed(&self, id: &str, error: &str) -> Result<()> {
        sqlx::query("UPDATE outbox SET status = 'failed', error_msg = ? WHERE id = ?")
            .bind(error)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// At startup.  A message taken for handing to the server or taking
    /// back, or one the server has, waits again (what the server has is
    /// checked when it's next needed).  One that was being sent counts as
    /// failed: it may or may not have gone, and its draft comes back.
    /// Returns the waiting ones (to be sent when due) and the failed ones.
    pub async fn outbox_recover(&self) -> Result<(Vec<String>, Vec<OutboxItem>)> {
        let now = super::now_rfc3339();
        sqlx::query(
            "UPDATE outbox SET status = 'queued'
             WHERE status = 'sending' AND (remote_id IS NOT NULL OR (send_at IS NOT NULL AND send_at > ?))",
        )
        .bind(&now)
        .execute(&self.pool)
        .await?;
        let cut_off: Vec<OutboxRow> = sqlx::query_as(AssertSqlSafe(format!("SELECT {COLUMNS} FROM outbox WHERE status = 'sending'")))
            .fetch_all(&self.pool)
            .await?;
        sqlx::query(
            "UPDATE outbox SET status = 'failed',
                    error_msg = 'Tokushi closed while this was being sent, so it may not have gone out. Check Sent before sending it again.'
             WHERE status = 'sending'",
        )
        .execute(&self.pool)
        .await?;
        let mut failed = Vec::new();
        for row in cut_off {
            if let Some(entry) = self.outbox_entry(&row.id).await? {
                failed.push(entry.item);
            }
        }
        let ids: Vec<(String,)> =
            sqlx::query_as("SELECT id FROM outbox WHERE status = 'queued' ORDER BY send_at").fetch_all(&self.pool).await?;
        Ok((ids.into_iter().map(|r| r.0).collect(), failed))
    }

    /// Whether a draft is waiting in the outbox or being sent.
    pub async fn draft_sending(&self, draft_id: &str) -> Result<bool> {
        let row: Option<(i64,)> = sqlx::query_as(
            "SELECT 1 FROM outbox WHERE draft_id = ? AND status IN ('queued', 'sending') LIMIT 1",
        )
        .bind(draft_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.is_some())
    }
}

impl Store {
    /// Forget a draft's server copy (it was deleted on the server).
    pub async fn clear_draft_remote_id(&self, id: &str) -> Result<()> {
        sqlx::query("UPDATE drafts SET remote_id = NULL WHERE id = ?").bind(id).execute(&self.pool).await?;
        Ok(())
    }
}
