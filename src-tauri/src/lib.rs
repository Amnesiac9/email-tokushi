//! Tauri shell: wires the mail core to the webview.  Business logic lives in
//! `crates/core` (see docs/PLAN.md); this crate only adapts it.

mod commands;
mod context_menu;
#[cfg(feature = "demo")]
mod demo;
mod dropped;
mod files;
mod loopback;
mod events;
mod notify;
mod oauth;
mod print;
#[cfg_attr(feature = "demo", allow(dead_code))]
mod providers;
mod spelling;
mod tray;
mod window_state;

use std::sync::Arc;

use tauri::Manager;
use tauri_plugin_deep_link::DeepLinkExt;
use tokushi_core::events::CoreEvent;
use tokushi_core::secrets::SecretStore;
use tokushi_core::service::ProviderFactory;
use tokushi_core::store::Store;
use tokushi_core::{ApiError, MailService};

pub struct AppState {
    pub service:      Arc<MailService>,
    pub flows:        oauth::PendingFlows,
    /// Translation engine and models (`translations/` in the data folder).
    pub translations: tokushi_translate::Translations,
}

/// Commands and types exported to TypeScript.
fn specta() -> tauri_specta::Builder<tauri::Wry> {
    use commands::*;
    tauri_specta::Builder::<tauri::Wry>::new()
        .commands(tauri_specta::collect_commands![
            list_accounts,
            account_presets,
            add_microsoft_account,
            add_password_account,
            reauthorize_microsoft,
            update_password,
            set_account_options,
            set_calendar_url,
            remove_account,
            get_sync_settings,
            update_sync_settings,
            sync_now,
            get_sync_status,
            list_folders,
            list_messages,
            list_conversation,
            list_conversation_drafts,
            edit_server_draft,
            mark_folder_read,
            stop_mark_folder_read,
            create_folder,
            rename_folder,
            move_folder,
            delete_folder,
            get_reply_quote,
            add_draft_attachment,
            attach_dropped_files,
            remove_draft_attachment,
            forward_attachments,
            list_unified_messages,
            get_message_body,
            get_message_images,
            list_message_attachments,
            open_attachment,
            save_attachment,
            show_in_folder,
            load_older_messages,
            set_message_read,
            set_message_flagged,
            set_message_pinned,
            set_message_completed,
            search_mail,
            search_events,
            search_people,
            open_link,
            search_server,
            delete_message,
            report_message,
            undo_delete,
            clear_message_cache,
            load_drafts,
            save_draft,
            set_draft_closed,
            delete_draft,
            trash_draft,
            restore_draft,
            send_message,
            cancel_send,
            reschedule_send,
            list_outbox,
            get_all_prefs,
            set_pref,
            list_message_tags,
            set_message_tags,
            list_tag_definitions,
            create_tag_definition,
            update_tag_definition,
            list_calendars,
            list_calendar_events,
            sync_calendars,
            get_calendar_statuses,
            get_event_details,
            create_event,
            update_event,
            delete_event,
            respond_to_event,
            respond_to_invite,
            get_free_busy,
            suggest_people,
            get_meeting_invite,
            event_from_message,
            read_calendar_file,
            read_attachment_calendar,
            import_events,
            snooze_reminder,
            dismiss_reminder,
            create_calendar,
            rename_calendar,
            delete_calendar,
            detect_language,
            prepare_translation,
            list_translation_languages,
            delete_translation_language,
            check_spelling,
            add_to_dictionary,
            print_document,
            set_window_behavior,
            window_support,
            set_window_theme,
            set_ui_scale,
            set_tray_unread,
            quit_app,
        ])
        .typ::<CoreEvent>()
        .typ::<ApiError>()
        .typ::<notify::OpenRequest>()
        .constant("CORE_EVENT", events::CORE_EVENT)
        .constant("OPEN_EVENT", notify::OPEN_EVENT)
        // Local message ids are SQLite rowids; they stay far below 2^53.
        .dangerously_cast_bigints_to_number()
        // One TS type per Rust type (no separate _Serialize/_Deserialize shapes).
        .disable_serde_phases()
}

/// Regenerate `src/lib/api/bindings.ts`.  The path is absolute: a deep link
/// starts the binary from an arbitrary working directory.
pub fn export_bindings() -> Result<(), String> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/lib/api/bindings.ts");
    specta()
        .export(
            specta_typescript::Typescript::default()
                .header("// Generated by tauri-specta from src-tauri/src/commands.rs. Do not edit."),
            path,
        )
        .map_err(|e| format!("failed to export TypeScript bindings to {path}: {e}"))
}

