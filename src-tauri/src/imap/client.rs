use std::sync::{Arc, OnceLock};

use anyhow::{Context, Result};
use async_imap::Session;
use tokio::net::TcpStream;
use tokio_rustls::{client::TlsStream, rustls, TlsConnector};

pub type ImapSession = Session<TlsStream<TcpStream>>;

const IMAP_HOST: &str = "outlook.office365.com";
const IMAP_PORT: u16 = 993;

/// Shared rustls client config (ring provider + Mozilla root store).
pub fn tls_config() -> Arc<rustls::ClientConfig> {
    static CONFIG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let roots = rustls::RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            };
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let config = rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .expect("ring supports the default TLS versions")
                .with_root_certificates(roots)
                .with_no_client_auth();
            Arc::new(config)
        })
        .clone()
}

// ── XOAUTH2 SASL authenticator ────────────────────────────────────────────────

struct XOAuth2 {
    user: String,
    access_token: String,
    sent: bool,
}

impl async_imap::Authenticator for XOAuth2 {
    type Response = Vec<u8>;

    fn process(&mut self, challenge: &[u8]) -> Self::Response {
        if !self.sent {
            self.sent = true;
            format!("user={}\x01auth=Bearer {}\x01\x01", self.user, self.access_token).into_bytes()
        } else {
            // Second challenge = server error details (JSON); reply empty to finish.
            tracing::warn!(details = %String::from_utf8_lossy(challenge), "XOAUTH2 rejected");
            b"*".to_vec()
        }
    }
}

// ── Connect ───────────────────────────────────────────────────────────────────

pub async fn connect(email: &str, access_token: &str) -> Result<ImapSession> {
    tracing::debug!(host = IMAP_HOST, "IMAP connecting");
    let tcp = TcpStream::connect((IMAP_HOST, IMAP_PORT))
        .await
        .context("IMAP TCP connect failed")?;

    let server_name = rustls::pki_types::ServerName::try_from(IMAP_HOST.to_string())?;
    let tls = TlsConnector::from(tls_config())
        .connect(server_name, tcp)
        .await
        .context("IMAP TLS handshake failed")?;

    let mut client = async_imap::Client::new(tls);

    // async_imap requires the greeting to be consumed before any command is sent
    client
        .read_response()
        .await
        .ok_or_else(|| anyhow::anyhow!("IMAP: no greeting from server"))?
        .context("IMAP greeting error")?;

    let auth = XOAuth2 {
        user: email.to_string(),
        access_token: access_token.to_string(),
        sent: false,
    };

    let session = client
        .authenticate("XOAUTH2", auth)
        .await
        .map_err(|(err, _)| anyhow::Error::new(err).context("IMAP auth failed"))?;

    tracing::debug!("IMAP authenticated");
    Ok(session)
}

#[cfg(test)]
mod tests {
    #[test]
    fn tls_config_builds_and_is_shared() {
        let a = super::tls_config();
        let b = super::tls_config();
        assert!(std::sync::Arc::ptr_eq(&a, &b));
    }
}
