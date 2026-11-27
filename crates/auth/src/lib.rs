//! Authentication: OAuth flows, credential sources, and keyring storage.

pub mod keyring_store;
pub mod microsoft;
pub mod password;
pub mod pkce;

pub use keyring_store::KeyringStore;