pub fn run() {
    // WebKitGTK's DMABUF renderer can leave the window blank on Wayland (the
    // page renders but nothing reaches the screen).  Respect an explicit
    // setting either way.
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
    init_tracing();
    tokushi_imap::install_crypto_provider();

    let specta = specta();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            // On Linux the OS starts a second process for a deep link; the
            // plugin forwards its argv here.
            if let Some(url) = argv.iter().find(|a| a.starts_with("tokushi://")) {
                oauth::handle_deep_link(app, url);
            }
            // Also how a window hidden in the tray comes back when there's no tray to click.
            tray::show_main(app);
        }))
        .plugin(tauri_plugin_deep_link::init())
        // In-app updates (Settings → Updates); `plugins.updater` in tauri.conf.json.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(window_state::plugin())
        .manage(tray::WindowBehavior::default())
        .manage(dropped::DroppedFiles::default())
        .on_window_event(|window, event| {
            dropped::on_window_event(window, event);
            // Before the tray hides the window.
            window_state::on_window_event(window, event);
            tray::on_window_event(window, event);
        })
        .invoke_handler(specta.invoke_handler())
        .register_asynchronous_uri_scheme_protocol(TRANSLATIONS_SCHEME, serve_translation_file)
        .setup(move |app| {
            specta.mount_events(app);
            // Only the primary instance gets here (a second process started
            // for a deep link forwards its URL and exits during plugin setup).
            #[cfg(debug_assertions)]
            if let Err(e) = export_bindings() {
                tracing::warn!("{e}");
            }

            files::clear_opened(app.handle());
            let (store, secrets, factory) = open_backend(app)?;
            let service = Arc::new(MailService::new(
                store,
                Arc::new(events::TauriEvents(app.handle().clone())),
                secrets,
                factory,
            ));
            // Settle what the last run left mid-send before the UI can list it.
            let waiting = tauri::async_runtime::block_on(service.recover_outbox());
            let translations = tokushi_translate::Translations::new(app.path().app_data_dir()?.join("translations"));
            app.manage(AppState { service: service.clone(), flows: Default::default(), translations });
            #[cfg(windows)]
            notify::away::start(app.handle());
            tauri::async_runtime::spawn(async move {
                service.start().await;
                service.resume_outbox(waiting);
            });
            tray::setup(app);
            spelling::setup(app);
            context_menu::setup(app);

            // Dev builds register the URL scheme at runtime; installers do it at install time.
            #[cfg(debug_assertions)]
            app.deep_link().register("tokushi").ok();
            #[cfg(all(debug_assertions, target_os = "linux"))]
            dev_desktop_entry(app);
            let handle = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                for url in event.urls() {
                    oauth::handle_deep_link(&handle, url.as_str());
                }
            });
            Ok(())
        })
        .run(context())
        .expect("error while running Tokushi");
}

/// The scheme the translation engine (a worker in the webview) reads its
/// files through: `src/lib/api` builds the URLs with `convertFileSrc`.
const TRANSLATIONS_SCHEME: &str = "tokushi-translations";

/// Serve a downloaded translation file (the path `prepare_translation` gave).
fn serve_translation_file(
    ctx: tauri::UriSchemeContext<'_, tauri::Wry>,
    request: tauri::http::Request<Vec<u8>>,
    responder: tauri::UriSchemeResponder,
) {
    let app = ctx.app_handle().clone();
    let path = percent_decode(request.uri().path().trim_start_matches('/'));
    tauri::async_runtime::spawn(async move {
        let read = match app.try_state::<AppState>() {
            Some(state) => state.translations.read(&path).await,
            None => Err(ApiError::not_found("starting up")),
        };
        let builder = tauri::http::Response::builder().header("Access-Control-Allow-Origin", "*");
        let response = match read {
            Ok(bytes) => {
                let kind = if path.ends_with(".wasm") { "application/wasm" } else { "application/octet-stream" };
                builder.status(200).header("Content-Type", kind).body(bytes)
            }
            Err(e) => {
                tracing::warn!("translation file {path}: {e}");
                builder.status(404).body(Vec::new())
            }
        };
        match response {
            Ok(r) => responder.respond(r),
            Err(e) => tracing::warn!("translation file {path}: {e}"),
        }
    });
}

