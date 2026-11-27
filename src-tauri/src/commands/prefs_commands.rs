use std::collections::HashMap;
use tauri::State;

use crate::{db::queries, state::AppState, types::MessageTags};

/// All stored preference documents, keyed by name.
#[tauri::command]
pub async fn get_all_prefs(
    state: State<'_, AppState>,
) -> Result<HashMap<String, serde_json::Value>, String> {
    queries::get_all_prefs(&state.db).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_pref(
    state: State<'_, AppState>,
    key: String,
    value: serde_json::Value,
) -> Result<(), String> {
    queries::set_pref(&state.db, &key, &value).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_message_tags(state: State<'_, AppState>) -> Result<Vec<MessageTags>, String> {
    queries::list_message_tags(&state.db).await.map_err(|e| e.to_string())
}

/// Replace a message's tags (empty list removes them all).
#[tauri::command]
pub async fn set_message_tags(
    state: State<'_, AppState>,
    account_id: String,
    folder: String,
    uid: u32,
    tags: Vec<String>,
) -> Result<(), String> {
    queries::set_message_tags(&state.db, &account_id, &folder, uid, &tags)
        .await
        .map_err(|e| e.to_string())
}
