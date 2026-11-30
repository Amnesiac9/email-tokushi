//! Authenticated Microsoft Graph requests: retries on throttling and maps
//! HTTP failures to [`MailError`] kinds.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::{Semaphore, SemaphorePermit};
use tokushi_core::provider::{Credential, CredentialSource};
use tokushi_core::MailError;

pub const GRAPH: &str = "https://graph.microsoft.com/v1.0";

/// Ask for immutable ids so message ids survive moves between folders.
const PREFER_IMMUTABLE_IDS: &str = r#"IdType="ImmutableId""#;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_RETRIES: u32 = 4;
const MAX_RETRY_WAIT: u64 = 60;
/// Requests one account has in flight at once.  Outlook allows an app 4 per
/// mailbox and refuses more with 429 `ApplicationThrottled`
/// ("MailboxConcurrency"); each request inside a `$batch` counts.
pub const MAX_CONCURRENT: usize = 4;

/// A failed Graph request.  Attached as context to the [`MailError`] that
/// classifies it, so callers can inspect the status (e.g. 410 for an expired
/// delta link) while the UI still sees the error kind.
#[derive(Debug, Clone, thiserror::Error)]
#[error("Microsoft Graph {status} {code}")]
pub struct GraphError {
    pub status: u16,
    pub code:   String,
}

impl GraphError {
    pub fn of(e: &anyhow::Error) -> Option<&GraphError> {
        e.downcast_ref::<GraphError>()
    }
}

/// Build the error for a non-success response body.
pub fn response_error(status: u16, body: &str) -> anyhow::Error {
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    let field = |name: &str| {
        parsed
            .as_ref()
            .and_then(|v| v["error"][name].as_str())
            .unwrap_or_default()
            .to_string()
    };
    let code = field("code");
    let mut message = field("message");
    if message.is_empty() {
        message = format!("request failed with HTTP {status}");
    }
    let kind = match status {
        401 => MailError::Auth("Microsoft sign-in has expired; please sign in again.".into()),
        403 => MailError::Auth(format!("{message} (Sign in again to grant Tokushi access.)")),
        404 => MailError::NotFound(message),
        408 | 429 | 500..=599 => MailError::Network(message),
        _ => MailError::Invalid(message),
    };
    anyhow::Error::new(kind).context(GraphError { status, code })
}

fn network(e: reqwest::Error) -> anyhow::Error {
    anyhow!(MailError::Network(format!("Can't reach Microsoft Graph: {e}")))
}

/// Seconds to wait from a `Retry-After` header (delay-seconds form only).
fn retry_after(resp: &reqwest::Response) -> Option<u64> {
    resp.headers().get("retry-after")?.to_str().ok()?.trim().parse().ok()
}

/// Read access to Graph, so sync can be tested with canned pages.
#[async_trait]
pub trait GraphGet: Send + Sync {
    /// GET a path (`/me/...`) or absolute URL (`@odata.nextLink`), with
    /// extra `Prefer` values.
    async fn get_value(&self, url: &str, prefer: &[&str]) -> Result<Value>;
}

pub async fn get<T: DeserializeOwned>(api: &dyn GraphGet, url: &str, prefer: &[&str]) -> Result<T> {
    let value = api.get_value(url, prefer).await?;
    serde_json::from_value(value).with_context(|| format!("unexpected Graph response for {}", path_only(url)))
}

/// URL without its query, for logs and error messages.
fn path_only(url: &str) -> &str {
    let url = url.strip_prefix(GRAPH).unwrap_or(url);
    url.split('?').next().unwrap_or(url)
}

/// Clones share the connection pool, credentials and request limit, so mail
/// and calendar together stay within the mailbox's limit.
#[derive(Clone)]
pub struct GraphClient {
    http:        reqwest::Client,
    credentials: Arc<dyn CredentialSource>,
    /// One permit per request in flight (see [`MAX_CONCURRENT`]).
    permits:     Arc<Semaphore>,
}

