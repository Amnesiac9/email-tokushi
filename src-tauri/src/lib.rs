mod auth;
mod commands;
mod db;
mod graph;
mod imap;
mod smtp;
mod state;
mod sync;
pub mod types;

use std::sync::Arc;
use tauri::Manager;
use tokio::sync::Mutex;

use commands::{auth_commands, draft_commands, flag_commands, imap_commands, prefs_commands, smtp_commands, sync_commands};
use state::AppState;
use sync::SyncManager;
use tauri_plugin_deep_link::DeepLinkExt;

pub fn run() {
    init_tracing();
    // Pin rustls to ring for any dependency that uses the process-default provider.
    let _ = tokio_rustls::rustls::crypto::ring::default_provider().install_default();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            tracing::debug!(args = argv.len(), "single-instance callback");
            // On Linux, the OS launches a new process for deep links — single-instance
            // forwards argv here so we can extract the tokushi:// URL ourselves.
            for arg in &argv {
                if arg.starts_with("tokushi://") {
                    tracing::debug!("deep link forwarded from second instance");
                    handle_deep_link(app, arg);
                    break;
                }
            }
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_deep_link::init())
        .setup(|app| {
            let app_data_dir = app
                .path()
                .app_data_dir()
                .expect("failed to resolve app data dir");

            std::fs::create_dir_all(&app_data_dir)
                .expect("failed to create app data dir");

            let db = tauri::async_runtime::block_on(db::create_pool(&app_data_dir))
                .expect("failed to initialise database");

            let sync_manager = Arc::new(SyncManager::new(db.clone(), app.handle().clone()));

            app.manage(AppState {
                db: db.clone(),
                imap:          Arc::new(imap::pool::ImapPool::new(db.clone())),
                pending_oauth: Arc::new(Mutex::new(None)),
                pending_graph: Arc::new(Mutex::new(None)),
                sync_manager:  sync_manager.clone(),
            });

            // Bootstrap background sync for all accounts (non-blocking)
            tauri::async_runtime::spawn(async move {
                if let Err(e) = sync_manager.start_all().await {
                    tracing::warn!("start_all failed: {}", e);
                }
            });

            // Register custom URI scheme in dev mode (production uses OS registration)
            #[cfg(debug_assertions)]
            app.deep_link().register("tokushi").ok();

            let app_handle = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                let urls = event.urls();
                for url in urls {
                    handle_deep_link(&app_handle, url.as_str());
                }
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            auth_commands::start_oauth,
            auth_commands::list_accounts,
            auth_commands::remove_account,
            auth_commands::request_graph_consent,
            imap_commands::get_folders,
            imap_commands::get_messages,
            imap_commands::get_messages_cached,
            imap_commands::get_message_body,
            imap_commands::get_message_images,
            imap_commands::clear_message_cache,
            smtp_commands::send_reply,
            draft_commands::save_draft,
            draft_commands::delete_draft,
            draft_commands::load_drafts,
            flag_commands::set_message_read,
            flag_commands::set_message_flagged,
            flag_commands::set_message_pinned,
            flag_commands::set_message_completed,
            sync_commands::get_sync_settings_cmd,
            sync_commands::update_sync_settings,
            sync_commands::trigger_sync,
            sync_commands::get_sync_status,
            prefs_commands::get_all_prefs,
            prefs_commands::set_pref,
            prefs_commands::list_message_tags,
            prefs_commands::set_message_tags,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Tokushi");
}

/// Log to stderr.  Override with `RUST_LOG`, e.g. `RUST_LOG=tokushi_lib=trace`.
fn init_tracing() {
    use tracing_subscriber::EnvFilter;
    let default = if cfg!(debug_assertions) { "warn,tokushi_lib=debug" } else { "warn,tokushi_lib=info" };
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}

fn handle_deep_link(app: &tauri::AppHandle, url: &str) {
    tracing::debug!("handling deep link");
    let parsed = match url::Url::parse(url) {
        Ok(u) => u,
        Err(e) => { tracing::warn!("URL parse error: {}", e); return; }
    };

    if parsed.scheme() != "tokushi" {
        tracing::warn!("wrong scheme: {}", parsed.scheme());
        return;
    }

    let mut code = None;
    let mut state_param = None;
    let mut error = None;
    let mut error_description = None;

    for (k, v) in parsed.query_pairs() {
        match k.as_ref() {
            "code"              => code = Some(v.into_owned()),
            "state"             => state_param = Some(v.into_owned()),
            "error"             => error = Some(v.into_owned()),
            "error_description" => error_description = Some(v.into_owned()),
            _ => {}
        }
    }

    let app_state = app.state::<AppState>();
    let pending_oauth_arc = app_state.pending_oauth.clone();
    let pending_graph_arc = app_state.pending_graph.clone();

    tauri::async_runtime::spawn(async move {
        // Route by state prefix: "graph:..." → Graph consent flow; otherwise → new account OAuth.
        let is_graph = state_param.as_deref()
            .map(|s| s.starts_with("graph:"))
            .unwrap_or(false);

        if is_graph {
            let mut guard = pending_graph_arc.lock().await;
            let Some(pending) = guard.take() else {
                tracing::warn!("Graph consent callback but no pending_graph waiter");
                return;
            };

            let result = if let Some(err) = error {
                Err(anyhow::anyhow!("{}: {}", err, error_description.unwrap_or_default()))
            } else if state_param.as_deref() != Some(&pending.expected_state) {
                Err(anyhow::anyhow!("OAuth state mismatch — possible CSRF"))
            } else if let Some(c) = code {
                Ok(c)
            } else {
                Err(anyhow::anyhow!("No code in callback"))
            };

            let _ = pending.tx.send(result);
        } else {
            let mut guard = pending_oauth_arc.lock().await;
            let Some(pending) = guard.take() else {
                tracing::warn!("OAuth callback but no pending_oauth waiter");
                return;
            };

            let result = if let Some(err) = error {
                Err(anyhow::anyhow!(
                    "{}: {}",
                    err,
                    error_description.unwrap_or_default()
                ))
            } else if state_param.as_deref() != Some(&pending.expected_state) {
                Err(anyhow::anyhow!("OAuth state mismatch — possible CSRF"))
            } else if let Some(c) = code {
                Ok(c)
            } else {
                Err(anyhow::anyhow!("No code in callback"))
            };

            let _ = pending.tx.send(result);
        }
    });
}
