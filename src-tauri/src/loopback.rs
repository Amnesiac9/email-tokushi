//! One-shot local web server for OAuth redirects (`http://localhost:<port>`).
//!
//! The browser lands here after sign-in, so the tab can end on a "you can
//! close this tab" page instead of the provider's consent screen (which a
//! custom-scheme redirect leaves up).  Listens on 127.0.0.1 and ::1 on the
//! same port, since browsers may resolve `localhost` to either.

use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const MAX_REQUEST: usize = 16 * 1024;

pub struct Loopback {
    v4:       TcpListener,
    v6:       Option<TcpListener>,
    pub port: u16,
}

/// What the browser brought back.
pub type Redirect = Result<String, String>;

impl Loopback {
    pub async fn bind() -> std::io::Result<Self> {
        let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = v4.local_addr()?.port();
        let v6 = TcpListener::bind((Ipv6Addr::LOCALHOST, port)).await.ok();
        Ok(Self { v4, v6, port })
    }

    pub fn redirect_uri(&self) -> String {
        format!("http://localhost:{}", self.port)
    }

    /// Serve requests until one carries the sign-in result for `state`:
    /// `Ok(code)` or `Err(description)`.  Other requests (favicon, stale
    /// tabs, wrong state) get an error page and are otherwise ignored.
    pub async fn wait(self, state: &str) -> Redirect {
        loop {
            let accepted = match &self.v6 {
                Some(v6) => tokio::select! {
                    a = self.v4.accept() => a,
                    a = v6.accept() => a,
                },
                None => self.v4.accept().await,
            };
            let Ok((stream, _)) = accepted else { continue };
            if let Some(result) = handle(stream, state).await {
                return result;
            }
        }
    }
}

async fn handle(mut stream: TcpStream, state: &str) -> Option<Redirect> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") && buf.len() < MAX_REQUEST {
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    let request = String::from_utf8_lossy(&buf);
    let target = request.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
    let params = query(target);

    let result = (params.get("state").map(String::as_str) == Some(state)).then(|| {
        match (params.get("code"), params.get("error")) {
            (_, Some(error)) => Err(format!(
                "{error}: {}",
                params.get("error_description").map_or("", String::as_str)
            )),
            (Some(code), None) => Ok(code.clone()),
            (None, None) => Err("The sign-in response had no code".into()),
        }
    });

    let (status, page) = match &result {
        Some(Ok(_)) => ("200 OK", page("Signed in", "You can close this tab and return to Tokushi.")),
        Some(Err(_)) => ("200 OK", page("Sign-in didn't finish", "Return to Tokushi to see what happened, then try again.")),
        None => ("404 Not Found", page("Nothing here", "This page is only used while signing in to Tokushi.")),
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;
    result
}

fn query(target: &str) -> HashMap<String, String> {
    let q = target.split_once('?').map_or("", |(_, q)| q);
    url::form_urlencoded::parse(q.as_bytes()).into_owned().collect()
}

fn page(title: &str, message: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{title} – Tokushi</title>\
         <meta name=\"color-scheme\" content=\"light dark\"><style>\
         body{{font-family:system-ui,sans-serif;display:grid;place-items:center;min-height:90vh;margin:0}}\
         main{{text-align:center;max-width:28em;padding:2em}}h1{{font-size:1.4em;margin:0 0 .5em}}\
         p{{opacity:.75;line-height:1.5}}</style></head>\
         <body><main><h1>{title}</h1><p>{message}</p></main></body></html>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn get(port: u16, path: &str) -> String {
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
        s.write_all(format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        out
    }

    #[tokio::test]
    async fn returns_the_code_for_the_right_state_only() {
        let lb = Loopback::bind().await.unwrap();
        let port = lb.port;
        assert!(lb.redirect_uri().starts_with("http://localhost:"));
        let waiting = tokio::spawn(lb.wait("ms:abc"));

        let favicon = get(port, "/favicon.ico").await;
        assert!(favicon.starts_with("HTTP/1.1 404"));
        let forged = get(port, "/?code=evil&state=ms:other").await;
        assert!(forged.starts_with("HTTP/1.1 404"));
        let ok = get(port, "/?code=C0DE&state=ms%3Aabc").await;
        assert!(ok.starts_with("HTTP/1.1 200") && ok.contains("You can close this tab"));

        assert_eq!(waiting.await.unwrap(), Ok("C0DE".to_string()));
    }

    #[tokio::test]
    async fn reports_provider_errors() {
        let lb = Loopback::bind().await.unwrap();
        let port = lb.port;
        let waiting = tokio::spawn(lb.wait("s"));
        get(port, "/?error=access_denied&error_description=User+said+no&state=s").await;
        assert_eq!(waiting.await.unwrap(), Err("access_denied: User said no".to_string()));
    }
}
