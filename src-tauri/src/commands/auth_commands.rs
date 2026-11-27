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

    // Start background sync for the new account
    if let Err(e) = state.sync_manager.start_account(&account.id).await {
        eprintln!("[sync] failed to start new account {}: {}", account.id, e);
    }

    Ok(account)
}

#[tauri::command]
pub async fn list_accounts(state: State<'_, AppState>) -> Result<Vec<Account>, String> {
    queries::get_accounts(&state.db)
        .await
        .map_err(|e| e.to_string())
}

/// Re-run the OAuth consent flow for an existing account to grant Graph scopes.
///
/// Opens a browser tab with `prompt=consent` and `login_hint` so the user
/// doesn't have to re-enter credentials.  On success the stored keyring tokens
/// are replaced with a new set that includes Graph/Mail consent, so subsequent
/// calls to `get_graph_token` will succeed without removing/re-adding the account.
#[tauri::command]
pub async fn request_graph_consent(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: String,
) -> Result<(), String> {
    let accounts = queries::get_accounts(&state.db)
        .await
        .map_err(|e| e.to_string())?;
    let email = accounts
        .iter()
        .find(|a| a.id == account_id)
        .map(|a| a.email.clone())
        .ok_or_else(|| "Account not found".to_string())?;

    let pkce = oauth::generate_pkce();
    let nonce: String = (0..16)
        .map(|_| char::from(rand::random::<u8>() % 26 + b'a'))
        .collect();
    // State is prefixed with "graph:" so the deep-link handler routes it to the
    // pending_graph channel instead of the new-account pending_oauth channel.
    let state_str = format!("graph:{}:{}", account_id, nonce);

    let (tx, rx) = tokio::sync::oneshot::channel::<anyhow::Result<String>>();

    {
        let mut pending = state.pending_graph.lock().await;
        *pending = Some(oauth::GraphConsentPending {
            account_id: account_id.clone(),
            expected_state: state_str.clone(),
            pkce_verifier: pkce.verifier.clone(),
            tx,
        });
    }

    let auth_url = oauth::build_graph_consent_url(&pkce.challenge, &state_str, &email);
    app.opener().open_url(&auth_url, None::<&str>).map_err(|e| e.to_string())?;

    // Wait for deep-link callback (5-minute timeout).
    let code = tokio::time::timeout(
        std::time::Duration::from_secs(300),
        rx,
    )
    .await
    .map_err(|_| "Consent timed out after 5 minutes".to_string())?
    .map_err(|_| "Callback channel closed".to_string())?
    .map_err(|e| e.to_string())?;

    // Exchange the code for new tokens.  The returned access token covers the
    // IMAP scopes (as always); crucially the new refresh token now has consent
    // for Graph scopes too, so get_graph_token will work from this point on.
    let (new_tokens, _, _) = oauth::exchange_code(&code, &pkce.verifier)
        .await
        .map_err(|e| format!("Token exchange failed: {}", e))?;

    keyring::store_tokens(&account_id, &new_tokens)
        .await
        .map_err(|e| e.to_string())?;

    eprintln!(
        "[request_graph_consent] Graph consent obtained for account {}",
        account_id
    );
    Ok(())
}

#[tauri::command]
pub async fn remove_account(
    state: State<'_, AppState>,
    account_id: String,
) -> Result<(), String> {
    // Cancel background sync before removing the account from the DB
    state.sync_manager.stop_account(&account_id).await;
    state.imap.evict(&account_id).await;
    keyring::delete_tokens(&account_id).await.ok();
    queries::delete_account(&state.db, &account_id)
        .await
        .map_err(|e| e.to_string())
}
