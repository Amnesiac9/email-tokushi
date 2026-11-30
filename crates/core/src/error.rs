use serde::{Deserialize, Serialize};
use specta::Type;

/// Errors providers raise to tell callers *what kind* of failure happened.
/// Wrap them in `anyhow::Error`; [`ApiError::from`] finds them in the chain.
#[derive(Debug, thiserror::Error)]
pub enum MailError {
    /// Credentials rejected or expired; the user must sign in again.
    #[error("{0}")]
    Auth(String),
    /// Server unreachable, connection dropped, or timed out.
    #[error("{0}")]
    Network(String),
    /// The message or folder no longer exists on the server.
    #[error("{0}")]
    NotFound(String),
    /// The request can't be satisfied as given (bad input, unsupported operation).
    #[error("{0}")]
    Invalid(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    Auth,
    Network,
    NotFound,
    Invalid,
    Other,
}

/// Error returned by every frontend-facing operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ApiError {
    pub kind:    ErrorKind,
    pub message: String,
}

impl ApiError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::NotFound, message)
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Invalid, message)
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ApiError {}

/// Find the first [`MailError`] in an error chain.
pub fn mail_error_kind(e: &anyhow::Error) -> Option<ErrorKind> {
    let kind = |m: &MailError| match m {
        MailError::Auth(_)     => ErrorKind::Auth,
        MailError::Network(_)  => ErrorKind::Network,
        MailError::NotFound(_) => ErrorKind::NotFound,
        MailError::Invalid(_)  => ErrorKind::Invalid,
    };
    if let Some(m) = e.downcast_ref::<MailError>() {
        return Some(kind(m));
    }
    if let Some(api) = e.downcast_ref::<ApiError>() {
        return Some(api.kind);
    }
    e.chain().find_map(|c| c.downcast_ref::<MailError>().map(kind))
}

impl From<anyhow::Error> for ApiError {
    fn from(e: anyhow::Error) -> Self {
        let kind = mail_error_kind(&e).unwrap_or(ErrorKind::Other);
        // `{:#}` includes the context chain ("UID STORE failed: connection lost").
        Self { kind, message: format!("{e:#}") }
    }
}

impl From<sqlx::Error> for ApiError {
    fn from(e: sqlx::Error) -> Self {
        Self::new(ErrorKind::Other, format!("database error: {e}"))
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    #[test]
    fn classifies_mail_errors_through_context() {
        let e = Err::<(), _>(MailError::Auth("token expired".into()))
            .context("refreshing token")
            .unwrap_err();
        let api = ApiError::from(e);
        assert_eq!(api.kind, ErrorKind::Auth);
        assert!(api.message.contains("token expired"));

        let api = ApiError::from(anyhow::anyhow!("boom"));
        assert_eq!(api.kind, ErrorKind::Other);
    }
}
