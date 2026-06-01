use anyhow::Result;
use keyring::Entry;
use serde::{Deserialize, Serialize};

const SERVICE: &str = "tokushi-mail";

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct StoredTokens {
    /// IMAP / SMTP access token (outlook.office.com resource).
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: i64,
    /// Microsoft Graph access token (graph.microsoft.com resource).
    /// Obtained lazily from the same refresh token; cached here to avoid
    /// a round-trip on every flag write.
    #[serde(default)]
    pub graph_access_token: Option<String>,
    #[serde(default)]
    pub graph_expires_at: Option<i64>,
}

pub async fn store_tokens(account_id: &str, tokens: &StoredTokens) -> Result<()> {
    let key = format!("{account_id}:tokens");
    let json = serde_json::to_string(tokens)?;
    tokio::task::spawn_blocking(move || -> Result<()> {
        let entry = Entry::new(SERVICE, &key)?;
        entry.set_password(&json)?;
        Ok(())
    })
    .await?
}

pub async fn get_tokens(account_id: &str) -> Result<StoredTokens> {
    let key = format!("{account_id}:tokens");
    tokio::task::spawn_blocking(move || -> Result<StoredTokens> {
        let entry = Entry::new(SERVICE, &key)?;
        let json = entry.get_password()?;
        Ok(serde_json::from_str(&json)?)
    })
    .await?
}

pub async fn delete_tokens(account_id: &str) -> Result<()> {
    let key = format!("{account_id}:tokens");
    tokio::task::spawn_blocking(move || -> Result<()> {
        let entry = Entry::new(SERVICE, &key)?;
        entry.delete_credential()?;
        Ok(())
    })
    .await?
}
