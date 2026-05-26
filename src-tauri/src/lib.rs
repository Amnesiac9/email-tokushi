mod auth;
mod commands;
mod db;
mod imap;
mod state;
pub mod types;

use std::{collections::HashMap, sync::Arc};
use tauri::Manager;
use tokio::sync::Mutex;

use commands::{auth_commands, imap_commands};
use state::AppState;

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .setup(|app| {
            let app_data_dir = app
                .path()
                .app_data_dir()
                .expect("failed to resolve app data dir");

            std::fs::create_dir_all(&app_data_dir)
                .expect("failed to create app data dir");

            let db = tauri::async_runtime::block_on(db::create_pool(&app_data_dir))
                .expect("failed to initialise database");

            app.manage(AppState {
                db,
                imap_sessions: Arc::new(Mutex::new(HashMap::new())),
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            auth_commands::start_oauth,
            auth_commands::list_accounts,
            auth_commands::remove_account,
            imap_commands::get_folders,
            imap_commands::get_messages,
            imap_commands::get_message_body,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Tokushi");
}
