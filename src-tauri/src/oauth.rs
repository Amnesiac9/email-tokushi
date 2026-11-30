//! Browser-based Microsoft sign-in.  The browser normally returns to a
//! one-shot local web server (`http://localhost:<port>`, see `loopback`),
//! which ends the tab on a "you can close this tab" page.  If that server
//! can't start, it redirects to `tokushi://auth?code=...&state=...` instead;
//! the OS hands that URL to the app (deep link), and we match it to the
//! waiting flow by `state`.

use std::collections::HashMap;
use std::time::Duration;

use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::{oneshot, Mutex};
use tokushi_auth::{microsoft, pkce};
use tokushi_core::account::{preset_config, Account, ProviderKind, ServerConfig, SyncLookback};
use tokushi_core::secrets::tokens_key;
use tokushi_core::{ApiError, ErrorKind};

use crate::loopback::Loopback;
use crate::AppState;

const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);

type CodeResult = Result<String, String>;

/// Sign-in flows waiting for their browser redirect, keyed by `state`.
#[derive(Default)]
pub struct PendingFlows(Mutex<HashMap<String, oneshot::Sender<CodeResult>>>);

/// A finished browser sign-in: the code, the PKCE verifier and the
/// redirect URI the code was issued for (the token exchange must repeat it).
struct Authorized {
    code:         String,
    verifier:     String,
    redirect_uri: String,
}

/// Open the browser and wait for the authorization code.
async fn authorize(
    app: &AppHandle,
    login_hint: Option<&str>,
    prompt: microsoft::Prompt,
    access: microsoft::Access,
) -> Result<Authorized, ApiError> {
    let pkce = pkce::generate();
    let nonce = pkce::state("ms:");
    let open = |url: &str| {
        app.opener()
            .open_url(url, None::<&str>)
            .map_err(|e| ApiError::new(ErrorKind::Other, format!("Couldn't open the browser: {e}")))
    };
    let timed_out = |_| ApiError::new(ErrorKind::Auth, "Sign-in timed out after 5 minutes");

    let (code, redirect_uri) = match Loopback::bind().await {
        Ok(server) => {
            let redirect_uri = server.redirect_uri();
            open(&microsoft::authorize_url(&pkce.challenge, &nonce, &redirect_uri, login_hint, prompt, access))?;
            let result = tokio::time::timeout(SIGN_IN_TIMEOUT, server.wait(&nonce)).await.map_err(timed_out)?;
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.set_focus();
            }
            (result.map_err(|e| ApiError::new(ErrorKind::Auth, e))?, redirect_uri)
        }
        Err(e) => {
            tracing::warn!(error = %e, "local sign-in server unavailable; using the tokushi:// redirect");
            let state = app.state::<AppState>();
            let (tx, rx) = oneshot::channel();
            state.flows.0.lock().await.insert(nonce.clone(), tx);
            let url = microsoft::authorize_url(&pkce.challenge, &nonce, microsoft::REDIRECT_URI, login_hint, prompt, access);
            if let Err(e) = open(&url) {
                state.flows.0.lock().await.remove(&nonce);
                return Err(e);
            }
            let result = tokio::time::timeout(SIGN_IN_TIMEOUT, rx).await;
            state.flows.0.lock().await.remove(&nonce);
            let code = result
                .map_err(timed_out)?
                .map_err(|_| ApiError::new(ErrorKind::Auth, "Sign-in was cancelled"))?
                .map_err(|e| ApiError::new(ErrorKind::Auth, e))?;
            (code, microsoft::REDIRECT_URI.to_string())
        }
    };
    Ok(Authorized { code, verifier: pkce.verifier, redirect_uri })
}

/// Add a Microsoft account via browser sign-in.
pub async fn add_microsoft_account(
    app: &AppHandle,
    lookback: SyncLookback,
    use_mail: bool,
    use_calendar: bool,
) -> Result<Account, ApiError> {
    // An account used only for its calendar asks only for calendar access.
    let access = microsoft::Access::for_account(use_mail);
    let auth = authorize(app, None, microsoft::Prompt::SelectAccount, access).await?;
    let (tokens, email, display_name) = microsoft::exchange_code(&auth.code, &auth.verifier, &auth.redirect_uri, access).await?;

    let state = app.state::<AppState>();
    let account = Account {
        id: uuid::Uuid::new_v4().to_string(),
        config: ServerConfig { username: email.clone(), ..preset_config(ProviderKind::Outlook) },
        email,
        display_name,
        provider: ProviderKind::Outlook,
        label: None,
        use_mail,
        use_calendar,
    };
    microsoft::store_tokens(&**state.service.secrets(), &account.id, &tokens).await?;
    match state.service.add_account(account.clone(), lookback).await {
        Ok(a) => Ok(a),
        Err(e) => {
            let _ = state.service.secrets().delete(&tokens_key(&account.id)).await;
            Err(e)
        }
    }
}

/// Sign in again to an existing Microsoft account (expired session or new scopes).
pub async fn reauthorize_microsoft(app: &AppHandle, account_id: &str) -> Result<(), ApiError> {
    let state = app.state::<AppState>();
    let account = state
        .service
        .accounts()
        .await?
        .into_iter()
        .find(|a| a.id == account_id)
        .ok_or_else(|| ApiError::not_found("Account not found"))?;

    let access = microsoft::Access::for_account(account.use_mail);
    let auth = authorize(app, Some(&account.email), microsoft::Prompt::Consent, access).await?;
    let (tokens, email, _) = microsoft::exchange_code(&auth.code, &auth.verifier, &auth.redirect_uri, access).await?;
    if !email.eq_ignore_ascii_case(&account.email) {
        return Err(ApiError::invalid(format!(
            "You signed in as {email}, but this account is {}",
            account.email
        )));
    }
    microsoft::store_tokens(&**state.service.secrets(), account_id, &tokens).await?;
    state.service.restart_account(account_id).await
}

/// Route a `tokushi://auth?...` deep link to the flow waiting for it.
pub fn handle_deep_link(app: &AppHandle, url: &str) {
    let Ok(parsed) = url::Url::parse(url) else {
        tracing::warn!("ignoring malformed deep link");
        return;
    };
    if parsed.scheme() != "tokushi" {
        return;
    }
    let params: HashMap<String, String> = parsed.query_pairs().into_owned().collect();
    let Some(nonce) = params.get("state").cloned() else {
        tracing::warn!("deep link without state");
        return;
    };
    let result: CodeResult = match (params.get("code"), params.get("error")) {
        (_, Some(err)) => Err(format!("{err}: {}", params.get("error_description").map_or("", String::as_str))),
        (Some(code), None) => Ok(code.clone()),
        (None, None) => Err("The sign-in response had no code".into()),
    };

    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let waiter = state.flows.0.lock().await.remove(&nonce);
        match waiter {
            Some(tx) => {
                let _ = tx.send(result);
            }
            // Unknown state: stale tab, or a forged redirect (CSRF) — ignore.
            None => tracing::warn!("deep link for an unknown or expired sign-in"),
        }
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.set_focus();
        }
    });
}
