//! Demo mode (`npm run demo`): fictional accounts (crates/demo) in a
//! database of their own, with secrets kept in memory.  Built only with the
//! `demo` feature, and only into dev builds.

#[cfg(not(debug_assertions))]
compile_error!("the demo feature is for dev builds only (`npm run demo`), never a release");

use std::sync::Arc;

use anyhow::{ensure, Result};
use tauri::Manager;
use tokushi_core::secrets::SecretStore;
use tokushi_core::service::ProviderFactory;
use tokushi_core::store::Store;
use tokushi_demo::{DemoFactory, MemorySecrets};

/// Set by `src-tauri/tauri.demo.conf.json`; gives the demo its own data folder.
const IDENTIFIER: &str = "com.tokushi.mail.demo";

pub fn open(app: &tauri::App) -> Result<(Store, Arc<dyn SecretStore>, Arc<dyn ProviderFactory>)> {
    // Without the demo identifier this would be the real app's data.
    let identifier = &app.config().identifier;
    ensure!(identifier == IDENTIFIER, "demo mode needs the identifier {IDENTIFIER} (got {identifier}); start it with `npm run demo`");
    let dir = app.path().app_data_dir()?;
    if std::env::var_os("TOKUSHI_DEMO_RESET").is_some() && dir.ends_with(IDENTIFIER) && dir.exists() {
        tracing::info!(dir = %dir.display(), "resetting the demo's data");
        std::fs::remove_dir_all(&dir)?;
    }
    std::fs::create_dir_all(&dir)?;
    let store = tauri::async_runtime::block_on(Store::open(&dir))?;
    tauri::async_runtime::block_on(tokushi_demo::seed(&store))?;
    Ok((store, Arc::new(MemorySecrets::default()), Arc::new(DemoFactory)))
}