/// `models%2Ffr-en%2Fvocab.fren.spm` → `models/fr-en/vocab.fren.spm`.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The app's config.  Dev builds (debug: `npm run tauri dev`, `cargo run`)
/// get the identifier `com.tokushi.mail.dev`, and with it their own data
/// folder, webview data and single-instance lock: a dev build's newer
/// database never stops an installed release from starting (it refuses
/// migrations it doesn't know), and both can run at once.  The demo has its
/// own (`tauri.demo.conf.json`).
fn context() -> tauri::Context {
    #[allow(unused_mut)]
    let mut context = tauri::generate_context!();
    #[cfg(all(debug_assertions, not(feature = "demo")))]
    {
        let config = context.config_mut();
        config.identifier = format!("{}.dev", config.identifier);
    }
    context
}

/// The database, secret store and mail providers: the real ones, or the
/// demo's (`npm run demo`).
fn open_backend(app: &tauri::App) -> anyhow::Result<(Store, Arc<dyn SecretStore>, Arc<dyn ProviderFactory>)> {
    #[cfg(feature = "demo")]
    return demo::open(app);
    #[cfg(not(feature = "demo"))]
    {
        let data_dir = app.path().app_data_dir()?;
        std::fs::create_dir_all(&data_dir)?;
        private_dir(&data_dir);
        let store = tauri::async_runtime::block_on(Store::open(&data_dir))?;
        let secrets: Arc<dyn SecretStore> = Arc::new(tokushi_auth::KeyringStore);
        let factory = Arc::new(providers::Providers { secrets: secrets.clone() });
        Ok((store, secrets, factory))
    }
}

/// The data folder (mail, and the webview's cache of remote images) is
/// readable only by you.  Windows' per-user AppData already is.
#[cfg(not(feature = "demo"))]
fn private_dir(dir: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)) {
            tracing::warn!("couldn't make {} private: {e}", dir.display());
        }
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// Desktop docks (GNOME on Wayland especially) take a window's icon from the
/// `.desktop` entry matching its app id, not from the window.  An installed
/// package ships one; a dev build writes its own, pointing at the repo icon.
#[cfg(all(debug_assertions, target_os = "linux"))]
fn dev_desktop_entry(app: &tauri::App) {
    let (Ok(dir), Ok(exe)) = (app.path().data_dir(), std::env::current_exe()) else { return };
    let icon = concat!(env!("CARGO_MANIFEST_DIR"), "/icons/icon.png");
    // Found through its file name, which matches the window's app id (the
    // binary name).  No `StartupWMClass`: an installed Tokushi.desktop claims
    // that, and should win when both exist.
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Tokushi (dev)\nExec=\"{}\"\nIcon={icon}\n\
         Terminal=false\nNoDisplay=true\n",
        exe.display()
    );
    let path = dir.join("applications/tokushi.desktop");
    // Rewriting an unchanged file would still make the desktop rescan its apps.
    if std::fs::read_to_string(&path).ok().as_deref() != Some(entry.as_str()) {
        let _ = std::fs::create_dir_all(dir.join("applications"));
        if let Err(e) = std::fs::write(&path, entry) {
            tracing::warn!("couldn't write {}: {e}", path.display());
        }
    }
}

/// Log to stderr.  Override with `RUST_LOG`, e.g. `RUST_LOG=tokushi=trace`.
fn init_tracing() {
    use tracing_subscriber::EnvFilter;
    let default = if cfg!(debug_assertions) {
        "warn,tokushi_lib=debug,tokushi_core=debug,tokushi_imap=debug,tokushi_auth=debug,tokushi_caldav=debug"
    } else {
        "warn,tokushi_lib=info,tokushi_core=info,tokushi_imap=info,tokushi_auth=info,tokushi_caldav=info"
    };
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default));
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}

#[cfg(test)]
mod tests {
    /// Keeps `src/lib/api/bindings.ts` in sync: `cargo test -p tokushi export_bindings`.
    #[test]
    fn export_bindings() {
        super::export_bindings().unwrap();
    }

    #[test]
    fn decodes_translation_paths() {
        assert_eq!(super::percent_decode("models%2Ffr-en%2Fvocab.fren.spm"), "models/fr-en/vocab.fren.spm");
        assert_eq!(super::percent_decode("engine/x.wasm"), "engine/x.wasm");
        assert_eq!(super::percent_decode("a%2"), "a%2");
        assert_eq!(super::percent_decode("a%zz"), "a%zz");
    }
}
