//! Chooses the provider implementation for each account.

use std::sync::Arc;

use tokushi_auth::microsoft::MicrosoftCredentials;
use tokushi_auth::password::PasswordCredentials;
use tokushi_core::account::{Account, AuthKind, ProviderKind};
use tokushi_core::provider::{CredentialSource, MailProvider};
use tokushi_core::secrets::SecretStore;
use tokushi_core::service::ProviderFactory;
use tokushi_graph::GraphProvider;
use tokushi_imap::ImapProvider;

pub struct Providers {
    pub secrets: Arc<dyn SecretStore>,
}

impl ProviderFactory for Providers {
    fn create(&self, account: &Account) -> anyhow::Result<Arc<dyn MailProvider>> {
        let credentials: Arc<dyn CredentialSource> = match account.config.auth {
            AuthKind::Microsoft => Arc::new(MicrosoftCredentials::new(&account.id, self.secrets.clone())),
            AuthKind::Password  => Arc::new(PasswordCredentials::new(&account.id, self.secrets.clone())),
        };
        // Outlook / Microsoft 365 uses Microsoft Graph; everything else IMAP + SMTP.
        Ok(match account.provider {
            ProviderKind::Outlook => Arc::new(GraphProvider::new(credentials)),
            _ => Arc::new(ImapProvider::new(account.config.clone(), credentials)),
        })
    }
}
