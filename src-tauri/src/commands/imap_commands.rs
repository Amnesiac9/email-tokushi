use tauri::State;

use crate::{
    auth::oauth,
    db::queries,
    imap::{client, sync},
    state::AppState,
    types::{Folder, MessageBody, MessageMeta},
};

#[tauri::command]
pub async fn get_folders(
    state: State<'_, AppState>,
    account_id: String,
) -> Result<Vec<Folder>, String> {
    eprintln!("[get_folders] refreshing token");
    let access_token = oauth::refresh_if_needed(&account_id)
        .await
        .map_err(|e| e.to_string())?;

    eprintln!("[get_folders] got token, fetching account from db");
    let accounts = queries::get_accounts(&state.db)
        .await
        .map_err(|e| e.to_string())?;

    let email = accounts
        .iter()
        .find(|a| a.id == account_id)
        .map(|a| a.email.clone())
        .ok_or_else(|| "Account not found".to_string())?;

    eprintln!("[get_folders] connecting IMAP for {}", email);
    let mut sessions = state.imap_sessions.lock().await;

    if !sessions.contains_key(&account_id) {
        let session = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            client::connect(&email, &access_token),
        )
        .await
        .map_err(|_| "IMAP connect timed out after 20s".to_string())?
        .map_err(|e| e.to_string())?;
        sessions.insert(account_id.clone(), session);
    }

    eprintln!("[get_folders] connected, listing folders");
    let session = sessions.get_mut(&account_id).unwrap();

    let result = tokio::time::timeout(
        std::time::Duration::from_secs(20),
        sync::list_folders(session),
    )
    .await
    .map_err(|_| "IMAP LIST timed out after 20s".to_string())?
    .map_err(|e| e.to_string());

    eprintln!("[get_folders] done: {:?}", result.as_ref().map(|v| v.len()));
    result
}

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

    let accounts = queries::get_accounts(&state.db)
        .await
        .map_err(|e| e.to_string())?;

    let email = accounts
        .iter()
        .find(|a| a.id == account_id)
        .map(|a| a.email.clone())
        .ok_or_else(|| "Account not found".to_string())?;

    let mut sessions = state.imap_sessions.lock().await;

    if !sessions.contains_key(&account_id) {
        let session = client::connect(&email, &access_token)
            .await
            .map_err(|e| e.to_string())?;
        sessions.insert(account_id.clone(), session);
    }

    let session = sessions.get_mut(&account_id).unwrap();

    let messages = sync::fetch_message_list(session, &folder, offset, limit)
        .await
        .map_err(|e| e.to_string())?;

    // Cache to SQLite
    queries::cache_messages(&state.db, &account_id, &folder, &messages)
        .await
        .ok(); // non-fatal

    Ok(messages)
}

#[tauri::command]
pub async fn get_message_body(
    state: State<'_, AppState>,
    account_id: String,
    uid: u32,
    folder: String,
) -> Result<MessageBody, String> {
    let access_token = oauth::refresh_if_needed(&account_id)
        .await
        .map_err(|e| e.to_string())?;

    let accounts = queries::get_accounts(&state.db)
        .await
        .map_err(|e| e.to_string())?;

    let email = accounts
        .iter()
        .find(|a| a.id == account_id)
        .map(|a| a.email.clone())
        .ok_or_else(|| "Account not found".to_string())?;

    let mut sessions = state.imap_sessions.lock().await;

    if !sessions.contains_key(&account_id) {
        let session = client::connect(&email, &access_token)
            .await
            .map_err(|e| e.to_string())?;
        sessions.insert(account_id.clone(), session);
    }

    let session = sessions.get_mut(&account_id).unwrap();

    sync::fetch_message_body(session, &folder, uid)
        .await
        .map_err(|e| e.to_string())
}
