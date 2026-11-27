//! Microsoft identity platform (Outlook.com / Microsoft 365): authorization
//! code + PKCE via the system browser, token refresh, and Graph tokens.

use std::sync::Arc;

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use tokushi_core::provider::{Credential, CredentialSource};
use tokushi_core::secrets::{tokens_key, SecretStore};
use tokushi_core::MailError;
use url::Url;

/// Public client id of the Tokushi Azure app registration.
pub const CLIENT_ID: &str = "363a731e-d276-427b-827f-27cf3bb3fa71";
pub const REDIRECT_URI: &str = "tokushi://auth";

const AUTH_ENDPOINT:  &str = "https://login.microsoftonline.com/common/oauth2/v2.0/authorize";
const TOKEN_ENDPOINT: &str = "https://login.microsoftonline.com/common/oauth2/v2.0/token";

/// IMAP + SMTP access (Outlook resource).  OIDC scopes give us the id_token.
const MAIL_SCOPES: &str =
    "offline_access openid profile email https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send";

/// Graph access.  Consented at sign-in; tokens are minted separately because
/// Microsoft issues one access token per resource.
const GRAPH_SCOPES: &str = "offline_access https://graph.microsoft.com/Mail.ReadWrite";

/// Tokens as stored in the keyring (JSON).  Field names are kept compatible
/// with what earlier versions wrote.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct StoredTokens {
    pub access_token:  String,
    pub refresh_token: String,
    pub expires_at:    i64,
    #[serde(default)]
    pub graph_access_token: Option<String>,
    #[serde(default)]
    pub graph_expires_at:   Option<i64>,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token:  String,
    refresh_token: Option<String>,
    expires_in:    u64,
    id_token:      Option<String>,
}

#[derive(Deserialize)]
struct TokenError {
    error: String,
    #[serde(default)]
    error_description: String,
}

/// Browser URL for sign-in.  `login_hint` + `force_consent` re-authorise an
/// existing account (e.g. to grant newly added scopes).
pub fn authorize_url(challenge: &str, state: &str, login_hint: Option<&str>, force_consent: bool) -> String {
    let mut url = Url::parse(AUTH_ENDPOINT).expect("valid endpoint");
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("client_id", CLIENT_ID)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", REDIRECT_URI)
            .append_pair("scope", &format!("{MAIL_SCOPES} {GRAPH_SCOPES}"))
            .append_pair("code_challenge", challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", state);
        if let Some(hint) = login_hint {
            q.append_pair("login_hint", hint);
        }
        if force_consent {
            q.append_pair("prompt", "consent");
        }
    }
    url.to_string()
}

async fn token_request(params: &[(&str, &str)]) -> Result<TokenResponse> {
    let resp = reqwest::Client::new()
        .post(TOKEN_ENDPOINT)
        .form(params)
        .send()
        .await
        .map_err(|e| anyhow!(MailError::Network(format!("Can't reach Microsoft sign-in: {e}"))))?;
    let status = resp.status();
    let body = resp.text().await?;
    if status.is_success() {
        return serde_json::from_str(&body).context("parsing token response");
    }
    match serde_json::from_str::<TokenError>(&body) {
        Ok(err) if matches!(err.error.as_str(), "invalid_grant" | "interaction_required" | "consent_required") => {
            Err(anyhow!(MailError::Auth(format!(
                "Microsoft sign-in has expired; please sign in again. ({})",
                err.error_description.lines().next().unwrap_or(&err.error)
            ))))
        }
        Ok(err) => Err(anyhow!("token request failed: {} {}", err.error, err.error_description)),
        Err(_) => Err(anyhow!("token request failed: {status} {body}")),
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Exchange an authorization code.  Returns the tokens plus the signed-in
/// user's (email, display name) from the id_token.
pub async fn exchange_code(code: &str, verifier: &str) -> Result<(StoredTokens, String, String)> {
    let resp = token_request(&[
        ("client_id", CLIENT_ID),
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", REDIRECT_URI),
        ("code_verifier", verifier),
        ("scope", MAIL_SCOPES),
    ])
    .await?;
    let tokens = StoredTokens {
        access_token:  resp.access_token,
        refresh_token: resp.refresh_token.ok_or_else(|| anyhow!("no refresh token in response"))?,
        expires_at:    now() + resp.expires_in as i64,
        graph_access_token: None,
        graph_expires_at:   None,
    };
    let (email, name) = resp
        .id_token
        .as_deref()
        .and_then(|t| parse_id_token(t).ok())
        .ok_or_else(|| anyhow!("sign-in didn't return the account's email address"))?;
    Ok((tokens, email, name))
}

/// (email, display name) from an id_token.  No signature check: the token
/// came straight from Microsoft's token endpoint over TLS.
fn parse_id_token(token: &str) -> Result<(String, String)> {
    let payload = token.split('.').nth(1).ok_or_else(|| anyhow!("malformed id_token"))?;
    let claims: serde_json::Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload)?)?;
    let email = claims["email"]
        .as_str()
        .or_else(|| claims["preferred_username"].as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("id_token has no email"))?
        .to_string();
    let name = claims["name"].as_str().unwrap_or(&email).to_string();
    Ok((email, name))
}

