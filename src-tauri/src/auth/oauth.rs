use anyhow::{anyhow, Result};
use axum::{extract::Query, routing::get, Router};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand::Rng;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tokio::{net::TcpListener, sync::Mutex};
use url::Url;

use super::keyring::StoredTokens;

// ── Azure AD constants ────────────────────────────────────────────────────────

// Replace this with your Azure AD Application (client) ID after registering
pub const AZURE_CLIENT_ID: &str = "YOUR_AZURE_CLIENT_ID_HERE";

const AUTH_ENDPOINT: &str =
    "https://login.microsoftonline.com/common/oauth2/v2.0/authorize";
const TOKEN_ENDPOINT: &str =
    "https://login.microsoftonline.com/common/oauth2/v2.0/token";
const SCOPES: &str =
    "offline_access https://outlook.office.com/IMAP.AccessAsUser.All https://graph.microsoft.com/User.Read";

// ── PKCE ──────────────────────────────────────────────────────────────────────

pub struct PkceChallenge {
    pub verifier: String,
    pub challenge: String,
}

pub fn generate_pkce() -> PkceChallenge {
    let bytes: Vec<u8> = (0..32).map(|_| rand::thread_rng().gen()).collect();
    let verifier = URL_SAFE_NO_PAD.encode(&bytes);
    let hash = Sha256::digest(verifier.as_bytes());
    let challenge = URL_SAFE_NO_PAD.encode(hash);
    PkceChallenge { verifier, challenge }
}

// ── Authorization URL ─────────────────────────────────────────────────────────

pub fn build_auth_url(redirect_uri: &str, challenge: &str, state: &str) -> String {
    let mut url = Url::parse(AUTH_ENDPOINT).unwrap();
    url.query_pairs_mut()
        .append_pair("client_id", AZURE_CLIENT_ID)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("scope", SCOPES)
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", state);
    url.to_string()
}

// ── Callback server ───────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

/// Binds to a random local port, returns (port, oneshot receiver for the auth code).
pub async fn start_callback_server(
    expected_state: String,
) -> Result<(u16, tokio::sync::oneshot::Receiver<Result<String>>)> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();

    let (tx, rx) = tokio::sync::oneshot::channel::<Result<String>>();
    let tx = Arc::new(Mutex::new(Some(tx)));

    let router = Router::new().route(
        "/callback",
        get(move |Query(params): Query<CallbackQuery>| {
            let tx = tx.clone();
            let expected = expected_state.clone();
            async move {
                let result = if let Some(err) = params.error {
                    Err(anyhow!(
                        "{}: {}",
                        err,
                        params.error_description.unwrap_or_default()
                    ))
                } else if params.state.as_deref() != Some(&expected) {
                    Err(anyhow!("OAuth state mismatch — possible CSRF"))
                } else if let Some(code) = params.code {
                    Ok(code)
                } else {
                    Err(anyhow!("No code in callback"))
                };

                if let Some(sender) = tx.lock().await.take() {
                    let _ = sender.send(result);
                }

                axum::response::Html(
                    "<html><body style='font-family:system-ui;padding:40px;background:#1a1c1e;color:#e8e3dc'>\
                    <h2 style='color:#c8a882'>Tokushi</h2>\
                    <p>Authentication successful. You can close this tab.</p>\
                    </body></html>",
                )
            }
        }),
    );

    // Server lives until the callback fires (max 5 minutes)
    tokio::spawn(async move {
        axum::serve(listener, router)
            .with_graceful_shutdown(async {
                tokio::time::sleep(std::time::Duration::from_secs(300)).await;
            })
            .await
            .ok();
    });

    Ok((port, rx))
}

// ── Token exchange ────────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: u64,
}

pub async fn exchange_code(
    code: &str,
    redirect_uri: &str,
    code_verifier: &str,
) -> Result<StoredTokens> {
    let client = reqwest::Client::new();
    let params = [
        ("client_id", AZURE_CLIENT_ID),
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", redirect_uri),
        ("code_verifier", code_verifier),
        ("scope", SCOPES),
    ];

    let resp = client
        .post(TOKEN_ENDPOINT)
        .form(&params)
        .send()
        .await?
        .error_for_status()?
        .json::<TokenResponse>()
        .await?;

    let expires_at = chrono::Utc::now().timestamp() + resp.expires_in as i64;

    Ok(StoredTokens {
        access_token: resp.access_token,
        refresh_token: resp
            .refresh_token
            .ok_or_else(|| anyhow!("No refresh token in response"))?,
        expires_at,
    })
}

// ── Token refresh ─────────────────────────────────────────────────────────────

pub async fn refresh_if_needed(account_id: &str) -> Result<String> {
    let tokens = super::keyring::get_tokens(account_id)?;

    // Refresh 60s before expiry
    if chrono::Utc::now().timestamp() < tokens.expires_at - 60 {
        return Ok(tokens.access_token);
    }

    let client = reqwest::Client::new();
    let params = [
        ("client_id", AZURE_CLIENT_ID),
        ("grant_type", "refresh_token"),
        ("refresh_token", tokens.refresh_token.as_str()),
        ("scope", SCOPES),
    ];

    let resp = client
        .post(TOKEN_ENDPOINT)
        .form(&params)
        .send()
        .await?
        .error_for_status()?
        .json::<TokenResponse>()
        .await?;

    let new_tokens = StoredTokens {
        access_token: resp.access_token.clone(),
        refresh_token: resp.refresh_token.unwrap_or(tokens.refresh_token),
        expires_at: chrono::Utc::now().timestamp() + resp.expires_in as i64,
    };

    super::keyring::store_tokens(account_id, &new_tokens)?;
    Ok(resp.access_token)
}

// ── Microsoft Graph — user info ───────────────────────────────────────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MeResponse {
    mail: Option<String>,
    user_principal_name: String,
    display_name: String,
}

pub async fn get_user_info(access_token: &str) -> Result<(String, String)> {
    let resp = reqwest::Client::new()
        .get("https://graph.microsoft.com/v1.0/me")
        .bearer_auth(access_token)
        .send()
        .await?
        .error_for_status()?
        .json::<MeResponse>()
        .await?;

    let email = resp.mail.unwrap_or(resp.user_principal_name);
    Ok((email, resp.display_name))
}
