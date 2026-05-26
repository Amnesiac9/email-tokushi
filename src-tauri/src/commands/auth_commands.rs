use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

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

    let (tx, rx) = tokio::sync::oneshot::channel::<anyhow::Result<String>>();

    {
        let mut pending = state.pending_oauth.lock().await;
        *pending = Some(oauth::OAuthPending {
            expected_state: state_nonce.clone(),
            pkce_verifier: pkce.verifier.clone(),
            tx,
        });
    }

    let auth_url = oauth::build_auth_url(&pkce.challenge, &state_nonce);
    app.opener().open_url(&auth_url, None::<&str>).map_err(|e| e.to_string())?;

    // Wait for deep-link callback (5 minute timeout)
    let code = tokio::time::timeout(
        std::time::Duration::from_secs(300),
        rx,
    )
    .await
    .map_err(|_| "OAuth timed out after 5 minutes".to_string())?
    .map_err(|_| "Callback channel closed".to_string())?
    .map_err(|e| e.to_string())?;

    let (tokens, email, display_name) = oauth::exchange_code(&code, &pkce.verifier)
        .await
        .map_err(|e| format!("Token exchange failed: {}", e))?;

    let account_id = uuid::Uuid::new_v4().to_string();

    keyring::store_tokens(&account_id, &tokens).await.map_err(|e| e.to_string())?;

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
    keyring::delete_tokens(&account_id).await.ok();
    queries::delete_account(&state.db, &account_id)
        .await
        .map_err(|e| e.to_string())
}
