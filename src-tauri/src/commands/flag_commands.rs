use std::time::Duration;
use tauri::State;

use crate::{
    auth::oauth,
    db::queries,
    graph,
    imap::sync,
    state::AppState,
};

const STORE_TIMEOUT: Duration = Duration::from_secs(15);

/// UID STORE a single flag through the account's pooled IMAP connection.
async fn store_flag(
    state: &AppState,
    account_id: &str,
    folder: &str,
    uid: u32,
    flag: &'static str,
    add: bool,
) -> Result<(), String> {
    state
        .imap
        .run(account_id, STORE_TIMEOUT, |s| {
            let folder = folder.to_string();
            Box::pin(async move { sync::store_message_flag(s, &folder, uid, flag, add).await })
        })
        .await
        .map_err(|e| e.to_string())
}

// ── set_message_read ──────────────────────────────────────────────────────────

/// Set or unset the IMAP `\Seen` flag on a message.
#[tauri::command]
pub async fn set_message_read(
    state: State<'_, AppState>,
    account_id: String,
    folder: String,
    uid: u32,
    read: bool,
) -> Result<(), String> {
    queries::update_message_read(&state.db, &account_id, &folder, uid, read)
        .await
        .map_err(|e| e.to_string())?;
    store_flag(&state, &account_id, &folder, uid, "\\Seen", read).await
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
    store_flag(&state, &account_id, &folder, uid, "\\Flagged", flagged).await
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
    if completed {
        // Remove the active follow-up flag, then add the completed keyword.
        store_flag(&state, &account_id, &folder, uid, "\\Flagged", false).await?;
        store_flag(&state, &account_id, &folder, uid, "$FollowUpComplete", true).await
    } else {
        store_flag(&state, &account_id, &folder, uid, "$FollowUpComplete", false).await
    }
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

    store_flag(&state, &account_id, &folder, uid, "$Pinned", pinned).await
}