impl GraphClient {
    pub fn new(credentials: Arc<dyn CredentialSource>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .expect("reqwest client");
        Self { http, credentials, permits: Arc::new(Semaphore::new(MAX_CONCURRENT)) }
    }

    /// Wait for room for `requests` more requests (a `$batch` counts each).
    async fn permit(&self, requests: usize) -> SemaphorePermit<'_> {
        let n = requests.clamp(1, MAX_CONCURRENT) as u32;
        self.permits.acquire_many(n).await.expect("the semaphore is never closed")
    }

    async fn token(&self) -> Result<String> {
        match self.credentials.credential().await? {
            Credential::OAuth2 { access_token } => Ok(access_token),
            Credential::Password(_) => Err(anyhow!(MailError::Invalid(
                "Microsoft Graph accounts need a Microsoft sign-in, not a password".into()
            ))),
        }
    }

    /// Send a request; `Ok(None)` for empty (202/204) responses.
    pub async fn request(&self, method: Method, url: &str, body: Option<&Value>, prefer: &[&str]) -> Result<Option<Value>> {
        self.send(method, url, body, prefer, 1).await
    }

    /// POST a `$batch` of `requests` (at most [`MAX_CONCURRENT`], which Graph
    /// runs side by side); returns its `responses`.
    pub async fn batch(&self, requests: &[Value]) -> Result<Vec<Value>> {
        let body = serde_json::json!({ "requests": requests });
        let response = self.send(Method::POST, "/$batch", Some(&body), &[], requests.len()).await?;
        Ok(response.and_then(|mut v| v["responses"].as_array_mut().map(std::mem::take)).unwrap_or_default())
    }

    /// `weight`: how many requests this counts as (a `$batch`: its size).
    async fn send(&self, method: Method, url: &str, body: Option<&Value>, prefer: &[&str], weight: usize) -> Result<Option<Value>> {
        let full = if url.starts_with("https://") { url.to_string() } else { format!("{GRAPH}{url}") };
        let prefer = std::iter::once(PREFER_IMMUTABLE_IDS).chain(prefer.iter().copied()).collect::<Vec<_>>().join(", ");

        let mut attempt = 0;
        loop {
            let token = self.token().await?;
            let permit = self.permit(weight).await;
            let mut req = self.http.request(method.clone(), &full).bearer_auth(token).header("Prefer", &prefer);
            if let Some(body) = body {
                req = req.json(body);
            }
            let resp = req.send().await.map_err(network)?;
            let status = resp.status();

            let throttled = matches!(
                status,
                StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE | StatusCode::GATEWAY_TIMEOUT
            );
            if throttled && attempt < MAX_RETRIES {
                let wait = retry_after(&resp).unwrap_or(1 << attempt).min(MAX_RETRY_WAIT);
                tracing::debug!(status = status.as_u16(), wait, url = path_only(&full), "Graph throttled; retrying");
                drop(permit); // others may go meanwhile
                tokio::time::sleep(Duration::from_secs(wait)).await;
                attempt += 1;
                continue;
            }

            let bytes = resp.bytes().await.map_err(network)?;
            drop(permit);
            if !status.is_success() {
                let e = response_error(status.as_u16(), &String::from_utf8_lossy(&bytes));
                return Err(e.context(format!("{method} {}", path_only(&full))));
            }
            if bytes.is_empty() {
                return Ok(None);
            }
            let value = serde_json::from_slice(&bytes)
                .with_context(|| format!("parsing Graph response for {}", path_only(&full)))?;
            return Ok(Some(value));
        }
    }

    /// GET raw bytes (an attachment's `$value`).
    pub async fn get_bytes(&self, url: &str) -> Result<Vec<u8>> {
        let full = if url.starts_with("https://") { url.to_string() } else { format!("{GRAPH}{url}") };
        let token = self.token().await?;
        let permit = self.permit(1).await;
        let resp = self.http.get(&full).bearer_auth(token).send().await.map_err(network)?;
        let status = resp.status();
        let bytes = resp.bytes().await.map_err(network)?;
        drop(permit);
        if !status.is_success() {
            let e = response_error(status.as_u16(), &String::from_utf8_lossy(&bytes));
            return Err(e.context(format!("GET {}", path_only(&full))));
        }
        Ok(bytes.to_vec())
    }

    /// PUT one chunk of a large attachment to an upload session URL (which
    /// carries its own authorisation, so no bearer token is sent).
    pub async fn upload_chunk(&self, upload_url: &str, chunk: Vec<u8>, start: usize, total: usize) -> Result<()> {
        let end = start + chunk.len() - 1;
        let _permit = self.permit(1).await;
        let resp = self
            .http
            .put(upload_url)
            .header("Content-Range", format!("bytes {start}-{end}/{total}"))
            .header("Content-Length", chunk.len())
            .body(chunk)
            .send()
            .await
            .map_err(network)?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(response_error(status.as_u16(), &body).context("uploading an attachment"));
        }
        Ok(())
    }

    pub async fn post(&self, url: &str, body: &Value) -> Result<Option<Value>> {
        self.request(Method::POST, url, Some(body), &[]).await
    }

    pub async fn patch(&self, url: &str, body: &Value) -> Result<()> {
        self.request(Method::PATCH, url, Some(body), &[]).await.map(drop)
    }

    pub async fn delete(&self, url: &str) -> Result<()> {
        self.request(Method::DELETE, url, None, &[]).await.map(drop)
    }
}

