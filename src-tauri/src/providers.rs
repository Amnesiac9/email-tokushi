//! Chooses the provider implementation for each account.

use std::sync::Arc;

use tokushi_auth::microsoft::MicrosoftCredentials;
use tokushi_auth::password::PasswordCredentials;
use tokushi_core::account::{Account, AuthKind};
use tokushi_core::provider::{CredentialSource, MailProvider};
use tokushi_core::secrets::SecretStore;
use tokushi_core::service::ProviderFactory;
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
        // Every provider kind uses IMAP/SMTP for now.  Phase 5 (docs/PLAN.md)
        // routes ProviderKind::Outlook to the Microsoft Graph provider here.
        Ok(Arc::new(ImapProvider::new(account.config.clone(), credentials)))
    }
}
