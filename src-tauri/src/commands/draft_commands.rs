use std::{collections::HashMap, sync::Arc, time::Duration};
use sqlx::SqlitePool;
use tauri::State;
use tokio::sync::Mutex;

use crate::{
    auth::oauth,
    db::queries,
    imap::{client, sync},
    imap::client::ImapSession,
    smtp::send,
    state::AppState,
    types::DraftRow,
};

// ── save_draft ────────────────────────────────────────────────────────────────

/// Upsert a draft locally, then attempt to APPEND it to the IMAP Drafts folder
/// as a best-effort background operation.  Returns immediately after the local
/// write — IMAP failures are logged but do not cause an error.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn save_draft(
    state: State<'_, AppState>,
    id: String,
    account_id: String,
    reply_to_uid: Option<i64>,
    folder_name: Option<String>,
    to_address: String,
    subject: String,
    body_html: Option<String>,
    body_text: String,
    in_reply_to: Option<String>,
    is_html_capable: bool,
) -> Result<(), String> {
    // ── 1. Local persist ───────────────────────────────────────────────────────
    queries::draft_upsert(
        &state.db,
        &id,
        &account_id,
        reply_to_uid,
        folder_name.as_deref(),
        &to_address,
        &subject,
        body_html.as_deref(),
        &body_text,
        in_reply_to.as_deref(),
        is_html_capable,
    )
    .await
    .map_err(|e| format!("Failed to save draft locally: {}", e))?;

    eprintln!("[save_draft] local persist ok, id={}", id);

    // ── 2. IMAP UPSERT — best-effort, non-fatal ───────────────────────────────
    // Only attempt if we have enough info to build a valid RFC 2822 message.
    if !to_address.is_empty() && !subject.is_empty() {
        let _ = try_imap_append(
            &state.db,
            Arc::clone(&state.imap_sessions),
            &account_id,
            &id,
            &to_address,
            &subject,
            body_html.as_deref(),
            &body_text,
            in_reply_to.as_deref(),
        )
        .await;
    }

    Ok(())
}

/// Attempt IMAP UPSERT (delete previous + append new) to the Drafts folder.
/// Any error is logged and discarded — this is a best-effort sync.
async fn try_imap_append(
    db: &SqlitePool,
    imap_sessions: Arc<Mutex<HashMap<String, ImapSession>>>,
    account_id: &str,
    draft_id: &str,
    to_address: &str,
    subject: &str,
    body_html: Option<&str>,
    body_text: &str,
    in_reply_to: Option<&str>,
) {
    // Refresh token
    let access_token = match oauth::refresh_if_needed(account_id).await {
        Ok(t) => t,
        Err(e) => { eprintln!("[save_draft] token refresh failed: {}", e); return; }
    };

    // Sender info
    let accounts = match queries::get_accounts(db).await {
        Ok(a) => a,
        Err(e) => { eprintln!("[save_draft] account lookup failed: {}", e); return; }
    };
    let account = match accounts.iter().find(|a| a.id == account_id) {
        Some(a) => a.clone(),
        None => { eprintln!("[save_draft] account not found"); return; }
    };

    // Build RFC 2822 bytes via lettre
    let params = send::ReplyParams {
        from_address: &account.email,
        from_name:    &account.display_name,
        to_address,
        subject,
        body_html,
        body_text:    if body_text.trim().is_empty() { "(draft)" } else { body_text },
        in_reply_to,
    };
    let msg = match send::build_message(&params) {
        Ok(m) => m,
        Err(e) => { eprintln!("[save_draft] build_message failed: {}", e); return; }
    };
    let bytes = msg.0.formatted();

    // Find the Drafts folder name from cache
    let folders = match queries::get_cached_folders(db, account_id).await {
        Ok(f) => f,
        Err(e) => { eprintln!("[save_draft] folder cache failed: {}", e); return; }
    };
    let drafts_folder = match folders.iter().find(|f| f.special_use.as_deref() == Some("Drafts")) {
        Some(f) => f.name.clone(),
        None => { eprintln!("[save_draft] no Drafts folder found in cache"); return; }
    };

    // Ensure IMAP session
    {
        let mut sessions = imap_sessions.lock().await;
        if !sessions.contains_key(account_id) {
            match tokio::time::timeout(
                Duration::from_secs(15),
                client::connect(&account.email, &access_token),
            )
            .await
            {
                Ok(Ok(session)) => { sessions.insert(account_id.to_string(), session); }
                Ok(Err(e)) => { eprintln!("[save_draft] IMAP connect failed: {}", e); return; }
                Err(_)     => { eprintln!("[save_draft] IMAP connect timed out"); return; }
            }
        }
    }

    // UPSERT (delete previous copy, then append new one)
    let mut sessions = imap_sessions.lock().await;
    if let Some(session) = sessions.get_mut(account_id) {
        match tokio::time::timeout(
            Duration::from_secs(20),
            sync::upsert_to_drafts(session, &drafts_folder, draft_id, &bytes),
        )
        .await
        {
            Ok(Ok(())) => eprintln!("[save_draft] IMAP upsert ok"),
            Ok(Err(e)) => eprintln!("[save_draft] IMAP upsert failed: {}", e),
            Err(_)     => eprintln!("[save_draft] IMAP upsert timed out"),
        }
    }
}

// ── delete_draft ──────────────────────────────────────────────────────────────

#[tauri::command]
pub async fn delete_draft(
    state: State<'_, AppState>,
    account_id: String,
    id: String,
) -> Result<(), String> {
    queries::draft_delete(&state.db, &id, &account_id)
        .await
        .map_err(|e| format!("Failed to delete draft: {}", e))?;
    eprintln!("[delete_draft] deleted id={}", id);
    Ok(())
}

// ── load_drafts ───────────────────────────────────────────────────────────────

#[tauri::command]
pub async fn load_drafts(
    state: State<'_, AppState>,
    account_id: String,
) -> Result<Vec<DraftRow>, String> {
    queries::drafts_for_account(&state.db, &account_id)
        .await
        .map_err(|e| e.to_string())
}