#[async_trait]
impl GraphGet for GraphClient {
    async fn get_value(&self, url: &str, prefer: &[&str]) -> Result<Value> {
        self.request(Method::GET, url, None, prefer)
            .await?
            .ok_or_else(|| anyhow!("empty Graph response for {}", path_only(url)))
    }
}

/// `/me/...` path with properly encoded query parameters.
pub fn url_with(path: &str, params: &[(&str, &str)]) -> String {
    let mut url = url::Url::parse(&format!("{GRAPH}{path}")).expect("valid Graph URL");
    if !params.is_empty() {
        url.query_pairs_mut().extend_pairs(params);
    }
    url.to_string()
}

/// One path segment (Graph ids can contain `/`, `+` and `=`).
pub fn segment(id: &str) -> String {
    url::form_urlencoded::byte_serialize(id.as_bytes()).collect::<String>().replace('+', "%20")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokushi_core::error::mail_error_kind;
    use tokushi_core::ErrorKind;

    #[test]
    fn errors_keep_status_and_kind() {
        let e = response_error(410, r#"{"error":{"code":"SyncStateNotFound","message":"expired"}}"#)
            .context("GET /me/mailFolders/x/messages/delta");
        assert_eq!(GraphError::of(&e).map(|g| (g.status, g.code.as_str())), Some((410, "SyncStateNotFound")));
        assert_eq!(mail_error_kind(&e), Some(ErrorKind::Invalid));
        assert!(format!("{e:#}").contains("expired"));

        assert_eq!(mail_error_kind(&response_error(401, "")), Some(ErrorKind::Auth));
        assert_eq!(mail_error_kind(&response_error(404, "not json")), Some(ErrorKind::NotFound));
        assert_eq!(mail_error_kind(&response_error(503, "")), Some(ErrorKind::Network));
    }

    #[test]
    fn ids_are_encoded_as_one_segment() {
        assert_eq!(segment("AAMk/abc+d=="), "AAMk%2Fabc%2Bd%3D%3D");
        let url = url_with("/me/messages", &[("$filter", "internetMessageId eq '<a@b>'")]);
        assert!(url.starts_with("https://graph.microsoft.com/v1.0/me/messages?%24filter="));
    }
}
