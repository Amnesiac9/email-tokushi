//! [`SecretStore`] backed by the system keyring (Secret Service on Linux).

use anyhow::Result;
use async_trait::async_trait;
use keyring::Entry;
use tokushi_core::secrets::SecretStore;

const SERVICE: &str = "tokushi-mail";

pub struct KeyringStore;

#[async_trait]
impl SecretStore for KeyringStore {
    async fn get(&self, key: &str) -> Result<Option<String>> {
        let key = key.to_string();
        tokio::task::spawn_blocking(move || match Entry::new(SERVICE, &key)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.into()),
        })
        .await?
    }

    async fn set(&self, key: &str, value: &str) -> Result<()> {
        let (key, value) = (key.to_string(), value.to_string());
        tokio::task::spawn_blocking(move || Ok(Entry::new(SERVICE, &key)?.set_password(&value)?)).await?
    }

    async fn delete(&self, key: &str) -> Result<()> {
        let key = key.to_string();
        tokio::task::spawn_blocking(move || match Entry::new(SERVICE, &key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.into()),
        })
        .await?
    }
}
