use tauri::State;

use crate::{
    state::AppState,
    sync::{
        settings::{upsert_sync_settings, SyncLookback, SyncMode, SyncSettings, get_sync_settings},
        status::SyncStatus,
    },
};

#[tauri::command]
pub async fn get_sync_settings_cmd(
    state: State<'_, AppState>,
    account_id: String,
) -> Result<SyncSettings, String> {
    get_sync_settings(&state.db, &account_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn update_sync_settings(
    state: State<'_, AppState>,
    account_id: String,
    lookback: String,
    mode: String,
) -> Result<(), String> {
    let settings = SyncSettings {
        account_id:    account_id.clone(),
        sync_lookback: SyncLookback::from_str(&lookback),
        sync_mode:     SyncMode::from_str(&mode),
    };

    upsert_sync_settings(&state.db, &settings)
        .await
        .map_err(|e| e.to_string())?;

    state.sync_manager.start_account(&account_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn trigger_sync(
    state: State<'_, AppState>,
    account_id: String,
) -> Result<(), String> {
    state.sync_manager.trigger_sync(&account_id).await;
    Ok(())
}

#[tauri::command]
pub async fn get_sync_status(
    state: State<'_, AppState>,
    account_id: String,
) -> Result<SyncStatus, String> {
    Ok(state.sync_manager.get_status(&account_id).await)
}
