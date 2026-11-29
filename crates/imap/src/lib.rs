//! IMAP + SMTP implementation of [`tokushi_core::provider::MailProvider`].
//! Serves Gmail, Zoho and generic IMAP servers (Outlook uses Graph).

mod conn;
mod folders;
mod idle;
mod keywords;
mod parse;
mod pool;
mod provider;
mod smtp;
mod sync;
mod utf7;

pub use conn::tls_config;
pub use provider::ImapProvider;

/// Make ring the process-wide rustls provider for any dependency that uses
/// the default (reqwest, lettre).  Safe to call more than once.
pub fn install_crypto_provider() {
    let _ = tokio_rustls::rustls::crypto::ring::default_provider().install_default();
}
