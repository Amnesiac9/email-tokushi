//! Microsoft identity platform (Outlook.com / Microsoft 365): authorization
//! code + PKCE via the system browser, and Microsoft Graph access tokens.

use std::sync::Arc;

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use tokushi_core::provider::{Credential, CredentialSource};
use tokushi_core::secrets::{tokens_key, SecretStore};
use tokushi_core::error::mail_error_kind;
use tokushi_core::{ErrorKind, MailError};
use url::Url;

/// Public client id of the Tokushi Azure app registration.
pub const CLIENT_ID: &str = "363a731e-d276-427b-827f-27cf3bb3fa71";
/// Deep-link redirect (fallback).  Sign-in normally returns to a local web
/// server at `http://localhost:<port>` (any port matches the registered
/// `http://localhost`), which can show a "you can close this tab" page.
pub const REDIRECT_URI: &str = "tokushi://auth";

const AUTH_ENDPOINT:  &str = "https://login.microsoftonline.com/common/oauth2/v2.0/authorize";
const TOKEN_ENDPOINT: &str = "https://login.microsoftonline.com/common/oauth2/v2.0/token";

/// OIDC scopes: the id_token (email, name) and a refresh token.
const OIDC_SCOPES: &str = "offline_access openid profile email";

/// Graph access requested at sign-in.  MailboxSettings covers the category
/// list (tag names and colours); People.Read suggests people to invite.
const GRAPH_SCOPES: &str = "offline_access https://graph.microsoft.com/Mail.ReadWrite \
    https://graph.microsoft.com/Mail.Send https://graph.microsoft.com/MailboxSettings.ReadWrite \
    https://graph.microsoft.com/Calendars.ReadWrite https://graph.microsoft.com/People.Read";

/// Graph access for an account used only for its calendar: no mail, so an
/// organisation's admin approves just calendar access.
const CALENDAR_SCOPES: &str =
    "offline_access https://graph.microsoft.com/Calendars.ReadWrite https://graph.microsoft.com/People.Read";

/// What a sign-in asks Microsoft for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Mail and calendar.
    Full,
    /// Calendar only (an account whose mail isn't used).
    Calendar,
}

impl Access {
    pub fn for_account(use_mail: bool) -> Self {
        if use_mail { Self::Full } else { Self::Calendar }
    }

    fn scopes(self) -> &'static str {
        match self {
            Self::Full => GRAPH_SCOPES,
            Self::Calendar => CALENDAR_SCOPES,
        }
    }
}

/// Scope sets earlier versions asked for, newest first.  A refresh asking for
/// more than the user consented to is refused, so step down until one works;
/// the missing features then report an auth error until the user signs in
/// again.
const OLDER_GRAPH_SCOPES: [&str; 4] = [
    "offline_access https://graph.microsoft.com/Mail.ReadWrite https://graph.microsoft.com/Mail.Send \
     https://graph.microsoft.com/MailboxSettings.ReadWrite https://graph.microsoft.com/Calendars.ReadWrite",
    "offline_access https://graph.microsoft.com/Mail.ReadWrite https://graph.microsoft.com/Mail.Send \
     https://graph.microsoft.com/MailboxSettings.ReadWrite",
    "offline_access https://graph.microsoft.com/Mail.ReadWrite https://graph.microsoft.com/Mail.Send",
    "offline_access https://graph.microsoft.com/Mail.ReadWrite",
];

/// Tokens as stored in the keyring (JSON).  Older versions also stored an
/// IMAP `access_token` / `expires_at`; unknown fields are ignored.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct StoredTokens {
    pub refresh_token: String,
    #[serde(default)]
    pub graph_access_token: Option<String>,
    #[serde(default)]
    pub graph_expires_at:   Option<i64>,
    /// The Graph scopes signed in with (refreshes ask for the same).  Older
    /// tokens don't say: refreshes then step down through the known sets.
    #[serde(default)]
    pub scopes:             Option<String>,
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

/// How the sign-in page should behave.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prompt {
    /// Adding an account: always show the account picker, so a browser
    /// already signed in to one account can add another.
    SelectAccount,
    /// Signing in again to an account (expired session or new scopes).
    Consent,
}

