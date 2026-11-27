use std::time::Duration;
use tauri::State;

use crate::{
    db::queries,
    imap::sync,
    state::AppState,
    types::{Folder, MessageBody, MessageMeta},
};

const LIST_TIMEOUT:  Duration = Duration::from_secs(20);
const FETCH_TIMEOUT: Duration = Duration::from_secs(30);

// ── get_folders ───────────────────────────────────────────────────────────────

#[tauri::command]
pub async fn get_folders(
    state: State<'_, AppState>,
    account_id: String,
) -> Result<Vec<Folder>, String> {
    let result = state
        .imap
        .run(&account_id, LIST_TIMEOUT, |s| Box::pin(sync::list_folders(s)))
        .await;

    match result {
        Ok(folders) => {
            if let Err(e) = queries::replace_folders(&state.db, &account_id, &folders).await {
                tracing::warn!(error = %e, "failed to cache folder list");
            }
            Ok(folders)
        }
        Err(e) => {
            // Fall back to the local cache before returning an error
            tracing::warn!(error = %e, "IMAP LIST failed; trying cache");
            let cached = queries::get_cached_folders(&state.db, &account_id)
                .await
                .unwrap_or_default();
            if cached.is_empty() { Err(e.to_string()) } else { Ok(cached) }
        }
    }
}

// ── get_messages ──────────────────────────────────────────────────────────────

#[tauri::command]
pub async fn get_messages(
    state: State<'_, AppState>,
    account_id: String,
    folder: String,
    offset: u32,
    limit: u32,
) -> Result<Vec<MessageMeta>, String> {
    let result = state
        .imap
        .run(&account_id, FETCH_TIMEOUT, |s| {
            let folder = folder.clone();
            Box::pin(async move { sync::fetch_message_list(s, &folder, offset, limit).await })
        })
        .await;

    match result {
        Ok(messages) => {
            if let Err(e) = queries::cache_messages(&state.db, &account_id, &folder, &messages).await {
                tracing::warn!(error = %e, "failed to cache message list");
            }
            Ok(messages)
        }
        Err(e) => {
            // Fall back to the local cache so the UI isn't left empty
            tracing::warn!(error = %e, folder, "IMAP message list failed; trying cache");
            let cached = queries::get_cached_messages(&state.db, &account_id, &folder, offset, limit)
                .await
                .unwrap_or_default();
            if cached.is_empty() { Err(e.to_string()) } else { Ok(cached) }
        }
    }
}

/// Return the cached message list without touching IMAP.
/// The frontend calls this first to show something immediately, then calls
/// `get_messages` in the background to refresh.
#[tauri::command]
pub async fn get_messages_cached(
    state: State<'_, AppState>,
    account_id: String,
    folder: String,
    offset: u32,
    limit: u32,
) -> Result<Vec<MessageMeta>, String> {
    queries::get_cached_messages(&state.db, &account_id, &folder, offset, limit)
        .await
        .map_err(|e| e.to_string())
}

// ── get_message_body ──────────────────────────────────────────────────────────

#[tauri::command]
pub async fn get_message_body(
    state: State<'_, AppState>,
    account_id: String,
    uid: u32,
    folder: String,
) -> Result<MessageBody, String> {
    // ── 1. Cache hit → return immediately, no IMAP needed ──────────────────
    if let Ok(Some(body)) =
        queries::get_cached_body(&state.db, &account_id, &folder, uid).await
    {
        tracing::debug!(uid, "body cache hit");
        return Ok(body);
    }

    // ── 2. Cache miss → download raw bytes.  The pool releases the account's
    //       connection as soon as the download finishes, so parsing and DB
    //       writes below don't hold up other requests.
    tracing::debug!(uid, "body cache miss, fetching from IMAP");
    let raw: Vec<u8> = state
        .imap
        .run(&account_id, FETCH_TIMEOUT, |s| {
            let folder = folder.clone();
            Box::pin(async move { sync::download_raw_body(s, &folder, uid).await })
        })
        .await
        .map_err(|e| e.to_string())?;

    // ── 3. Parse HTML/text + extract inline images (no IMAP needed) ────────
    let (body, cid_map) = sync::parse_body_with_images(&raw).map_err(|e| e.to_string())?;

    tracing::debug!(
        uid,
        html = body.html.as_deref().map(|s| s.len()).unwrap_or(0),
        text = body.text.as_deref().map(|s| s.len()).unwrap_or(0),
        cid_images = cid_map.len(),
        "parsed message body",
    );

    // ── 4. Persist body to cache ───────────────────────────────────────────
    queries::cache_body(
        &state.db, &account_id, &folder, uid,
        body.html.as_deref(), body.text.as_deref(),
    )
    .await
    .ok();

    // ── 5. Persist image map to cache ──────────────────────────────────────
    if !cid_map.is_empty() {
        queries::cache_images(&state.db, &account_id, &folder, uid, &cid_map)
            .await
            .ok();
    }

    Ok(body)
}

// ── get_message_images ────────────────────────────────────────────────────────

/// Return the inline-image map for a message.  This is always a fast DB read —
/// the images are populated by `get_message_body` on first fetch.
#[tauri::command]
pub async fn get_message_images(
    state: State<'_, AppState>,
    account_id: String,
    uid: u32,
    folder: String,
) -> Result<std::collections::HashMap<String, String>, String> {
    queries::get_cached_images(&state.db, &account_id, &folder, uid)
        .await
        .map_err(|e| e.to_string())
}

// ── clear_message_cache ───────────────────────────────────────────────────────

/// Wipe all cached message bodies, previews, and inline images for an account.
/// Message metadata (subject, sender, date, read state) is preserved so the
/// folder list stays populated.  The next body open re-fetches from IMAP.
#[tauri::command]
pub async fn clear_message_cache(
    state: State<'_, AppState>,
    account_id: String,
) -> Result<(), String> {
    queries::clear_message_cache(&state.db, &account_id)
        .await
        .map_err(|e| e.to_string())
}
