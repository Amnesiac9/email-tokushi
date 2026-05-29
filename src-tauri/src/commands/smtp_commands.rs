use tauri::State;
use uuid::Uuid;

use crate::{
    auth::oauth,
    db::queries,
    smtp::{client, send},
    state::AppState,
};


/// Send a reply email.
///
/// The flow is:
/// 1. Insert an outbox row with status `pending`.
/// 2. Refresh the OAuth2 access token (same token used for IMAP).
/// 3. Mark the outbox row as `sending`.
/// 4. Build and dispatch the SMTP message.
/// 5. Mark as `sent` on success, `failed` (with error text) on failure.
///
/// Returns the outbox row ID on success so the caller can reference it later.
#[tauri::command]
pub async fn send_reply(
    state: State<'_, AppState>,
    account_id: String,
    to_address: String,
    subject: String,
    body_html: Option<String>,
    body_text: String,
    in_reply_to: Option<String>,
    draft_id: Option<String>,
) -> Result<String, String> {
    let outbox_id = Uuid::new_v4().to_string();

    // ── 1. Persist as pending ──────────────────────────────────────────────────
    queries::outbox_insert(
        &state.db,
        &outbox_id,
        &account_id,
        &to_address,
        &subject,
        body_html.as_deref(),
        &body_text,
        in_reply_to.as_deref(),
    )
    .await
    .map_err(|e| format!("Failed to create outbox entry: {}", e))?;

    // ── 2. Refresh OAuth2 token ────────────────────────────────────────────────
    let access_token = match oauth::refresh_if_needed(&account_id).await {
        Ok(t) => t,
        Err(e) => {
            let msg = format!("Failed to refresh OAuth2 token: {}", e);
            queries::outbox_set_status(&state.db, &outbox_id, "failed", Some(&msg))
                .await
                .ok();
            return Err(msg);
        }
    };

    // ── 3. Look up the sender's name and address ───────────────────────────────
    let accounts = queries::get_accounts(&state.db)
        .await
        .map_err(|e| format!("Failed to look up accounts: {}", e))?;

    let account = accounts
        .iter()
        .find(|a| a.id == account_id)
        .ok_or_else(|| "Account not found".to_string())?;

    let from_address = account.email.clone();
    let from_name    = account.display_name.clone();

    // ── 4. Mark as sending ────────────────────────────────────────────────────
    queries::outbox_set_status(&state.db, &outbox_id, "sending", None)
        .await
        .ok();

    // ── 5. Build the message ──────────────────────────────────────────────────
    let params = send::ReplyParams {
        from_address: &from_address,
        from_name:    &from_name,
        to_address:   &to_address,
        subject:      &subject,
        body_html:    body_html.as_deref(),
        body_text:    &body_text,
        in_reply_to:  in_reply_to.as_deref(),
    };

    let message = match send::build_message(&params) {
        Ok(m) => m,
        Err(e) => {
            let msg = format!("Failed to build email message: {}", e);
            queries::outbox_set_status(&state.db, &outbox_id, "failed", Some(&msg))
                .await
                .ok();
            return Err(msg);
        }
    };

    // ── 6. Send via SMTP ──────────────────────────────────────────────────────
    match client::send_via_smtp(&from_address, &access_token, message).await {
        Ok(()) => {
            queries::outbox_set_status(&state.db, &outbox_id, "sent", None)
                .await
                .ok();
            // Delete the local draft so it no longer appears as a backgrounded tab.
            if let Some(did) = &draft_id {
                queries::draft_delete(&state.db, did, &account_id).await.ok();
                eprintln!("[send_reply] draft {} deleted after send", did);
            }
            eprintln!("[send_reply] sent successfully, outbox_id={}", outbox_id);
            Ok(outbox_id)
        }
        Err(e) => {
            let msg = e.to_string();
            eprintln!("[send_reply] SMTP error: {}", msg);
            queries::outbox_set_status(&state.db, &outbox_id, "failed", Some(&msg))
                .await
                .ok();
            Err(msg)
        }
    }
}
