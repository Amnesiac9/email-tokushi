use anyhow::{anyhow, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand::Rng;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use url::Url;

use super::keyring::StoredTokens;

// ── Azure AD constants ────────────────────────────────────────────────────────

pub const AZURE_CLIENT_ID: &str = "363a731e-d276-427b-827f-27cf3bb3fa71";
pub const REDIRECT_URI: &str = "tokushi://auth";

const AUTH_ENDPOINT: &str =
    "https://login.microsoftonline.com/common/oauth2/v2.0/authorize";
const TOKEN_ENDPOINT: &str =
    "https://login.microsoftonline.com/common/oauth2/v2.0/token";

// OIDC scopes (openid/profile/email) are resource-agnostic and combine with a
// single resource scope without triggering the "multiple resources" error.
// SMTP.Send is required separately from IMAP.AccessAsUser.All for SMTP OAuth2.
const SCOPES: &str =
    "offline_access openid profile email https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send";

// Graph scopes included in the auth URL so the user consents to them during
// initial sign-in.  The actual Graph access token is fetched separately from
// the stored refresh token because Microsoft issues per-resource tokens.
// NOTE: These are listed here for documentation — they are added to the auth
// URL's scope param, but the code token exchange still uses SCOPES above.
const GRAPH_SCOPES: &str =
    "offline_access https://graph.microsoft.com/Mail.ReadWrite";

// ── Pending OAuth state ───────────────────────────────────────────────────────

pub struct OAuthPending {
    pub expected_state: String,
    pub pkce_verifier: String,
    pub tx: tokio::sync::oneshot::Sender<anyhow::Result<String>>,
}

/// Pending state for an interactive Graph consent re-authorization flow.
/// Used when an existing account's refresh token lacks Graph/Mail consent.
pub struct GraphConsentPending {
    pub account_id: String,
    pub expected_state: String,
    pub pkce_verifier: String,
    pub tx: tokio::sync::oneshot::Sender<anyhow::Result<String>>,
}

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

pub fn build_auth_url(challenge: &str, state: &str) -> String {
    // Include Graph scopes alongside Outlook scopes so the user consents to both
    // in a single auth screen.  The code exchange only mints an IMAP token, but
    // the same refresh token can later be used to obtain a Graph token.
    let combined_scopes = format!("{} {}", SCOPES, GRAPH_SCOPES);

    let mut url = Url::parse(AUTH_ENDPOINT).unwrap();
    url.query_pairs_mut()
        .append_pair("client_id", AZURE_CLIENT_ID)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", REDIRECT_URI)
        .append_pair("scope", &combined_scopes)
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", state);
    url.to_string()
}

/// Authorization URL for an existing account re-consenting to Graph scopes.
///
/// Uses `prompt=consent` to force the consent screen even when the user is
/// already signed in, and `login_hint` to skip the account-picker step.
/// The returned code must be exchanged with `exchange_code` to obtain a new
/// refresh token that carries both IMAP and Graph consent.
pub fn build_graph_consent_url(challenge: &str, state: &str, login_hint: &str) -> String {
    let combined_scopes = format!("{} {}", SCOPES, GRAPH_SCOPES);
    let mut url = Url::parse(AUTH_ENDPOINT).unwrap();
    url.query_pairs_mut()
        .append_pair("client_id", AZURE_CLIENT_ID)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", REDIRECT_URI)
        .append_pair("scope", &combined_scopes)
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", state)
        .append_pair("login_hint", login_hint)
        .append_pair("prompt", "consent");
    url.to_string()
}

// ── Token exchange ────────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: u64,
    id_token: Option<String>,
}

/// Exchanges an auth code for tokens and decodes user info from the id_token.
/// Returns (StoredTokens, email, display_name).
pub async fn exchange_code(
    code: &str,
    code_verifier: &str,
) -> Result<(StoredTokens, String, String)> {
    let client = reqwest::Client::new();
    let params = [
        ("client_id", AZURE_CLIENT_ID),
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", REDIRECT_URI),
        ("code_verifier", code_verifier),
        ("scope", SCOPES),
    ];

    let raw = client
        .post(TOKEN_ENDPOINT)
        .form(&params)
        .send()
        .await?;

    let status = raw.status();
    let body = raw.text().await?;
    if !status.is_success() {
        return Err(anyhow!("Token exchange {}: {}", status, body));
    }
    let resp: TokenResponse = serde_json::from_str(&body)
        .map_err(|e| anyhow!("Token parse error: {} — body: {}", e, body))?;

    let expires_at = chrono::Utc::now().timestamp() + resp.expires_in as i64;

    let tokens = StoredTokens {
        access_token: resp.access_token,
        refresh_token: resp
            .refresh_token
            .ok_or_else(|| anyhow!("No refresh token in response"))?,
        expires_at,
        graph_access_token: None,
        graph_expires_at:   None,
    };

    let (email, display_name) = resp
        .id_token
        .as_deref()
        .and_then(|t| parse_id_token(t).ok())
        .unwrap_or_else(|| ("unknown".to_string(), "Unknown".to_string()));

    Ok((tokens, email, display_name))
}

