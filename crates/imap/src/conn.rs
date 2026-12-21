//! Opening an authenticated IMAP session.

use std::sync::{Arc, OnceLock};

use anyhow::{anyhow, Context, Result};
use async_imap::{Client, Session};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::{client::TlsStream, rustls, TlsConnector};
use tokushi_core::account::{Endpoint, Security};
use tokushi_core::provider::Credential;
use tokushi_core::MailError;

pub type ImapSession = Session<TlsStream<TcpStream>>;

/// What a session can run over: TLS, or an in-memory pipe in tests.
pub trait Stream: AsyncRead + AsyncWrite + Unpin + std::fmt::Debug + Send {}

impl<T: AsyncRead + AsyncWrite + Unpin + std::fmt::Debug + Send> Stream for T {}

/// Shared rustls client config (ring provider + Mozilla root store).
pub fn tls_config() -> Arc<rustls::ClientConfig> {
    static CONFIG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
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

struct XOAuth2 {
    user:  String,
    token: String,
    sent:  bool,
}

impl async_imap::Authenticator for XOAuth2 {
    type Response = Vec<u8>;

    fn process(&mut self, challenge: &[u8]) -> Self::Response {
        if !self.sent {
            self.sent = true;
            format!("user={}\x01auth=Bearer {}\x01\x01", self.user, self.token).into_bytes()
        } else {
            // Second challenge = error details (JSON); an empty reply ends the exchange.
            tracing::warn!(details = %String::from_utf8_lossy(challenge), "XOAUTH2 rejected");
            Vec::new()
        }
    }
}

fn network(what: &str) -> impl FnOnce(std::io::Error) -> anyhow::Error + '_ {
    move |e| anyhow::Error::new(MailError::Network(format!("{what}: {e}")))
}

async fn read_greeting<T>(client: &mut Client<T>) -> Result<()>
where
    T: Stream,
{
    client
        .read_response()
        .await
        .ok_or_else(|| anyhow!(MailError::Network("IMAP server closed the connection".into())))?
        .context("IMAP greeting")?;
    Ok(())
}

/// Connect, secure, and authenticate.
pub async fn connect(endpoint: &Endpoint, username: &str, credential: &Credential) -> Result<ImapSession> {
    tracing::debug!(host = %endpoint.host, port = endpoint.port, "IMAP connecting");
    let tcp = TcpStream::connect((endpoint.host.as_str(), endpoint.port))
        .await
        .map_err(network(&format!("Can't reach {}:{}", endpoint.host, endpoint.port)))?;

    let server_name = rustls::pki_types::ServerName::try_from(endpoint.host.clone())
        .map_err(|_| MailError::Invalid(format!("Invalid server name: {}", endpoint.host)))?;
    let connector = TlsConnector::from(tls_config());

    let tls = match endpoint.security {
        Security::Tls => connector.connect(server_name, tcp).await.map_err(network("TLS handshake failed"))?,
        Security::StartTls => {
            let mut plain = Client::new(tcp);
            read_greeting(&mut plain).await?;
            plain.run_command_and_check_ok("STARTTLS", None).await.context("STARTTLS")?;
            connector
                .connect(server_name, plain.into_inner())
                .await
                .map_err(network("TLS handshake failed"))?
        }
    };

    let mut client = Client::new(tls);
    if endpoint.security == Security::Tls {
        read_greeting(&mut client).await?;
    }

    let session = match credential {
        Credential::OAuth2 { access_token } => {
            let auth = XOAuth2 { user: username.to_string(), token: access_token.clone(), sent: false };
            client.authenticate("XOAUTH2", auth).await.map_err(|(e, _)| auth_error(e))?
        }
        Credential::Password(password) => {
            client.login(username, password).await.map_err(|(e, _)| auth_error(e))?
        }
    };

    // async-imap queues server push notifications (EXISTS, EXPUNGE, FETCH, ...)
    // in a bounded channel and *blocks the connection* once it is full.  We
    // don't use them, so drain them for the life of the session.
    let unsolicited = session.unsolicited_responses.clone();
    tokio::spawn(async move { while unsolicited.recv().await.is_ok() {} });

    tracing::debug!(host = %endpoint.host, "IMAP authenticated");
    Ok(session)
}

fn auth_error(e: async_imap::error::Error) -> anyhow::Error {
    use async_imap::error::Error as E;
    match e {
        E::No(msg) | E::Bad(msg) => {
            anyhow!(MailError::Auth(format!("The server rejected the sign-in: {}", msg.trim())))
        }
        other => anyhow::Error::new(other).context("IMAP sign-in failed"),
    }
}
