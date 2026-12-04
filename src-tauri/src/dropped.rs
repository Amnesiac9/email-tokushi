//! Files dropped on the window from the file manager, where Tauri's own
//! drop handler is on (Linux; Windows turns it off so HTML5 drag and drop
//! works, see `tauri.windows.conf.json`).  There the page never gets the
//! drop, and WebKitGTK only ever gives it the files' addresses anyway, so it
//! couldn't read them.  Tauri reports the paths here; the page, which saw
//! the drag over a draft, asks for "the files just dropped" to be attached
//! to it.  The page never names a path itself.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use specta::Type;
use tauri::{DragDropEvent, Manager, Window, WindowEvent};
use tokushi_core::provider::FileAttachment;
use tokushi_core::types::DraftAttachment;
use tokushi_core::ApiError;

use crate::AppState;

/// How long a drop waits for the page to claim it.
const CLAIM_WITHIN: Duration = Duration::from_secs(30);

/// The last drop's paths, until claimed.
#[derive(Default)]
pub struct DroppedFiles(Mutex<Option<(Vec<PathBuf>, Instant)>>);

impl DroppedFiles {
    /// The paths of a recent drop (once).
    fn take(&self) -> Vec<PathBuf> {
        let last = self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
        last.filter(|(_, at)| at.elapsed() <= CLAIM_WITHIN).map(|(paths, _)| paths).unwrap_or_default()
    }
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if let WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) = event {
        if let Some(dropped) = window.try_state::<DroppedFiles>() {
            *dropped.0.lock().unwrap_or_else(|e| e.into_inner()) = Some((paths.clone(), Instant::now()));
        }
    }
}

#[derive(Debug, Serialize, Type)]
pub struct DroppedAttachments {
    pub added:   Vec<DraftAttachment>,
    /// Files that couldn't be attached, each with why.
    pub skipped: Vec<String>,
}

/// Attach the files just dropped on the window to a draft.
pub async fn attach(state: &AppState, dropped: &DroppedFiles, draft_id: &str) -> Result<DroppedAttachments, ApiError> {
    let mut out = DroppedAttachments { added: Vec::new(), skipped: Vec::new() };
    for path in dropped.take() {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // Not a local file (a link dragged from a browser): nothing to attach.
        if name.is_empty() || !path.exists() {
            continue;
        }
        if path.is_dir() {
            out.skipped.push(format!("{name} (a folder)"));
            continue;
        }
        match tokio::fs::read(&path).await {
            Ok(data) => {
                let file = FileAttachment { name, content_type: content_type(&path).into(), data };
                out.added.push(state.service.add_draft_file(draft_id, file).await?);
            }
            Err(e) => out.skipped.push(format!("{name} ({e})")),
        }
    }
    Ok(out)
}

/// The MIME type for a file's extension (the type the file picker would
/// report for common files).
pub fn content_type(path: &Path) -> &'static str {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "pdf" => "application/pdf",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "odp" => "application/vnd.oasis.opendocument.presentation",
        "rtf" => "application/rtf",
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "htm" | "html" => "text/html",
        "ics" => "text/calendar",
        "vcf" => "text/vcard",
        "json" => "application/json",
        "xml" => "application/xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "heic" => "image/heic",
        "avif" => "image/avif",
        "zip" => "application/zip",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        "gz" => "application/gzip",
        "tar" => "application/x-tar",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "ogg" => "audio/ogg",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "eml" => "message/rfc822",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_types_by_extension() {
        assert_eq!(content_type(Path::new("/home/a/Report.DOCX")), "application/vnd.openxmlformats-officedocument.wordprocessingml.document");
        assert_eq!(content_type(Path::new("photo.jpeg")), "image/jpeg");
        assert_eq!(content_type(Path::new("archive")), "application/octet-stream");
    }

    #[test]
    fn a_drop_is_claimed_once_and_only_while_recent() {
        let dropped = DroppedFiles::default();
        *dropped.0.lock().unwrap() = Some((vec![PathBuf::from("/tmp/a.txt")], Instant::now()));
        assert_eq!(dropped.take(), vec![PathBuf::from("/tmp/a.txt")]);
        assert!(dropped.take().is_empty(), "claimed already");
        let old = Instant::now().checked_sub(CLAIM_WITHIN + Duration::from_secs(1)).unwrap();
        *dropped.0.lock().unwrap() = Some((vec![PathBuf::from("/tmp/b.txt")], old));
        assert!(dropped.take().is_empty(), "too old");
    }
}
