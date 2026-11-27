//! Writing received attachments to disk: Downloads for "Save", a cache
//! folder for "Open" (opened with the default app).

use std::path::{Path, PathBuf};

use tauri::{AppHandle, Manager};
use tokushi_core::{ApiError, ErrorKind};

/// Opened attachments live here (under the app's cache dir) until the next start.
const OPEN_DIR: &str = "attachments";

/// Kinds of file that run code when "opened", so they're only saved.
const RISKY_EXTENSIONS: [&str; 20] = [
    "appimage", "bat", "bin", "cmd", "com", "cpl", "desktop", "exe", "hta", "jar", "js", "jse", "lnk", "msi",
    "ps1", "run", "scr", "sh", "vbs", "wsf",
];

fn io_error(what: &str, e: impl std::fmt::Display) -> ApiError {
    ApiError::new(ErrorKind::Other, format!("{what}: {e}"))
}

/// A file name that can't escape its folder or hide its type: no path
/// separators, control characters or leading dots.
pub fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    let trimmed = cleaned.trim().trim_start_matches('.').trim();
    let mut out: String = trimmed.chars().take(150).collect();
    if out.is_empty() {
        out = "attachment".into();
    }
    out
}

/// Whether opening this file with the default app could run it.
pub fn is_risky(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| RISKY_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// `dir/name`, or `dir/stem (n).ext` if that's taken.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let path = Path::new(name);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    let ext = path.extension().and_then(|e| e.to_str());
    (1..)
        .map(|n| match ext {
            Some(ext) => dir.join(format!("{stem} ({n}).{ext}")),
            None => dir.join(format!("{stem} ({n})")),
        })
        .find(|p| !p.exists())
        .expect("some name is free")
}

/// Save to the Downloads folder; returns the path written.
pub async fn save_to_downloads(app: &AppHandle, name: &str, data: &[u8]) -> Result<PathBuf, ApiError> {
    let dir = app.path().download_dir().map_err(|e| io_error("No Downloads folder", e))?;
    tokio::fs::create_dir_all(&dir).await.map_err(|e| io_error("Couldn't create the Downloads folder", e))?;
    let path = unique_path(&dir, &safe_name(name));
    tokio::fs::write(&path, data).await.map_err(|e| io_error("Couldn't save the file", e))?;
    Ok(path)
}

/// Write to the cache folder (one subfolder per message, so names don't
/// clash) and open with the default app.
pub async fn open_with_default_app(app: &AppHandle, message_id: i64, name: &str, data: &[u8]) -> Result<(), ApiError> {
    use tauri_plugin_opener::OpenerExt;
    let name = safe_name(name);
    if is_risky(&name) {
        return Err(ApiError::invalid("For safety, files like this aren't opened directly. Save it instead."));
    }
    let dir = open_dir(app)?.join(message_id.to_string());
    tokio::fs::create_dir_all(&dir).await.map_err(|e| io_error("Couldn't create a folder for the file", e))?;
    let path = dir.join(&name);
    tokio::fs::write(&path, data).await.map_err(|e| io_error("Couldn't write the file", e))?;
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(|e| io_error("Couldn't open the file", e))
}

fn open_dir(app: &AppHandle) -> Result<PathBuf, ApiError> {
    Ok(app.path().app_cache_dir().map_err(|e| io_error("No cache folder", e))?.join(OPEN_DIR))
}

/// Remove files opened in an earlier session (best effort).
pub fn clear_opened(app: &AppHandle) {
    if let Ok(dir) = open_dir(app) {
        if dir.exists() {
            if let Err(e) = std::fs::remove_dir_all(&dir) {
                tracing::debug!(error = %e, "couldn't clear opened attachments");
            }
        }
    }
}

/// Show a saved file in the file manager.
pub fn reveal(app: &AppHandle, path: &str) -> Result<(), ApiError> {
    use tauri_plugin_opener::OpenerExt;
    app.opener().reveal_item_in_dir(path).map_err(|e| io_error("Couldn't show the file", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_inside_their_folder() {
        assert_eq!(safe_name("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(safe_name(".bashrc"), "bashrc");
        assert_eq!(safe_name("  "), "attachment");
        assert_eq!(safe_name("Q3 report: final?.pdf"), "Q3 report_ final_.pdf");
        assert_eq!(safe_name("a\u{0}b\nc.txt"), "a_b_c.txt");
    }

    #[test]
    fn risky_files_are_recognised() {
        assert!(is_risky("setup.EXE"));
        assert!(is_risky("run.sh"));
        assert!(is_risky("app.desktop"));
        assert!(!is_risky("report.pdf"));
        assert!(!is_risky("noextension"));
    }

    #[test]
    fn taken_names_get_a_number() {
        let dir = std::env::temp_dir().join(format!("tokushi-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.pdf"), b"x").unwrap();
        std::fs::write(dir.join("a (1).pdf"), b"x").unwrap();
        assert_eq!(unique_path(&dir, "a.pdf"), dir.join("a (2).pdf"));
        assert_eq!(unique_path(&dir, "b.pdf"), dir.join("b.pdf"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
