//! On-device translation for Tokushi: which language a message is in
//! ([`detect`]), and the Firefox Translations engine and models that
//! translate it in the webview ([`models`]).  No Tauri here.

pub mod detect;
pub mod models;

pub use detect::detect;
pub use models::{DownloadedLanguage, ModelFiles, TranslationFiles, Translations};
