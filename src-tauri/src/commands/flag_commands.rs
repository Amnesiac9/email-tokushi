use std::time::Duration;
use tauri::State;

use crate::{
    auth::oauth,
    db::queries,
    imap::{client, sync},
    state::AppState,
};

// ── Shared session helper (same pattern as imap_commands) ─────────────────────

async fn ensure_session(
    state: &AppState,
    account_id: &str,
    access_token: &str,
) -> Result<(), String> {
    let accounts = queries::get_accounts(&state.db)
        .await
        .map_err(|e| e.to_string())?;

    let email = accounts
        .iter()
        .find(|a| a.id == account_id)
        .map(|a| a.email.clone())
        .ok_or_else(|| "Account not found".to_string())?;

    let mut sessions = state.imap_sessions.lock().await;
    if !sessions.contains_key(account_id) {
        let session = tokio::time::timeout(
            Duration::from_secs(20),
            client::connect(&email, access_token),
        )
        .await
        .map_err(|_| "IMAP connect timed out after 20s".to_string())?
        .map_err(|e| e.to_string())?;
        sessions.insert(account_id.to_string(), session);
    }

    Ok(())
}

// ── set_message_flagged ───────────────────────────────────────────────────────

/// Set or unset the IMAP `\Flagged` flag on a message.
///
/// This maps to Outlook's "Flag for follow-up".  The DB cache is updated
/// optimistically so `get_messages_cached` reflects the new state immediately.
#[tauri::command]
pub async fn set_message_flagged(
    state: State<'_, AppState>,
    account_id: String,
    folder: String,
    uid: u32,
    flagged: bool,
) -> Result<(), String> {
    // Update the local cache first so reads are consistent even if IMAP is slow.
    queries::update_message_flagged(&state.db, &account_id, &folder, uid, flagged)
        .await
        .map_err(|e| e.to_string())?;

    // Now write to IMAP.
    let access_token = oauth::refresh_if_needed(&account_id)
        .await
        .map_err(|e| e.to_string())?;

    ensure_session(&state, &account_id, &access_token).await?;

    let mut sessions = state.imap_sessions.lock().await;
    let session = sessions.get_mut(&account_id).unwrap();

    tokio::time::timeout(
        Duration::from_secs(15),
        sync::store_message_flag(session, &folder, uid, "\\Flagged", flagged),
    )
    .await
    .map_err(|_| "IMAP STORE timed out".to_string())?
    .map_err(|e| e.to_string())?;

    Ok(())
}

// ── set_message_pinned ────────────────────────────────────────────────────────

/// Set or unset the `$Pinned` IMAP keyword on a message.
///
/// Exchange Online uses this keyword to represent Outlook's pinned messages.
/// The DB cache is updated first for fast local reads.
#[tauri::command]
pub async fn set_message_pinned(
    state: State<'_, AppState>,
    account_id: String,
    folder: String,
    uid: u32,
    pinned: bool,
) -> Result<(), String> {
    queries::update_message_pinned(&state.db, &account_id, &folder, uid, pinned)
        .await
        .map_err(|e| e.to_string())?;

    let access_token = oauth::refresh_if_needed(&account_id)
        .await
        .map_err(|e| e.to_string())?;

    ensure_session(&state, &account_id, &access_token).await?;

    let mut sessions = state.imap_sessions.lock().await;
    let session = sessions.get_mut(&account_id).unwrap();

    tokio::time::timeout(
        Duration::from_secs(15),
        sync::store_message_flag(session, &folder, uid, "$Pinned", pinned),
    )
    .await
    .map_err(|_| "IMAP STORE timed out".to_string())?
    .map_err(|e| e.to_string())?;

    Ok(())
}