/// Browser URL for sign-in.  `login_hint` pre-fills the account when signing
/// in again.
pub fn authorize_url(
    challenge: &str,
    state: &str,
    redirect_uri: &str,
    login_hint: Option<&str>,
    prompt: Prompt,
    access: Access,
) -> String {
    let mut url = Url::parse(AUTH_ENDPOINT).expect("valid endpoint");
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("client_id", CLIENT_ID)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("scope", &format!("{OIDC_SCOPES} {}", access.scopes()))
            .append_pair("code_challenge", challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", state)
            .append_pair(
                "prompt",
                match prompt {
                    Prompt::SelectAccount => "select_account",
                    Prompt::Consent => "consent",
                },
            );
        if let Some(hint) = login_hint {
            q.append_pair("login_hint", hint);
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

/// Exchange an authorization code.  `redirect_uri` must be the one the
/// sign-in URL used.  Returns the tokens plus the signed-in user's (email,
/// display name) from the id_token.
pub async fn exchange_code(
    code: &str,
    verifier: &str,
    redirect_uri: &str,
    access: Access,
) -> Result<(StoredTokens, String, String)> {
    let resp = token_request(&[
        ("client_id", CLIENT_ID),
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", redirect_uri),
        ("code_verifier", verifier),
        ("scope", &format!("{OIDC_SCOPES} {}", access.scopes())),
    ])
    .await?;
    let tokens = StoredTokens {
        refresh_token:      resp.refresh_token.ok_or_else(|| anyhow!("no refresh token in response"))?,
        graph_access_token: Some(resp.access_token),
        graph_expires_at:   Some(now() + resp.expires_in as i64),
        scopes:             Some(access.scopes().to_string()),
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

    /// Microsoft Graph access token, refreshed when it's about to expire.
    pub async fn graph_token(&self) -> Result<String> {
        let _guard = self.refresh.lock().await;
        let tokens = load_tokens(&*self.secrets, &self.account_id).await?;
        if let (Some(t), Some(exp)) = (&tokens.graph_access_token, tokens.graph_expires_at) {
            if now() < exp - 60 {
                return Ok(t.clone());
            }
        }
        let first = tokens.scopes.as_deref().unwrap_or(GRAPH_SCOPES);
        let mut result = refresh_grant(&tokens.refresh_token, first).await;
        // Older tokens don't say what was consented to: step down.
        let fallbacks: &[&str] = if tokens.scopes.is_some() { &[] } else { &OLDER_GRAPH_SCOPES };
        for scopes in fallbacks.iter().copied().chain(tokens.scopes.is_none().then_some(CALENDAR_SCOPES)) {
            match &result {
                Err(e) if mail_error_kind(e) == Some(ErrorKind::Auth) => {
                    tracing::debug!(error = %format!("{e:#}"), "Graph scopes refused; trying an older set");
                    result = refresh_grant(&tokens.refresh_token, scopes).await;
                }
                _ => break,
            }
        }
        let resp = result?;
        let updated = StoredTokens {
            graph_access_token: Some(resp.access_token.clone()),
            graph_expires_at:   Some(now() + resp.expires_in as i64),
            refresh_token:      resp.refresh_token.unwrap_or_else(|| tokens.refresh_token.clone()),
            scopes:             tokens.scopes.clone(),
        };
        store_tokens(&*self.secrets, &self.account_id, &updated).await?;
        Ok(resp.access_token)
    }
}

async fn refresh_grant(refresh_token: &str, scope: &str) -> Result<TokenResponse> {
    token_request(&[
        ("client_id", CLIENT_ID),
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
        ("scope", scope),
    ])
    .await
}

#[async_trait]
impl CredentialSource for MicrosoftCredentials {
    async fn credential(&self) -> Result<Credential> {
        Ok(Credential::OAuth2 { access_token: self.graph_token().await? })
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
    fn old_token_json_still_loads() {
        let old = r#"{"access_token":"imap","refresh_token":"rt","expires_at":1,"graph_access_token":null}"#;
        let t: StoredTokens = serde_json::from_str(old).unwrap();
        assert_eq!((t.refresh_token.as_str(), t.graph_access_token), ("rt", None));
    }

    #[test]
    fn authorize_url_has_pkce_and_hint() {
        let url = authorize_url("chal", "st", REDIRECT_URI, Some("me@corp.com"), Prompt::Consent, Access::Full);
        assert!(url.contains("code_challenge=chal") && url.contains("state=st"));
        assert!(url.contains("login_hint=me%40corp.com") && url.contains("prompt=consent"));
        assert!(url.contains("Mail.ReadWrite") && url.contains("Calendars.ReadWrite"));
        let add = authorize_url("chal", "st", "http://localhost:4242", None, Prompt::SelectAccount, Access::Calendar);
        assert!(add.contains("prompt=select_account") && !add.contains("login_hint"));
        assert!(add.contains("redirect_uri=http%3A%2F%2Flocalhost%3A4242"));
        // Calendar only: no mail access asked for.
        assert!(add.contains("Calendars.ReadWrite") && !add.contains("Mail."));
    }

    #[tokio::test]
    async fn unexpired_token_is_used_without_network() {
        let secrets: Arc<dyn SecretStore> = Arc::new(MemorySecrets::default());
        let tokens = StoredTokens {
            refresh_token: "rt".into(),
            graph_access_token: Some("at".into()),
            graph_expires_at: Some(now() + 3600),
            scopes: None,
        };
        store_tokens(&*secrets, "acc", &tokens).await.unwrap();
        let creds = MicrosoftCredentials::new("acc", secrets);
        assert_eq!(creds.graph_token().await.unwrap(), "at");
    }

    #[tokio::test]
    async fn missing_tokens_is_an_auth_error() {
        let creds = MicrosoftCredentials::new("nobody", Arc::new(MemorySecrets::default()));
        let e = creds.graph_token().await.unwrap_err();
        assert_eq!(tokushi_core::error::mail_error_kind(&e), Some(tokushi_core::ErrorKind::Auth));
    }
}
