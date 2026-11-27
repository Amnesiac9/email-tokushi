//! Sending over SMTP (lettre) and building RFC 5322 messages.

use std::time::Duration;

use anyhow::{anyhow, Result};
use lettre::message::{header::ContentType, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use tokushi_core::account::{Endpoint, Security};
use tokushi_core::provider::{Credential, OutgoingMessage};
use tokushi_core::MailError;

const SMTP_TIMEOUT: Duration = Duration::from_secs(30);

fn mailbox(name: &str, address: &str) -> Result<Mailbox> {
    let raw = if name.is_empty() { address.to_string() } else { format!("{name} <{address}>") };
    raw.parse()
        .map_err(|_| anyhow!(MailError::Invalid(format!("Invalid address: {raw}"))))
}

/// Build the message: `multipart/alternative` (text + HTML) when there is an
/// HTML body, plain text otherwise.
pub fn build_message(msg: &OutgoingMessage) -> Result<Message> {
    let to: Mailbox = msg
        .to_address
        .parse()
        .map_err(|_| anyhow!(MailError::Invalid(format!("Invalid recipient: {}", msg.to_address))))?;
    let mut builder = Message::builder()
        .from(mailbox(&msg.from_name, &msg.from_address)?)
        .to(to)
        .subject(&msg.subject);
    if let Some(id) = &msg.in_reply_to {
        builder = builder.in_reply_to(id.clone()).references(id.clone());
    }
    let message = match &msg.body_html {
        Some(html) => builder.multipart(
            MultiPart::alternative()
                .singlepart(SinglePart::builder().header(ContentType::TEXT_PLAIN).body(msg.body_text.clone()))
                .singlepart(SinglePart::builder().header(ContentType::TEXT_HTML).body(html.clone())),
        )?,
        None => builder.header(ContentType::TEXT_PLAIN).body(msg.body_text.clone())?,
    };
    Ok(message)
}

fn transport(endpoint: &Endpoint, username: &str, credential: &Credential) -> Result<AsyncSmtpTransport<Tokio1Executor>> {
    let builder = match endpoint.security {
        Security::Tls      => AsyncSmtpTransport::<Tokio1Executor>::relay(&endpoint.host)?,
        Security::StartTls => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&endpoint.host)?,
    };
    let (secret, mechanisms) = match credential {
        Credential::OAuth2 { access_token } => (access_token.clone(), vec![Mechanism::Xoauth2]),
        Credential::Password(p) => (p.clone(), vec![Mechanism::Plain, Mechanism::Login]),
    };
    Ok(builder
        .port(endpoint.port)
        .credentials(Credentials::new(username.to_string(), secret))
        .authentication(mechanisms)
        .timeout(Some(SMTP_TIMEOUT))
        .build())
}

fn classify(e: lettre::transport::smtp::Error) -> anyhow::Error {
    let code = e.status().map(|c| c.to_string());
    if code.as_deref().is_some_and(|c| c == "535" || c == "534" || c == "530") {
        anyhow!(MailError::Auth(format!("The SMTP server rejected the sign-in: {e}")))
    } else if e.is_timeout() || e.status().is_none() && !e.is_permanent() {
        anyhow!(MailError::Network(format!("Sending failed: {e}")))
    } else {
        anyhow::Error::new(e).context("Sending failed")
    }
}

pub async fn send(endpoint: &Endpoint, username: &str, credential: &Credential, msg: &OutgoingMessage) -> Result<()> {
    let message = build_message(msg)?;
    transport(endpoint, username, credential)?.send(message).await.map_err(classify)?;
    Ok(())
}

/// Connect and authenticate without sending anything.
pub async fn verify(endpoint: &Endpoint, username: &str, credential: &Credential) -> Result<()> {
    let ok = transport(endpoint, username, credential)?.test_connection().await.map_err(classify)?;
    if ok {
        Ok(())
    } else {
        Err(anyhow!(MailError::Network(format!("Couldn't connect to {}:{}", endpoint.host, endpoint.port))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outgoing() -> OutgoingMessage {
        OutgoingMessage {
            from_name: "Me".into(),
            from_address: "me@example.com".into(),
            to_address: "you@example.com".into(),
            subject: "Hi".into(),
            body_html: Some("<p>Hi</p>".into()),
            body_text: "Hi".into(),
            in_reply_to: Some("<abc@example.com>".into()),
        }
    }

    #[test]
    fn builds_multipart_reply() {
        let raw = String::from_utf8(build_message(&outgoing()).unwrap().formatted()).unwrap();
        assert!(raw.contains("multipart/alternative"));
        assert!(raw.contains("In-Reply-To: <abc@example.com>"));
    }

    #[test]
    fn rejects_bad_recipient() {
        let mut m = outgoing();
        m.to_address = "not an address".into();
        let e = build_message(&m).unwrap_err();
        assert_eq!(tokushi_core::error::mail_error_kind(&e), Some(tokushi_core::ErrorKind::Invalid));
    }

    #[test]
    fn transport_builds_for_both_security_modes() {
        let cred = Credential::Password("x".into());
        for security in [Security::Tls, Security::StartTls] {
            let ep = Endpoint { host: "smtp.example.com".into(), port: 465, security };
            transport(&ep, "me", &cred).unwrap();
        }
    }
}