/// Decodes the JWT payload (no signature verification needed — we just got it
/// directly from Microsoft's token endpoint over TLS).
fn parse_id_token(token: &str) -> Result<(String, String)> {
    let payload = token
        .split('.')
        .nth(1)
        .ok_or_else(|| anyhow!("invalid id_token format"))?;

    let decoded = URL_SAFE_NO_PAD
        .decode(payload)
        .map_err(|e| anyhow!("id_token base64 decode: {}", e))?;

    let claims: serde_json::Value = serde_json::from_slice(&decoded)
        .map_err(|e| anyhow!("id_token JSON parse: {}", e))?;

    let email = claims["email"]
        .as_str()
        .or_else(|| claims["preferred_username"].as_str())
        .unwrap_or("")
        .to_string();

    let name = claims["name"].as_str().unwrap_or("").to_string();

    Ok((email, name))
}

// ── Token refresh ─────────────────────────────────────────────────────────────

pub async fn refresh_if_needed(account_id: &str) -> Result<String> {
    let tokens = super::keyring::get_tokens(account_id).await?;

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
        access_token:       resp.access_token.clone(),
        refresh_token:      resp.refresh_token.unwrap_or(tokens.refresh_token),
        expires_at:         chrono::Utc::now().timestamp() + resp.expires_in as i64,
        // Preserve any cached Graph token across IMAP token refreshes.
        graph_access_token: tokens.graph_access_token,
        graph_expires_at:   tokens.graph_expires_at,
    };

    super::keyring::store_tokens(account_id, &new_tokens).await?;
    Ok(resp.access_token)
}

// ── Graph API token ───────────────────────────────────────────────────────────

/// Return a valid Microsoft Graph access token for `account_id`.
///
/// Uses the cached Graph token if it has not expired; otherwise refreshes it
/// using the stored IMAP refresh token (both are issued under the same tenant
/// so the refresh token is usable for any resource the user has consented to).
///
/// Returns `None` (instead of an error) when the user has not yet consented to
/// Graph scopes — this happens for accounts added before the Graph scope was
/// included in the auth URL.  In that case, callers should skip the Graph call
/// and degrade gracefully.
pub async fn get_graph_token(account_id: &str) -> Result<Option<String>> {
    let tokens = super::keyring::get_tokens(account_id).await?;

    // Return cached token if still valid
    if let (Some(gat), Some(gea)) = (&tokens.graph_access_token, tokens.graph_expires_at) {
        if chrono::Utc::now().timestamp() < gea - 60 {
            return Ok(Some(gat.clone()));
        }
    }

    // Exchange the refresh token for a Graph-scoped access token.
    let client = reqwest::Client::new();
    let params = [
        ("client_id",      AZURE_CLIENT_ID),
        ("grant_type",     "refresh_token"),
        ("refresh_token",  tokens.refresh_token.as_str()),
        ("scope",          GRAPH_SCOPES),
    ];

    let raw = client
        .post(TOKEN_ENDPOINT)
        .form(&params)
        .send()
        .await?;

    let status = raw.status();
    let body   = raw.text().await?;

    if !status.is_success() {
        // 400/403 usually means the user hasn't consented to Graph scopes yet.
        // Treat as "not available" rather than a hard error.
        eprintln!(
            "[get_graph_token] could not obtain Graph token for {}: {} — {}",
            account_id, status, body
        );
        return Ok(None);
    }

    let resp: TokenResponse = serde_json::from_str(&body)
        .map_err(|e| anyhow!("Graph token parse error: {} — body: {}", e, body))?;

    // Cache the new Graph token alongside the existing IMAP tokens.
    let mut updated = tokens;
    updated.graph_access_token = Some(resp.access_token.clone());
    updated.graph_expires_at   = Some(chrono::Utc::now().timestamp() + resp.expires_in as i64);
    // Refresh tokens rotate — keep the newest one.
    if let Some(new_rt) = resp.refresh_token {
        updated.refresh_token = new_rt;
    }
    super::keyring::store_tokens(account_id, &updated).await?;

    Ok(Some(resp.access_token))
}
