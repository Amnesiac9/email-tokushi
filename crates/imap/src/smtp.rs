//! Sending over SMTP (lettre) and building RFC 5322 messages.

use std::time::Duration;

use anyhow::{anyhow, Result};
use lettre::message::header::{self, ContentTransferEncoding, ContentType};
use lettre::message::{Attachment, Body, Mailbox, Mailboxes, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use tokushi_core::account::{Endpoint, Security};
use tokushi_core::provider::{parse_addresses, Credential, OutgoingMessage};
use tokushi_core::MailError;

const SMTP_TIMEOUT: Duration = Duration::from_secs(30);

fn mailbox(name: &str, address: &str) -> Result<Mailbox> {
    let raw = if name.is_empty() { address.to_string() } else { format!("{name} <{address}>") };
    raw.parse()
        .map_err(|_| anyhow!(MailError::Invalid(format!("Invalid address: {raw}"))))
}

/// Mailboxes in a recipient field (`a@b.com, "Name" <c@d.com>; ...`).
fn recipient_list(field: &str) -> Result<Vec<Mailbox>> {
    parse_addresses(field)
        .into_iter()
        .map(|(name, addr)| {
            let mailbox = if name.is_empty() {
                addr.parse::<lettre::Address>().map(|a| Mailbox::new(None, a))
            } else {
                addr.parse::<lettre::Address>().map(|a| Mailbox::new(Some(name.clone()), a))
            };
            mailbox.map_err(|_| anyhow!(MailError::Invalid(format!("Invalid recipient: {addr}"))))
        })
        .collect()
}

/// Build the message: `multipart/alternative` (text + HTML) when there is an
/// HTML body, plain text otherwise; inside `multipart/mixed` with any files.
pub fn build_message(msg: &OutgoingMessage) -> Result<Message> {
    let to = recipient_list(&msg.to_address)?;
    if to.is_empty() {
        return Err(anyhow!(MailError::Invalid("Add at least one recipient".into())));
    }
    let mut builder = Message::builder().from(mailbox(&msg.from_name, &msg.from_address)?).subject(&msg.subject);
    for m in to {
        builder = builder.to(m);
    }
    for m in recipient_list(&msg.cc_address)? {
        builder = builder.cc(m);
    }
    for m in recipient_list(&msg.bcc_address)? {
        builder = builder.bcc(m);
    }
    if let Some(id) = &msg.in_reply_to {
        let references = msg.references.clone().unwrap_or_else(|| id.clone());
        builder = builder.in_reply_to(id.clone()).references(references);
    }
    let mut files: Vec<SinglePart> = msg.attachments.iter().map(file_part).collect();
    // A meeting message: a text/calendar alternative (what mail apps act
    // on) and the same as an .ics file (for the rest).
    let calendar = msg.calendar.as_ref().map(|c| {
        let content_type = ContentType::parse(&format!("text/calendar; charset=UTF-8; method={}", c.method))
            .unwrap_or_else(|_| ContentType::parse("text/calendar; charset=UTF-8").expect("valid"));
        files.push(
            Attachment::new("invite.ics".into())
                .body(c.ics.clone(), ContentType::parse("application/ics").expect("valid")),
        );
        SinglePart::builder().header(content_type).body(c.ics.clone())
    });
    let text = SinglePart::builder().header(ContentType::TEXT_PLAIN).body(msg.body_text.clone());
    let alternative = match &msg.body_html {
        Some(html) => {
            let html = SinglePart::builder().header(ContentType::TEXT_HTML).body(html.clone());
            let images = inline_parts(msg);
            let alternative = if images.is_empty() {
                MultiPart::alternative().singlepart(text.clone()).singlepart(html)
            } else {
                // HTML plus the images it shows through `cid:`.
                let related = images.into_iter().fold(MultiPart::related().singlepart(html), |m, p| m.singlepart(p));
                MultiPart::alternative().singlepart(text.clone()).multipart(related)
            };
            Some(match calendar {
                Some(c) => alternative.singlepart(c),
                None => alternative,
            })
        }
        None => calendar.map(|c| MultiPart::alternative().singlepart(text.clone()).singlepart(c)),
    };
    let message = match (alternative, files.is_empty()) {
        (Some(alternative), true) => builder.multipart(alternative)?,
        (Some(alternative), false) => {
            builder.multipart(files.into_iter().fold(MultiPart::mixed().multipart(alternative), |m, f| m.singlepart(f)))?
        }
        (None, true) => builder.header(ContentType::TEXT_PLAIN).body(msg.body_text.clone())?,
        (None, false) => builder.multipart(files.into_iter().fold(MultiPart::mixed().singlepart(text), |m, f| m.singlepart(f)))?,
    };
    Ok(message)
}

/// An attached file.  An attached email (`message/rfc822`) may only be sent
/// 7bit or 8bit (RFC 2046); one that fits neither goes as a plain file.
fn file_part(f: &tokushi_core::provider::FileAttachment) -> SinglePart {
    let octets = || ContentType::parse("application/octet-stream").expect("valid");
    let attachment = Attachment::new(f.name.clone());
    if f.content_type.eq_ignore_ascii_case("message/rfc822") {
        // lettre only considers 8bit for text (7bit-safe data is UTF-8 too).
        if let Ok(text) = String::from_utf8(f.data.clone()) {
            for encoding in [ContentTransferEncoding::SevenBit, ContentTransferEncoding::EightBit] {
                if let Ok(body) = Body::new_with_encoding(text.clone(), encoding) {
                    return attachment.body(body, ContentType::parse("message/rfc822").expect("valid"));
                }
            }
        }
        return attachment.body(f.data.clone(), octets());
    }
    attachment.body(f.data.clone(), ContentType::parse(&f.content_type).unwrap_or_else(|_| octets()))
}

/// MIME parts for the message's inline images (undecodable ones are skipped).
fn inline_parts(msg: &OutgoingMessage) -> Vec<SinglePart> {
    use base64::Engine;
    msg.inline_images
        .iter()
        .filter_map(|image| {
            let data = base64::engine::general_purpose::STANDARD.decode(image.base64.trim()).ok()?;
            let content_type = ContentType::parse(&image.content_type)
                .unwrap_or_else(|_| ContentType::parse("application/octet-stream").expect("valid"));
            Some(Attachment::new_inline(image.content_id.clone()).body(data, content_type))
        })
        .collect()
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

/// `build_message` with a Message-ID, which its copy in Sent is found by.
fn build_outgoing(msg: &OutgoingMessage) -> Result<(Message, String)> {
    let mut message = build_message(msg)?;
    let domain = msg.from_address.rsplit_once('@').map(|(_, domain)| domain).filter(|d| d.is_ascii());
    let id = format!("<{}@{}>", uuid::Uuid::new_v4(), domain.unwrap_or("localhost"));
    message.headers_mut().set(header::MessageId::from(id.clone()));
    Ok((message, id))
}

/// A message that was sent, for the Sent folder.
pub struct Sent {
    pub message_id: String,
    /// The message as it went out, plus its Bcc (recipients don't get that).
    pub copy:       Vec<u8>,
}

fn sent_copy(mut message: Message, bcc: &str) -> Result<Vec<u8>> {
    let bcc: Mailboxes = recipient_list(bcc)?.into();
    if bcc.iter().next().is_some() {
        message.headers_mut().set(header::Bcc::from(bcc));
    }
    Ok(message.formatted())
}

pub async fn send(endpoint: &Endpoint, username: &str, credential: &Credential, msg: &OutgoingMessage) -> Result<Sent> {
    let (message, message_id) = build_outgoing(msg)?;
    // Before sending: nothing may fail once the message has gone.
    let copy = sent_copy(message.clone(), &msg.bcc_address)?;
    transport(endpoint, username, credential)?.send(message).await.map_err(classify)?;
    Ok(Sent { message_id, copy })
}

/// Whether the service puts mail sent through its SMTP server in Sent
/// itself (Gmail, Zoho, Outlook), so a copy from here would be a second one.
pub fn files_sent_mail(smtp_host: &str) -> bool {
    let host = smtp_host.trim().trim_end_matches('.').to_ascii_lowercase();
    let on = |domain: &str| host.strip_suffix(domain).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'));
    // Zoho has a domain per region (zoho.eu, zoho.com.au, zohocloud.ca).
    ["gmail.com", "googlemail.com", "office365.com", "outlook.com"].into_iter().any(on)
        || host.split('.').any(|label| label == "zoho" || label == "zohocloud")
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
            ..OutgoingMessage::default()
        }
    }

    #[test]
    fn meeting_messages_carry_a_calendar_part_and_file() {
        let mut msg = outgoing();
        msg.calendar = Some(tokushi_core::provider::CalendarPart {
            method: "REQUEST".into(),
            ics: "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nEND:VCALENDAR\r\n".into(),
        });
        let raw = String::from_utf8(build_message(&msg).unwrap().formatted()).unwrap();
        assert!(raw.contains("multipart/mixed"));
        assert!(raw.to_lowercase().contains("text/calendar; charset=utf-8; method=request"), "{raw}");
        assert!(raw.contains("application/ics"));
        assert!(raw.contains("invite.ics"));
        // Plain text only: still an alternative with the calendar.
        msg.body_html = None;
        let raw = String::from_utf8(build_message(&msg).unwrap().formatted()).unwrap();
        assert!(raw.contains("multipart/alternative") && raw.contains("method=REQUEST"));
    }

    #[test]
    fn builds_multipart_reply() {
        let raw = String::from_utf8(build_message(&outgoing()).unwrap().formatted()).unwrap();
        assert!(raw.contains("multipart/alternative"));
        assert!(!raw.contains("multipart/related"));
        assert!(raw.contains("In-Reply-To: <abc@example.com>"));
        assert!(raw.contains("References: <abc@example.com>"));
    }

    #[test]
    fn reply_carries_thread_references_and_inline_images() {
        let mut m = outgoing();
        m.references = Some("<root@example.com> <abc@example.com>".into());
        m.body_html = Some("<p>Hi</p><img src=\"cid:logo@x\">".into());
        m.inline_images = vec![tokushi_core::provider::InlineImage {
            content_id:   "logo@x".into(),
            content_type: "image/png".into(),
            base64:       "iVBORw0KGgo=".into(),
        }];
        let raw = String::from_utf8(build_message(&m).unwrap().formatted()).unwrap();
        assert!(raw.contains("References: <root@example.com> <abc@example.com>"), "{raw}");
        assert!(raw.contains("multipart/related"));
        assert!(raw.contains("Content-ID: <logo@x>"));
        assert!(raw.contains("Content-Disposition: inline"));
    }

    #[test]
    fn several_recipients_cc_bcc_and_files() {
        let mut m = outgoing();
        m.to_address = "you@example.com; \"Doe, Jo\" <jo@example.com>".into();
        m.cc_address = "cc@example.com".into();
        m.bcc_address = "hidden@example.com".into();
        m.attachments = vec![tokushi_core::provider::FileAttachment {
            name: "q.pdf".into(),
            content_type: "application/pdf".into(),
            data: b"%PDF-".to_vec(),
        }];
        let built = build_message(&m).unwrap();
        let raw = String::from_utf8(built.formatted()).unwrap();
        assert!(raw.contains("To: you@example.com, ") && raw.contains(" <jo@example.com>"), "{raw}");
        assert!(raw.contains("Cc: cc@example.com"));
        assert!(!raw.contains("hidden@example.com"), "Bcc isn't in the headers");
        assert_eq!(built.envelope().to().len(), 4, "but it is a recipient");
        assert!(raw.contains("multipart/mixed") && raw.contains("filename=\"q.pdf\""));
    }

    #[test]
    fn the_sent_copy_is_the_message_sent_plus_its_bcc() {
        let mut m = outgoing();
        m.bcc_address = "hidden@example.com".into();
        let (message, id) = build_outgoing(&m).unwrap();
        assert!(id.starts_with('<') && id.ends_with("@example.com>"), "{id}");
        let went = String::from_utf8(message.formatted()).unwrap();
        assert!(went.contains(&format!("Message-ID: {id}\r\n")), "{went}");
        assert!(!went.contains("hidden@example.com"));

        let copy = String::from_utf8(sent_copy(message, &m.bcc_address).unwrap()).unwrap();
        assert_eq!(copy.replace("Bcc: hidden@example.com\r\n", ""), went, "the same but for the Bcc");
        assert_ne!(copy, went);

        let (message, other) = build_outgoing(&outgoing()).unwrap();
        assert_ne!(id, other);
        assert_eq!(sent_copy(message.clone(), "").unwrap(), message.formatted());
    }

    #[test]
    fn services_that_file_sent_mail_are_known_by_host() {
        for host in ["smtp.gmail.com", "SMTP.Gmail.com.", "smtp.zoho.com", "smtppro.zoho.eu", "smtp.zohocloud.ca", "smtp.office365.com"] {
            assert!(files_sent_mail(host), "{host}");
        }
        for host in ["smtp.example.com", "notgmail.com", "gmail.com.example.org", "mail.zohoist.com", ""] {
            assert!(!files_sent_mail(host), "{host}");
        }
    }

    #[test]
    fn attached_emails_are_never_base64() {
        let file = |data: &[u8]| tokushi_core::provider::FileAttachment {
            name: "Win a prize.eml".into(),
            content_type: "message/rfc822".into(),
            data: data.to_vec(),
        };
        let built = |data: &[u8]| {
            let mut m = outgoing();
            m.attachments = vec![file(data)];
            String::from_utf8_lossy(&build_message(&m).unwrap().formatted()).into_owned()
        };
        let ascii = built(b"Subject: Win\r\n\r\nClick here\r\n");
        assert!(ascii.contains("Content-Type: message/rfc822"), "{ascii}");
        assert!(ascii.contains("Content-Transfer-Encoding: 7bit") && ascii.contains("Subject: Win"), "{ascii}");

        let utf8 = built("Subject: Gewinn\r\n\r\nKlicken Sie hier für Ihren Preis\r\n".as_bytes());
        assert!(utf8.contains("Content-Transfer-Encoding: 8bit") && utf8.contains("für"), "{utf8}");

        let long = built(format!("Subject: x\r\n\r\n{}\r\n", "a".repeat(2000)).as_bytes());
        assert!(long.contains("application/octet-stream") && long.contains("Win a prize.eml"), "{long}");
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