pub async fn store_tokens(secrets: &dyn SecretStore, account_id: &str, tokens: &StoredTokens) -> Result<()> {
    secrets.set(&tokens_key(account_id), &serde_json::to_string(tokens)?).await
}

async fn load_tokens(secrets: &dyn SecretStore, account_id: &str) -> Result<StoredTokens> {
    let raw = secrets
        .get(&tokens_key(account_id))
        .await?
        .ok_or_else(|| anyhow!(MailError::Auth("Not signed in to Microsoft; please sign in again.".into())))?;
    Ok(serde_json::from_str(&raw)?)
}

/// Access tokens for one Microsoft account, refreshed on demand.
pub struct MicrosoftCredentials {
    account_id: String,
    secrets:    Arc<dyn SecretStore>,
    /// Serialises refreshes so concurrent connections don't race the rotating refresh token.
    refresh:    Mutex<()>,
}

impl MicrosoftCredentials {
    pub fn new(account_id: &str, secrets: Arc<dyn SecretStore>) -> Self {
        Self { account_id: account_id.to_string(), secrets, refresh: Mutex::new(()) }
    }

    /// IMAP/SMTP access token.
    pub async fn mail_token(&self) -> Result<String> {
        let _guard = self.refresh.lock().await;
        let tokens = load_tokens(&*self.secrets, &self.account_id).await?;
        if now() < tokens.expires_at - 60 {
            return Ok(tokens.access_token);
        }
        let resp = token_request(&[
            ("client_id", CLIENT_ID),
            ("grant_type", "refresh_token"),
            ("refresh_token", &tokens.refresh_token),
            ("scope", MAIL_SCOPES),
        ])
        .await?;
        let updated = StoredTokens {
            access_token:  resp.access_token.clone(),
            refresh_token: resp.refresh_token.unwrap_or(tokens.refresh_token),
            expires_at:    now() + resp.expires_in as i64,
            ..tokens
        };
        store_tokens(&*self.secrets, &self.account_id, &updated).await?;
        Ok(resp.access_token)
    }

    /// Microsoft Graph access token, or `None` if the account hasn't consented
    /// to Graph scopes (accounts added before Graph was requested).
    pub async fn graph_token(&self) -> Result<Option<String>> {
        let _guard = self.refresh.lock().await;
        let tokens = load_tokens(&*self.secrets, &self.account_id).await?;
        if let (Some(t), Some(exp)) = (&tokens.graph_access_token, tokens.graph_expires_at) {
            if now() < exp - 60 {
                return Ok(Some(t.clone()));
            }
        }
        let resp = match token_request(&[
            ("client_id", CLIENT_ID),
            ("grant_type", "refresh_token"),
            ("refresh_token", &tokens.refresh_token),
            ("scope", GRAPH_SCOPES),
        ])
        .await
        {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(error = %format!("{e:#}"), "no Graph token (re-authenticate to grant Graph access)");
                return Ok(None);
            }
        };
        let updated = StoredTokens {
            graph_access_token: Some(resp.access_token.clone()),
            graph_expires_at:   Some(now() + resp.expires_in as i64),
            refresh_token:      resp.refresh_token.unwrap_or_else(|| tokens.refresh_token.clone()),
            ..tokens
        };
        store_tokens(&*self.secrets, &self.account_id, &updated).await?;
        Ok(Some(resp.access_token))
    }
}

#[async_trait]
impl CredentialSource for MicrosoftCredentials {
    async fn credential(&self) -> Result<Credential> {
        Ok(Credential::OAuth2 { access_token: self.mail_token().await? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokushi_core::secrets::MemorySecrets;

    #[test]
    fn id_token_claims() {
        let payload = URL_SAFE_NO_PAD.encode(r#"{"preferred_username":"me@corp.com","name":"Me"}"#);
        assert_eq!(
            parse_id_token(&format!("h.{payload}.s")).unwrap(),
            ("me@corp.com".to_string(), "Me".to_string())
        );
    }

    #[test]
    fn authorize_url_has_pkce_and_hint() {
        let url = authorize_url("chal", "st", Some("me@corp.com"), true);
        assert!(url.contains("code_challenge=chal") && url.contains("state=st"));
        assert!(url.contains("login_hint=me%40corp.com") && url.contains("prompt=consent"));
    }

    #[tokio::test]
    async fn unexpired_token_is_used_without_network() {
        let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecrets::default());
        let tokens = StoredTokens {
            access_token: "at".into(),
            refresh_token: "rt".into(),
            expires_at: now() + 3600,
            graph_access_token: None,
            graph_expires_at: None,
        };
        store_tokens(&*secrets, "acc", &tokens).await.unwrap();
        let creds = MicrosoftCredentials::new("acc", secrets);
        assert_eq!(creds.mail_token().await.unwrap(), "at");
    }

    #[tokio::test]
    async fn missing_tokens_is_an_auth_error() {
        let creds = MicrosoftCredentials::new("nobody", Arc::new(MemorySecrets::default()));
        let e = creds.mail_token().await.unwrap_err();
        assert_eq!(tokushi_core::error::mail_error_kind(&e), Some(tokushi_core::ErrorKind::Auth));
    }
}
