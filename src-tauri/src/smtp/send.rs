use anyhow::{anyhow, Result};
use lettre::{
    Message,
    message::{MultiPart, SinglePart, header::ContentType},
};

/// Parameters for building a reply email.
pub struct ReplyParams<'a> {
    pub from_address: &'a str,
    pub from_name:    &'a str,
    pub to_address:   &'a str,
    pub subject:      &'a str,
    /// Rich-text HTML body; `None` → send plain-text only.
    pub body_html:    Option<&'a str>,
    /// Plain-text body — always required as the text/plain alternative.
    pub body_text:    &'a str,
    /// Value of the `In-Reply-To` header; `None` if unavailable.
    pub in_reply_to:  Option<&'a str>,
}

/// Newtype wrapper around a built `lettre::Message` so callers don't need to
/// import lettre directly.
pub struct ReplyMessage(pub Message);

/// Build a `lettre::Message` from reply parameters.
///
/// When `body_html` is `Some`, the message is `multipart/alternative` with a
/// `text/plain` part first (for clients that don't render HTML) and a
/// `text/html` part second.  When `None`, a simple `text/plain` message is
/// constructed instead.
pub fn build_message(params: &ReplyParams<'_>) -> Result<ReplyMessage> {
    // Parse the From address.  Use a simple "<addr>" form if the display name
    // is empty, otherwise "Name <addr>" — lettre requires a valid RFC 5321 mailbox.
    let from: lettre::message::Mailbox = if params.from_name.is_empty() {
        params.from_address.parse()
            .map_err(|_| anyhow!("Invalid from address: {}", params.from_address))?
    } else {
        format!("{} <{}>", params.from_name, params.from_address)
            .parse()
            .map_err(|_| anyhow!("Invalid from address: {} <{}>", params.from_name, params.from_address))?
    };

    let to: lettre::message::Mailbox = params.to_address
        .parse()
        .map_err(|_| anyhow!("Invalid to address: {}", params.to_address))?;

    let mut builder = Message::builder()
        .from(from)
        .to(to)
        .subject(params.subject);

    if let Some(msg_id) = params.in_reply_to {
        builder = builder.in_reply_to(msg_id.to_string());
    }

    let message = if let Some(html) = params.body_html {
        builder.multipart(
            MultiPart::alternative()
                .singlepart(
                    SinglePart::builder()
                        .header(ContentType::TEXT_PLAIN)
                        .body(params.body_text.to_string()),
                )
                .singlepart(
                    SinglePart::builder()
                        .header(ContentType::TEXT_HTML)
                        .body(html.to_string()),
                ),
        )?
    } else {
        builder.body(params.body_text.to_string())?
    };

    Ok(ReplyMessage(message))
}
