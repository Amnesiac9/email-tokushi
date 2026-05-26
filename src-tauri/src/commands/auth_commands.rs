use tauri::{AppHandle, State};
use tauri_plugin_shell::ShellExt;

use crate::{
    auth::{keyring, oauth},
    db::queries,
    state::AppState,
    types::Account,
};

#[tauri::command]
pub async fn start_oauth(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Account, String> {
    let pkce = oauth::generate_pkce();
    let state_nonce: String = (0..16)
        .map(|_| char::from(rand::random::<u8>() % 26 + b'a'))
        .collect();

    let (port, rx) = oauth::start_callback_server(state_nonce.clone())
        .await
        .map_err(|e| e.to_string())?;

    let redirect_uri = format!("http://localhost:{}/callback", port);
    let auth_url = oauth::build_auth_url(&redirect_uri, &pkce.challenge, &state_nonce);

    app.shell().open(&auth_url, None).map_err(|e| e.to_string())?;

    // Wait for callback (5 minute timeout)
    let code = tokio::time::timeout(
        std::time::Duration::from_secs(300),
        rx,
    )
    .await
    .map_err(|_| "OAuth timed out after 5 minutes".to_string())?
    .map_err(|_| "Callback channel closed".to_string())?
    .map_err(|e| e.to_string())?;

    let tokens = oauth::exchange_code(&code, &redirect_uri, &pkce.verifier)
        .await
        .map_err(|e| format!("Token exchange failed: {}", e))?;

    let (email, display_name) = oauth::get_user_info(&tokens.access_token)
        .await
        .map_err(|e| format!("Failed to get user info: {}", e))?;

    let account_id = uuid::Uuid::new_v4().to_string();

    keyring::store_tokens(&account_id, &tokens).map_err(|e| e.to_string())?;

    let account = Account {
        id: account_id,
        email,
        display_name,
    };

    queries::upsert_account(&state.db, &account)
        .await
        .map_err(|e| e.to_string())?;

    Ok(account)
}

#[tauri::command]
pub async fn list_accounts(state: State<'_, AppState>) -> Result<Vec<Account>, String> {
    queries::get_accounts(&state.db)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn remove_account(
    state: State<'_, AppState>,
    account_id: String,
) -> Result<(), String> {
    keyring::delete_tokens(&account_id).ok(); // best-effort
    queries::delete_account(&state.db, &account_id)
        .await
        .map_err(|e| e.to_string())
}
