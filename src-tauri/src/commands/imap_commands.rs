use std::time::Duration;
use tauri::State;

use crate::{
    auth::oauth,
    db::queries,
    imap::{client, sync},
    state::AppState,
    types::{Folder, MessageBody, MessageMeta},
};

// ── Shared helpers ────────────────────────────────────────────────────────────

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

// ── get_folders ───────────────────────────────────────────────────────────────

#[tauri::command]
pub async fn get_folders(
    state: State<'_, AppState>,
    account_id: String,
) -> Result<Vec<Folder>, String> {
    eprintln!("[get_folders] refreshing token");
    let access_token = oauth::refresh_if_needed(&account_id)
        .await
        .map_err(|e| e.to_string())?;

    eprintln!("[get_folders] ensuring IMAP session");
    ensure_session(&state, &account_id, &access_token).await?;

    let mut sessions = state.imap_sessions.lock().await;
    let session = sessions.get_mut(&account_id).unwrap();

    eprintln!("[get_folders] listing folders");
    let imap_result = tokio::time::timeout(
        Duration::from_secs(20),
        sync::list_folders(session),
    )
    .await
    .map_err(|_| "IMAP LIST timed out".to_string())
    .and_then(|r| r.map_err(|e| e.to_string()));

    match imap_result {
        Ok(folders) => {
            eprintln!("[get_folders] got {} folders, caching", folders.len());
            queries::cache_folders(&state.db, &account_id, &folders)
                .await
                .ok();
            Ok(folders)
        }
        Err(e) => {
            // Try the local cache before returning an error
            eprintln!("[get_folders] IMAP error: {}; trying cache", e);
            let cached = queries::get_cached_folders(&state.db, &account_id)
                .await
                .unwrap_or_default();
            if !cached.is_empty() {
                eprintln!("[get_folders] returning {} cached folders", cached.len());
                Ok(cached)
            } else {
                Err(e)
            }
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
    let access_token = oauth::refresh_if_needed(&account_id)
        .await
        .map_err(|e| e.to_string())?;

    ensure_session(&state, &account_id, &access_token).await?;

    let mut sessions = state.imap_sessions.lock().await;
    let session = sessions.get_mut(&account_id).unwrap();

    match sync::fetch_message_list(session, &folder, offset, limit).await {
        Ok(messages) => {
            queries::cache_messages(&state.db, &account_id, &folder, &messages)
                .await
                .ok();
            Ok(messages)
        }
        Err(e) => {
            // Fall back to the local cache so the UI isn't left empty
            eprintln!("[get_messages] IMAP error: {}; trying cache", e);
            let cached = queries::get_cached_messages(&state.db, &account_id, &folder, offset, limit)
                .await
                .unwrap_or_default();
            if !cached.is_empty() {
                Ok(cached)
            } else {
                Err(e.to_string())
            }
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
        eprintln!("[get_message_body] cache hit uid={}", uid);
        return Ok(body);
    }

    // ── 2. Cache miss → download raw bytes, then release the IMAP lock ────
    eprintln!("[get_message_body] cache miss uid={}, fetching from IMAP", uid);

    let access_token = oauth::refresh_if_needed(&account_id)
        .await
        .map_err(|e| e.to_string())?;

    ensure_session(&state, &account_id, &access_token).await?;

    // Download inside a scoped block so the session lock is released before
    // any further work (parsing, DB writes).  This keeps the IMAP session free
    // for other requests while we do CPU-only work.
    let raw: Vec<u8> = {
        let mut sessions = state.imap_sessions.lock().await;
        let session = sessions.get_mut(&account_id).unwrap();
        tokio::time::timeout(
            Duration::from_secs(30),
            sync::download_raw_body(session, &folder, uid),
        )
        .await
        .map_err(|_| "body fetch timed out".to_string())?
        .map_err(|e| e.to_string())?
    }; // ← IMAP session lock released here

    // ── 3. Parse HTML/text + extract inline images (no IMAP needed) ────────
    let (body, cid_map) = sync::parse_body_with_images(&raw).map_err(|e| e.to_string())?;

    eprintln!(
        "[get_message_body] parsed uid={}: html={} text={} cid_images={}",
        uid,
        body.html.as_deref().map(|s| s.len()).unwrap_or(0),
        body.text.as_deref().map(|s| s.len()).unwrap_or(0),
        cid_map.len(),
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
