use anyhow::Result;
use lettre::{
    AsyncSmtpTransport, AsyncTransport, Tokio1Executor,
    transport::smtp::authentication::{Credentials, Mechanism},
};

use super::send::ReplyMessage;

const SMTP_HOST: &str = "smtp.office365.com";
const SMTP_PORT: u16 = 587;

/// Send an email via SMTP STARTTLS using an OAuth2 access token for XOAUTH2
/// authentication.  The same token used for IMAP is valid here — both use the
/// `https://outlook.office.com/IMAP.AccessAsUser.All` scope which also grants
/// SMTP access on Office 365.
pub async fn send_via_smtp(
    email_addr: &str,
    access_token: &str,
    message: ReplyMessage,
) -> Result<()> {
    let creds = Credentials::new(email_addr.to_string(), access_token.to_string());

    let transport = AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(SMTP_HOST)?
        .port(SMTP_PORT)
        .credentials(creds)
        .authentication(vec![Mechanism::Xoauth2])
        .build();

    transport.send(message.0).await.map_err(|e| anyhow::anyhow!("SMTP send failed: {}", e))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// lettre must build its STARTTLS parameters with the rustls backend.
    #[test]
    fn smtp_transport_builds_with_rustls() {
        AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(SMTP_HOST)
            .expect("STARTTLS relay")
            .port(SMTP_PORT)
            .build::<Tokio1Executor>();
    }
}
