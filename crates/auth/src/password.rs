use std::sync::Arc;

use anyhow::{anyhow, Result};
use async_trait::async_trait;
use tokushi_core::provider::{Credential, CredentialSource};
use tokushi_core::secrets::{password_key, SecretStore};
use tokushi_core::MailError;

/// Password (or app password) kept in the secret store.
pub struct PasswordCredentials {
    account_id: String,
    secrets:    Arc<dyn SecretStore>,
}

impl PasswordCredentials {
    pub fn new(account_id: &str, secrets: Arc<dyn SecretStore>) -> Self {
        Self { account_id: account_id.to_string(), secrets }
    }
}

#[async_trait]
impl CredentialSource for PasswordCredentials {
    async fn credential(&self) -> Result<Credential> {
        let password = self
            .secrets
            .get(&password_key(&self.account_id))
            .await?
            .ok_or_else(|| anyhow!(MailError::Auth("No password saved for this account; enter it again.".into())))?;
        Ok(Credential::Password(password))
    }
}
