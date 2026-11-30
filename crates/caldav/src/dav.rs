//! WebDAV / CalDAV over HTTP: requests with the account's password,
//! redirects followed by hand (so the method, body and sign-in survive), and
//! multistatus replies.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Result};
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, CONTENT_TYPE, LOCATION};
use reqwest::{Method, StatusCode};
use tokushi_core::provider::{Credential, CredentialSource};
use tokushi_core::MailError;
use url::Url;

use crate::xml::{self, Element, DAV};

const TIMEOUT: Duration = Duration::from_secs(60);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_REDIRECTS: usize = 5;

pub struct Dav {
    http:        reqwest::Client,
    username:    String,
    credentials: Arc<dyn CredentialSource>,
    /// Hosts that asked for the password (it's sent to them up front from
    /// then on).  Others get it only when they ask, so guessing addresses
    /// (the mail domain's `.well-known`) doesn't hand it to a web host.
    asked:       std::sync::Mutex<std::collections::HashSet<String>>,
}

/// Where the password may go: HTTPS, or this computer.
fn may_send_password(url: &Url) -> bool {
    url.scheme() == "https" || matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

fn host_key(url: &Url) -> String {
    format!("{}://{}:{}", url.scheme(), url.host_str().unwrap_or_default(), url.port_or_known_default().unwrap_or(0))
}

/// An HTTP reply.
pub struct Reply {
    pub headers: HeaderMap,
    pub body:    String,
    /// Where it came from, after redirects.
    pub url:     Url,
}

impl Reply {
    pub fn etag(&self) -> Option<String> {
        self.headers.get("etag").and_then(|v| v.to_str().ok()).map(str::to_string)
    }
}

/// When a `PUT` may store.
#[derive(Debug, Clone, Copy)]
pub enum Precondition<'a> {
    /// Only if there's nothing there yet.
    New,
    /// Only if it's still this version (etag).
    Version(&'a str),
    Any,
}

/// One `<D:response>` of a multistatus.
#[derive(Debug, Clone, Default)]
pub struct DavResponse {
    /// As the server wrote it (a path, or an absolute URL).
    pub href:   String,
    /// The response's own status (sync-collection: 404 for deleted).
    pub status: Option<u16>,
    /// Properties from successful propstats.
    pub props:  Vec<Element>,
}

impl DavResponse {
    pub fn prop(&self, ns: &str, name: &str) -> Option<&Element> {
        self.props.iter().find(|p| p.is(ns, name))
    }

    pub fn text(&self, ns: &str, name: &str) -> Option<String> {
        self.prop(ns, name).map(|p| p.trimmed().to_string()).filter(|t| !t.is_empty())
    }
}

/// `HTTP/1.1 404 Not Found` → 404.
fn status_code(text: &str) -> Option<u16> {
    text.split_whitespace().nth(1).and_then(|c| c.parse().ok())
}

pub fn parse_multistatus(body: &str) -> Result<(Vec<DavResponse>, Option<String>)> {
    let root = xml::parse(body)?;
    if !root.is(DAV, "multistatus") {
        return Err(anyhow!("the calendar server didn't send a WebDAV multistatus"));
    }
    let mut out = Vec::new();
    for r in root.children_named(DAV, "response") {
        let mut response = DavResponse {
            href: r.child(DAV, "href").map(|h| h.trimmed().to_string()).unwrap_or_default(),
            status: r.child(DAV, "status").and_then(|s| status_code(s.trimmed())),
            props: Vec::new(),
        };
        for ps in r.children_named(DAV, "propstat") {
            let ok = ps.child(DAV, "status").and_then(|s| status_code(s.trimmed())).is_none_or(|c| (200..300).contains(&c));
            if let (true, Some(prop)) = (ok, ps.child(DAV, "prop")) {
                response.props.extend(prop.children.iter().cloned());
            }
        }
        out.push(response);
    }
    let token = root.child(DAV, "sync-token").map(|t| t.trimmed().to_string());
    Ok((out, token))
}

/// Decoded path with a trailing slash, for comparing collection hrefs.
pub fn same_collection(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        let path = Url::parse(s).map(|u| u.path().to_string()).unwrap_or_else(|_| s.to_string());
        let decoded = percent_decode(&path);
        if decoded.ends_with('/') { decoded } else { format!("{decoded}/") }
    };
    norm(a) == norm(b)
}

pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl Dav {
    pub fn new(username: &str, credentials: Arc<dyn CredentialSource>) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(concat!("Tokushi/", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::none())
            .timeout(TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .build()
            .expect("HTTP client");
        Self { http, username: username.to_string(), credentials, asked: Default::default() }
    }

    async fn auth_header(&self) -> Result<HeaderValue> {
        let value = match self.credentials.credential().await? {
            Credential::Password(p) => {
                use base64::Engine;
                format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", self.username, p)))
            }
            Credential::OAuth2 { access_token } => format!("Bearer {access_token}"),
        };
        let mut v = HeaderValue::from_str(&value).map_err(|_| anyhow!(MailError::Invalid("The password has characters that can't be sent".into())))?;
        v.set_sensitive(true);
        Ok(v)
    }

    /// Send a request, following redirects (HTTPS only, at most a few).
    /// Fails on 4xx / 5xx, except the statuses in `allow`.
    pub async fn send(
        &self,
        method: &str,
        url: &Url,
        headers: &[(&str, String)],
        body: Option<(&str, String)>,
        allow: &[u16],
    ) -> Result<Reply> {
        let method = Method::from_bytes(method.as_bytes()).map_err(|e| anyhow!("bad method: {e}"))?;
        let mut url = url.clone();
        let mut hops = 0;
        loop {
            let with_password = self.asked.lock().unwrap().contains(&host_key(&url));
            let mut req = self.http.request(method.clone(), url.clone());
            if with_password {
                req = req.header(AUTHORIZATION, self.auth_header().await?);
            }
            for (name, value) in headers {
                req = req.header(*name, value);
            }
            if let Some((content_type, body)) = &body {
                req = req.header(CONTENT_TYPE, *content_type).body(body.clone());
            }
            let resp = req.send().await.map_err(|e| network(&url, e))?;
            let status = resp.status();
            if status == StatusCode::UNAUTHORIZED && !with_password {
                // Asked for the password: send it (only where it's safe to).
                if !may_send_password(&url) {
                    return Err(anyhow!(MailError::Invalid(format!(
                        "{url} asks for the password without HTTPS; use an https:// calendar address"
                    ))));
                }
                self.asked.lock().unwrap().insert(host_key(&url));
                continue;
            }
            if status.is_redirection() && status != StatusCode::NOT_MODIFIED {
                hops += 1;
                if hops > MAX_REDIRECTS {
                    return Err(anyhow!(MailError::Network(format!("{url}: too many redirects"))));
                }
                let next = resp
                    .headers()
                    .get(LOCATION)
                    .and_then(|l| l.to_str().ok())
                    .and_then(|l| url.join(l).ok())
                    .ok_or_else(|| anyhow!(MailError::Network(format!("{url} redirected nowhere"))))?;
                if url.scheme() == "https" && next.scheme() != "https" {
                    return Err(anyhow!(MailError::Invalid(format!("{url} redirected to an insecure address ({next})"))));
                }
                tracing::debug!(from = %url, to = %next, "calendar server redirected");
                url = next;
                continue;
            }
            let headers = resp.headers().clone();
            let body = resp.text().await.map_err(|e| network(&url, e))?;
            if status.is_client_error() || status.is_server_error() {
                if allow.contains(&status.as_u16()) {
                    return Ok(Reply { headers, body, url });
                }
                return Err(status_error(status, &url, &body));
            }
            return Ok(Reply { headers, body, url });
        }
    }

    /// `PROPFIND` (`depth` 0 or 1) for some properties (`<D:prop>` content).
    pub async fn propfind(&self, url: &Url, depth: u8, props: &str) -> Result<(Url, Vec<DavResponse>)> {
        let body = format!(
            r#"<?xml version="1.0" encoding="utf-8"?><D:propfind xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav" xmlns:CS="http://calendarserver.org/ns/" xmlns:A="http://apple.com/ns/ical/"><D:prop>{props}</D:prop></D:propfind>"#
        );
        let reply = self
            .send("PROPFIND", url, &[("Depth", depth.to_string())], Some(("application/xml; charset=utf-8", body)), &[])
            .await?;
        let (responses, _) = parse_multistatus(&reply.body)?;
        Ok((reply.url, responses))
    }

    /// `REPORT` with a full XML body.
    pub async fn report(&self, url: &Url, depth: u8, body: String) -> Result<(Vec<DavResponse>, Option<String>)> {
        let reply = self
            .send("REPORT", url, &[("Depth", depth.to_string())], Some(("application/xml; charset=utf-8", body)), &[])
            .await?;
        parse_multistatus(&reply.body)
    }

    pub async fn get(&self, url: &Url) -> Result<Reply> {
        self.send("GET", url, &[("Accept", "text/calendar".into())], None, &[]).await
    }

    /// Store a calendar object (see [`Precondition`]).  Returns the new
    /// etag, if the server says.
    pub async fn put(&self, url: &Url, ics: String, when: Precondition<'_>) -> Result<Option<String>> {
        let headers: Vec<(&str, String)> = match when {
            Precondition::New => vec![("If-None-Match", "*".into())],
            Precondition::Version(tag) => vec![("If-Match", tag.to_string())],
            Precondition::Any => Vec::new(),
        };
        let reply = self.send("PUT", url, &headers, Some(("text/calendar; charset=utf-8", ics)), &[]).await?;
        Ok(reply.etag())
    }

    pub async fn delete(&self, url: &Url, etag: Option<&str>) -> Result<()> {
        let headers: Vec<(&str, String)> = etag.map(|t| ("If-Match", t.to_string())).into_iter().collect();
        // Already gone is fine.
        self.send("DELETE", url, &headers, None, &[404, 410]).await?;
        Ok(())
    }

    /// The `DAV` header (what the server supports).
    pub async fn options(&self, url: &Url) -> Result<String> {
        let reply = self.send("OPTIONS", url, &[], None, &[]).await?;
        Ok(reply
            .headers
            .get_all("dav")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .collect::<Vec<_>>()
            .join(","))
    }

    pub async fn mkcalendar(&self, url: &Url, name: &str) -> Result<()> {
        let body = format!(
            r#"<?xml version="1.0" encoding="utf-8"?><C:mkcalendar xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav"><D:set><D:prop><D:displayname>{}</D:displayname><C:supported-calendar-component-set><C:comp name="VEVENT"/></C:supported-calendar-component-set></D:prop></D:set></C:mkcalendar>"#,
            xml::escape(name)
        );
        self.send("MKCALENDAR", url, &[], Some(("application/xml; charset=utf-8", body)), &[]).await?;
        Ok(())
    }

    pub async fn rename(&self, url: &Url, name: &str) -> Result<()> {
        let body = format!(
            r#"<?xml version="1.0" encoding="utf-8"?><D:propertyupdate xmlns:D="DAV:"><D:set><D:prop><D:displayname>{}</D:displayname></D:prop></D:set></D:propertyupdate>"#,
            xml::escape(name)
        );
        let reply = self.send("PROPPATCH", url, &[], Some(("application/xml; charset=utf-8", body)), &[]).await?;
        // A 207 can still say the property wasn't changed.
        if let Ok((responses, _)) = parse_multistatus(&reply.body) {
            let refused = responses.iter().all(|r| r.props.is_empty()) && !responses.is_empty();
            if refused {
                return Err(anyhow!(MailError::Invalid("The calendar server didn't let the calendar be renamed".into())));
            }
        }
        Ok(())
    }

    pub async fn post(&self, url: &Url, content_type: &str, body: String, headers: &[(&str, String)]) -> Result<String> {
        Ok(self.send("POST", url, headers, Some((content_type, body)), &[]).await?.body)
    }
}

fn network(url: &Url, e: reqwest::Error) -> anyhow::Error {
    let host = url.host_str().unwrap_or("the calendar server");
    if e.is_timeout() {
        anyhow!(MailError::Network(format!("{host} didn't answer in time")))
    } else {
        anyhow!(MailError::Network(format!("Couldn't reach {host}: {e}")))
    }
}

fn status_error(status: StatusCode, url: &Url, body: &str) -> anyhow::Error {
    let host = url.host_str().unwrap_or("The calendar server").to_string();
    let detail: String = body.chars().filter(|c| !c.is_control()).take(200).collect();
    tracing::debug!(%status, %url, body = %detail, "calendar request failed");
    match status.as_u16() {
        401 => anyhow!(MailError::Auth(format!("{host} didn't accept the password for its calendars"))),
        403 => anyhow!(MailError::Invalid(format!("{host} doesn't allow that ({status})"))),
        404 | 410 => anyhow!(MailError::NotFound(format!("Not found on {host}"))),
        412 => anyhow!(MailError::Invalid("The event changed on the server in the meantime. Try again.".into())),
        405 | 501 => anyhow!(MailError::Invalid(format!("{host} doesn't support that ({status})"))),
        _ if status.is_server_error() => anyhow!(MailError::Network(format!("{host} had a problem ({status})"))),
        _ => anyhow!(MailError::Invalid(format!("{host} refused the request ({status})"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multistatus_keeps_successful_props() {
        let body = r#"<d:multistatus xmlns:d="DAV:" xmlns:cs="http://calendarserver.org/ns/">
<d:response><d:href>/c/</d:href>
<d:propstat><d:prop><d:displayname>Work</d:displayname><cs:getctag>"7"</cs:getctag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
<d:propstat><d:prop><d:sync-token/></d:prop><d:status>HTTP/1.1 404 Not Found</d:status></d:propstat>
</d:response>
<d:response><d:href>/c/gone.ics</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response>
<d:sync-token>http://x/sync/9</d:sync-token>
</d:multistatus>"#;
        let (responses, token) = parse_multistatus(body).unwrap();
        assert_eq!(responses.len(), 2);
        assert_eq!(responses[0].text(DAV, "displayname").as_deref(), Some("Work"));
        assert_eq!(responses[0].text(crate::xml::CS, "getctag").as_deref(), Some("\"7\""));
        assert!(responses[0].prop(DAV, "sync-token").is_none());
        assert_eq!(responses[1].status, Some(404));
        assert_eq!(token.as_deref(), Some("http://x/sync/9"));
    }

    #[test]
    fn compares_collection_paths() {
        assert!(same_collection("/cal/a%40b/", "https://h.example/cal/a@b"));
        assert!(!same_collection("/cal/a/", "/cal/b/"));
        assert_eq!(percent_decode("a%20b%"), "a b%");
    }
}
