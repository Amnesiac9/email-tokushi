use anyhow::Result;
use async_imap::Session;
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

    fn process(&mut self, challenge: &[u8]) -> Self::Response {
        if !self.sent {
            self.sent = true;
            eprintln!("[imap] process() called (challenge len={})", challenge.len());
            let payload = format!(
                "user={}\x01auth=Bearer {}\x01\x01",
                self.user, self.access_token
            );
            eprintln!("[imap] sending payload len={}", payload.len());
            payload.into_bytes()
        } else {
            eprintln!("[imap] XOAUTH2 server error: {}", String::from_utf8_lossy(challenge));
            b"*".to_vec()
        }
    }
}

// ── Connect ───────────────────────────────────────────────────────────────────

pub async fn connect(email: &str, access_token: &str) -> Result<ImapSession> {
    eprintln!("[imap] TCP connecting to {}:{}", IMAP_HOST, IMAP_PORT);
    let tcp = TcpStream::connect((IMAP_HOST, IMAP_PORT)).await
        .map_err(|e| { eprintln!("[imap] TCP FAILED: {}", e); e })?;

    eprintln!("[imap] TCP OK, TLS handshake...");
    let cx = native_tls::TlsConnector::new()?;
    let cx = tokio_native_tls::TlsConnector::from(cx);
    let tls = cx.connect(IMAP_HOST, tcp).await
        .map_err(|e| { eprintln!("[imap] TLS FAILED: {}", e); e })?;

    eprintln!("[imap] TLS OK, reading greeting...");
    let mut client = async_imap::Client::new(tls);

    // async_imap requires the greeting to be consumed before any command is sent
    client
        .read_response()
        .await
        .ok_or_else(|| anyhow::anyhow!("IMAP: no greeting from server"))?
        .map_err(|e| anyhow::anyhow!("IMAP greeting error: {}", e))?;

    eprintln!("[imap] greeting OK, XOAUTH2 authenticate...");
    let auth = XOAuth2 {
        user: email.to_string(),
        access_token: access_token.to_string(),
        sent: false,
    };

    let session = client
        .authenticate("XOAUTH2", auth)
        .await
        .map_err(|(err, _)| {
            eprintln!("[imap] AUTH FAILED: {}", err);
            anyhow::anyhow!("IMAP auth failed: {}", err)
        })?;

    eprintln!("[imap] AUTH OK");
    Ok(session)
}
