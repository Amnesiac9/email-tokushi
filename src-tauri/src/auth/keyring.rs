use anyhow::Result;
use keyring::Entry;
use serde::{Deserialize, Serialize};

const SERVICE: &str = "tokushi-mail";

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct StoredTokens {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: i64, // Unix timestamp
}

pub fn store_tokens(account_id: &str, tokens: &StoredTokens) -> Result<()> {
    let entry = Entry::new(SERVICE, &format!("{account_id}:tokens"))?;
    entry.set_password(&serde_json::to_string(tokens)?)?;
    Ok(())
}

pub fn get_tokens(account_id: &str) -> Result<StoredTokens> {
    let entry = Entry::new(SERVICE, &format!("{account_id}:tokens"))?;
    let json = entry.get_password()?;
    Ok(serde_json::from_str(&json)?)
}

pub fn delete_tokens(account_id: &str) -> Result<()> {
    let entry = Entry::new(SERVICE, &format!("{account_id}:tokens"))?;
    entry.delete_credential()?;
    Ok(())
}
