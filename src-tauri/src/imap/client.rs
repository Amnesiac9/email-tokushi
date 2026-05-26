use anyhow::Result;
use async_imap::Session;
use base64::{engine::general_purpose::STANDARD, Engine};
use tokio::net::TcpStream;
use tokio_native_tls::TlsStream;

pub type ImapSession = Session<TlsStream<TcpStream>>;

const IMAP_HOST: &str = "outlook.office365.com";
const IMAP_PORT: u16 = 993;

// ── XOAUTH2 SASL authenticator ────────────────────────────────────────────────

struct XOAuth2 {
    user: String,
    access_token: String,
    sent: bool,
}

impl async_imap::Authenticator for XOAuth2 {
    type Response = Vec<u8>;

    fn process(&mut self, _challenge: &[u8]) -> Self::Response {
        if !self.sent {
            self.sent = true;
            let payload = format!(
                "user={}\x01auth=Bearer {}\x01\x01",
                self.user, self.access_token
            );
            STANDARD.encode(payload).into_bytes()
        } else {
            // Server returned an error challenge — send empty to abort
            Vec::new()
        }
    }
}

// ── Connect ───────────────────────────────────────────────────────────────────

pub async fn connect(email: &str, access_token: &str) -> Result<ImapSession> {
    let tcp = TcpStream::connect((IMAP_HOST, IMAP_PORT)).await?;

    let cx = native_tls::TlsConnector::new()?;
    let cx = tokio_native_tls::TlsConnector::from(cx);
    let tls = cx.connect(IMAP_HOST, tcp).await?;

    let client = async_imap::Client::new(tls);

    let auth = XOAuth2 {
        user: email.to_string(),
        access_token: access_token.to_string(),
        sent: false,
    };

    let session = client
        .authenticate("XOAUTH2", auth)
        .await
        .map_err(|(err, _)| anyhow::anyhow!("IMAP auth failed: {}", err))?;

    Ok(session)
}
