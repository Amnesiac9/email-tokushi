use std::time::Duration;
use tauri::State;

use crate::{
    auth::oauth,
    db::queries,
    graph,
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

// ── set_message_completed ─────────────────────────────────────────────────────

/// Mark or unmark a message as "follow-up complete".
///
/// Uses **two** write paths so it works with both classic Outlook (IMAP keywords)
/// and new Outlook on Windows (which routes flag state through Microsoft Graph /
/// Microsoft To-Do rather than reading raw IMAP keywords):
///
/// 1. **Microsoft Graph API** — PATCH `flag.flagStatus` to `"complete"` or
///    `"notFlagged"`.  This is the authoritative path for new Outlook.
///    Requires a Graph-scoped token; if the token isn't available (account added
///    before Graph consent was requested) the call is skipped with a warning.
///
/// 2. **IMAP keyword** — add/remove `$FollowUpComplete` and clear `\Flagged`
///    when completing.  This keeps classic Outlook / other IMAP clients in sync.
#[tauri::command]
pub async fn set_message_completed(
    state: State<'_, AppState>,
    account_id: String,
    folder: String,
    uid: u32,
    completed: bool,
) -> Result<(), String> {
    // ── 1. Optimistic DB cache update ────────────────────────────────────────
    queries::update_message_completed(&state.db, &account_id, &folder, uid, completed)
        .await
        .map_err(|e| e.to_string())?;

    // ── 2. Microsoft Graph API (new Outlook) ─────────────────────────────────
    // Look up the RFC 2822 Message-ID so we can find the message in Graph.
    let mid = queries::get_internet_message_id(&state.db, &account_id, &folder, uid)
        .await
        .map_err(|e| e.to_string())?;

    if let Some(ref message_id) = mid {
        match oauth::get_graph_token(&account_id).await {
            Ok(Some(graph_token)) => {
                let flag_status = if completed { "complete" } else { "notFlagged" };
                if let Err(e) = graph::set_flag_status(&graph_token, message_id, flag_status).await {
                    // Non-fatal: Graph may not find the message (e.g. wrong folder/account).
                    eprintln!("[set_message_completed] Graph update failed (non-fatal): {}", e);
                }
            }
            Ok(None) => {
                eprintln!(
                    "[set_message_completed] Graph token unavailable for {} — \
                     re-authenticate to enable full new-Outlook sync",
                    account_id
                );
            }
            Err(e) => {
                eprintln!("[set_message_completed] Graph token error (non-fatal): {}", e);
            }
        }
    } else {
        eprintln!(
            "[set_message_completed] no internet_message_id cached for uid={} — \
             refresh the message list once to populate it",
            uid
        );
    }

    // ── 3. IMAP keyword (classic Outlook / other clients) ────────────────────
    let access_token = oauth::refresh_if_needed(&account_id)
        .await
        .map_err(|e| e.to_string())?;

    ensure_session(&state, &account_id, &access_token).await?;

    let mut sessions = state.imap_sessions.lock().await;
    let session = sessions.get_mut(&account_id).unwrap();

    if completed {
        // Remove the active follow-up flag, then add the completed keyword.
        tokio::time::timeout(
            Duration::from_secs(15),
            sync::store_message_flag(session, &folder, uid, "\\Flagged", false),
        )
        .await
        .map_err(|_| "IMAP STORE timed out".to_string())?
        .map_err(|e| e.to_string())?;

        tokio::time::timeout(
            Duration::from_secs(15),
            sync::store_message_flag(session, &folder, uid, "$FollowUpComplete", true),
        )
        .await
        .map_err(|_| "IMAP STORE timed out".to_string())?
        .map_err(|e| e.to_string())?;
    } else {
        tokio::time::timeout(
            Duration::from_secs(15),
            sync::store_message_flag(session, &folder, uid, "$FollowUpComplete", false),
        )
        .await
        .map_err(|_| "IMAP STORE timed out".to_string())?
        .map_err(|e| e.to_string())?;
    }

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
