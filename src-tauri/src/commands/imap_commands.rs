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
    let access_token = oauth::refresh_if_needed(&account_id)
        .await
        .map_err(|e| e.to_string())?;

    // Get account email from DB to use as IMAP username
    let accounts = queries::get_accounts(&state.db)
        .await
        .map_err(|e| e.to_string())?;

    let email = accounts
        .iter()
        .find(|a| a.id == account_id)
        .map(|a| a.email.clone())
        .ok_or_else(|| "Account not found".to_string())?;

    let mut sessions = state.imap_sessions.lock().await;

    // Reconnect if session doesn't exist
    if !sessions.contains_key(&account_id) {
        let session = client::connect(&email, &access_token)
            .await
            .map_err(|e| e.to_string())?;
        sessions.insert(account_id.clone(), session);
    }

    let session = sessions.get_mut(&account_id).unwrap();

    sync::list_folders(session)
        .await
        .map_err(|e| e.to_string())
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
