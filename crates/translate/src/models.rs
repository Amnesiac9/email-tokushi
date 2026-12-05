//! The translation engine and language models, downloaded when first needed.
//!
//! They're Firefox's: Mozilla publishes the Bergamot engine (WebAssembly) and
//! a model per language pair, to and from English, in Remote Settings.  Each
//! file is checked against the SHA-256 in its record, unpacked (zstd) and
//! kept in the data folder:
//!
//! ```text
//! translations/
//!   catalog.json                 Remote Settings records, refreshed daily when needed
//!   engine/manifest.json         the engine's version and file
//!   engine/bergamot-translator-4.0.wasm
//!   models/fr-en/manifest.json   written last: the pair is complete
//!   models/fr-en/model.fren.intgemm.alphas.bin, lex.50.50.fren.s2t.bin, vocab.fren.spm
//! ```
//!
//! The webview's engine (`public/bergamot/worker.js`) reads them through the
//! app; nothing here runs a model, and no email text is sent anywhere.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use specta::Type;
use tokushi_core::{ApiError, ErrorKind};
use tokio::sync::Mutex;

const SERVER: &str = "https://firefox.settings.services.mozilla.com/v1/";
const MODELS_COLLECTION: &str = "translations-models-v2";
const ENGINE_COLLECTION: &str = "translations-wasm-v2";

/// The engine's major version that `public/bergamot/bergamot-translator.js`
/// (Firefox's glue for it) was built for.  Firefox calls it
/// `BERGAMOT_MAJOR_VERSION`.
const ENGINE_MAJOR: u32 = 4;

/// Model versions that engine reads (Firefox's
/// `LANGUAGE_MODEL_MAJOR_VERSION_MIN` / `_MAX`).
const MODEL_MAJOR: u32 = 3;

/// The catalog is fetched again after this, when a download needs it.
const CATALOG_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// No overall limit: a 40 MB model on a slow line takes a while.
const READ_TIMEOUT: Duration = Duration::from_secs(60);

type Res<T> = Result<T, ApiError>;

/// What the engine loads to translate from one language to another.  Paths
/// are relative to the store; the app serves them (`Translations::read`).
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct TranslationFiles {
    /// The engine (WebAssembly).
    pub engine: String,
    /// One model, or two through English (French → English → German).
    pub models: Vec<ModelFiles>,
}

/// One language pair's model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct ModelFiles {
    pub from:      String,
    pub to:        String,
    pub model:     String,
    /// The shortlist (speeds up translation); some models have none.
    pub lex:       Option<String>,
    /// One shared vocabulary, or the source language's then the target's.
    pub vocab:     Vec<String>,
    /// How the model is quantised, for the engine's `gemm-precision`.
    pub precision: String,
}

/// Models kept for a language (both directions, to and from English).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
pub struct DownloadedLanguage {
    pub language: String,
    pub bytes:    u64,
}

/// Downloads, keeps and serves the engine and models.
pub struct Translations {
    dir:  PathBuf,
    http: reqwest::Client,
    /// One download (or delete) at a time.
    lock: Mutex<()>,
}

// ── Remote Settings records ──────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Attachment {
    hash:     String,
    size:     u64,
    location: String,
    #[serde(default)]
    filename: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    name:              String,
    version:           String,
    #[serde(default, rename = "fileType")]
    file_type:         String,
    #[serde(default, rename = "sourceLanguage")]
    source:            String,
    #[serde(default, rename = "targetLanguage")]
    target:            String,
    #[serde(default)]
    filter_expression: Option<String>,
    attachment:        Attachment,
    #[serde(default, rename = "decompressedHash")]
    decompressed_hash: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Catalog {
    /// Unix seconds.
    fetched:  u64,
    base_url: String,
    models:   Vec<Record>,
    engine:   Vec<Record>,
}

#[derive(Debug, Serialize, Deserialize)]
struct EngineManifest {
    version: String,
    file:    String,
}

#[derive(Debug, Serialize, Deserialize)]
struct ModelManifest {
    version: String,
    files:   ModelFiles,
}

/// A file to fetch: its record, and where it goes (relative to the store).
struct Job {
    record: Record,
    path:   String,
}

impl Translations {
    /// A store in `dir` (created when something is downloaded).
    pub fn new(dir: PathBuf) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(concat!("Tokushi/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            .build()
            .expect("HTTP client");
        Self { dir, http, lock: Mutex::new(()) }
    }

    /// The engine and models to translate `from` → `to`, downloading what
    /// isn't here yet.  `progress(done, total)` reports downloaded bytes.
    pub async fn prepare(&self, from: &str, to: &str, progress: &(dyn Fn(u64, u64) + Send + Sync)) -> Res<TranslationFiles> {
        let pairs = route(from, to)?;
        let _guard = self.lock.lock().await;

        let mut engine = self.local_engine().await;
        let mut models: Vec<Option<ModelFiles>> = Vec::new();
        for (f, t) in &pairs {
            models.push(self.local_model(f, t).await);
        }
        if engine.is_none() || models.iter().any(Option::is_none) {
            let catalog = self.catalog().await?;
            let mut jobs = Vec::new();
            let engine_record = match &engine {
                Some(_) => None,
                None => {
                    let record = pick_engine(&catalog.engine)
                        .ok_or_else(|| ApiError::new(ErrorKind::Other, "Mozilla doesn't offer a translation engine this version of Tokushi can run."))?;
                    let file = format!("bergamot-translator-{}.wasm", safe_component(&record.version)?);
                    jobs.push(Job { record: record.clone(), path: format!("engine/{file}") });
                    Some((record.version.clone(), file))
                }
            };
            let mut new_models = Vec::new();
            for (i, (f, t)) in pairs.iter().enumerate() {
                if models[i].is_some() {
                    continue;
                }
                let (version, records) = pick_model(&catalog.models, f, t).ok_or_else(|| {
                    ApiError::invalid(format!("There's no model to translate from {f} to {t}."))
                })?;
                let files = model_files(f, t, &records)?;
                for r in records {
                    let path = format!("models/{f}-{t}/{}", safe_component(&r.name)?);
                    jobs.push(Job { record: r, path });
                }
                new_models.push((i, version, files));
            }

            self.download(&catalog.base_url, &jobs, progress).await?;

            // Manifests last: a pair (or the engine) counts once all its files are in.
            if let Some((version, file)) = engine_record {
                self.write_json("engine/manifest.json", &EngineManifest { version, file: file.clone() }).await?;
                engine = Some(format!("engine/{file}"));
            }
            for (i, version, files) in new_models {
                let (f, t) = &pairs[i];
                self.write_json(&format!("models/{f}-{t}/manifest.json"), &ModelManifest { version, files: files.clone() })
                    .await?;
                models[i] = Some(files);
            }
        }

        Ok(TranslationFiles {
            engine: engine.expect("engine is here"),
            models: models.into_iter().map(|m| m.expect("model is here")).collect(),
        })
    }

    /// A downloaded file's bytes, by the path `prepare` gave.
    pub async fn read(&self, path: &str) -> Res<Vec<u8>> {
        let full = self.resolve(path)?;
        tokio::fs::read(&full).await.map_err(|e| ApiError::not_found(format!("{path}: {e}")))
    }

    /// Languages with models here, and the space they take.
    pub async fn downloaded(&self) -> Res<Vec<DownloadedLanguage>> {
        let mut out: Vec<DownloadedLanguage> = Vec::new();
        let Ok(mut dirs) = tokio::fs::read_dir(self.dir.join("models")).await else { return Ok(out) };
        while let Ok(Some(entry)) = dirs.next_entry().await {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some((f, t)) = split_pair(&name) else { continue };
            if !entry.path().join("manifest.json").exists() {
                continue;
            }
            let language = if f == "en" { t } else { f };
            let bytes = dir_size(&entry.path()).await;
            match out.iter_mut().find(|d| d.language == language) {
                Some(d) => d.bytes += bytes,
                None => out.push(DownloadedLanguage { language, bytes }),
            }
        }
        out.sort_by(|a, b| a.language.cmp(&b.language));
        Ok(out)
    }

    /// Delete a language's models, or (`None`) everything downloaded.
    pub async fn delete(&self, language: Option<&str>) -> Res<()> {
        let _guard = self.lock.lock().await;
        let dirs = match language {
            None => vec![self.dir.clone()],
            Some(lang) => {
                let lang = safe_language(lang)?;
                vec![self.dir.join(format!("models/{lang}-en")), self.dir.join(format!("models/en-{lang}"))]
            }
        };
        for dir in dirs {
            match tokio::fs::remove_dir_all(&dir).await {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(io_error("delete", &dir, e)),
            }
        }
        Ok(())
    }

    // ── Local state ──────────────────────────────────────────────────────────

    async fn local_engine(&self) -> Option<String> {
        let manifest: EngineManifest = self.read_json("engine/manifest.json").await?;
        let path = format!("engine/{}", manifest.file);
        self.dir.join(&path).is_file().then_some(path)
    }

    async fn local_model(&self, from: &str, to: &str) -> Option<ModelFiles> {
        let manifest: ModelManifest = self.read_json(&format!("models/{from}-{to}/manifest.json")).await?;
        let files = manifest.files;
        let all_here = std::iter::once(&files.model)
            .chain(files.lex.iter())
            .chain(files.vocab.iter())
            .all(|p| self.dir.join(p).is_file());
        all_here.then_some(files)
    }

    async fn read_json<T: serde::de::DeserializeOwned>(&self, path: &str) -> Option<T> {
        let bytes = tokio::fs::read(self.dir.join(path)).await.ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    async fn write_json<T: Serialize>(&self, path: &str, value: &T) -> Res<()> {
        let bytes = serde_json::to_vec_pretty(value).map_err(|e| ApiError::new(ErrorKind::Other, e.to_string()))?;
        self.write_file(path, &bytes).await
    }

    /// Write through a temporary file, so a cut-off write never looks complete.
    async fn write_file(&self, path: &str, bytes: &[u8]) -> Res<()> {
        let full = self.dir.join(path);
        if let Some(parent) = full.parent() {
            tokio::fs::create_dir_all(parent).await.map_err(|e| io_error("create", parent, e))?;
        }
        let part = full.with_extension("part");
        tokio::fs::write(&part, bytes).await.map_err(|e| io_error("write", &part, e))?;
        tokio::fs::rename(&part, &full).await.map_err(|e| io_error("write", &full, e))
    }

    /// A served path, checked to stay inside the store.
    fn resolve(&self, path: &str) -> Res<PathBuf> {
        let parts: Vec<&str> = path.split('/').collect();
        let ok = match parts.as_slice() {
            ["engine", file] => is_safe(file),
            ["models", pair, file] => is_safe(pair) && is_safe(file),
            _ => false,
        };
        if !ok {
            return Err(ApiError::invalid(format!("Not a translation file: {path}")));
        }
        Ok(self.dir.join(path))
    }

    // ── Downloads ────────────────────────────────────────────────────────────

    /// The Remote Settings records: the saved copy while it's fresh, else
    /// fetched (or the saved copy, however old, when that fails).
    async fn catalog(&self) -> Res<Catalog> {
        let saved: Option<Catalog> = self.read_json("catalog.json").await;
        if let Some(c) = &saved {
            if now().saturating_sub(c.fetched) < CATALOG_MAX_AGE.as_secs() {
                return Ok(saved.unwrap());
            }
        }
        match self.fetch_catalog().await {
            Ok(c) => {
                if let Err(e) = self.write_json("catalog.json", &c).await {
                    tracing::warn!("couldn't save the translations catalog: {e}");
                }
                Ok(c)
            }
            Err(e) => match saved {
                Some(c) => {
                    tracing::warn!("using the saved translations catalog: {e}");
                    Ok(c)
                }
                None => Err(e),
            },
        }
    }

    async fn fetch_catalog(&self) -> Res<Catalog> {
        #[derive(Deserialize)]
        struct Root {
            capabilities: Capabilities,
        }
        #[derive(Deserialize)]
        struct Capabilities {
            attachments: Attachments,
        }
        #[derive(Deserialize)]
        struct Attachments {
            base_url: String,
        }
        #[derive(Deserialize)]
        struct Records {
            data: Vec<serde_json::Value>,
        }

        let root: Root = self.get_json(SERVER).await?;
        let records = |collection: &str| format!("{SERVER}buckets/main/collections/{collection}/records");
        let parse = |r: Records| r.data.into_iter().filter_map(|v| serde_json::from_value::<Record>(v).ok()).collect();
        let models: Records = self.get_json(&records(MODELS_COLLECTION)).await?;
        let engine: Records = self.get_json(&records(ENGINE_COLLECTION)).await?;
        Ok(Catalog { fetched: now(), base_url: root.capabilities.attachments.base_url, models: parse(models), engine: parse(engine) })
    }

    async fn get_json<T: serde::de::DeserializeOwned>(&self, url: &str) -> Res<T> {
        let resp = self.http.get(url).send().await.and_then(|r| r.error_for_status()).map_err(net_error)?;
        resp.json().await.map_err(net_error)
    }

    async fn download(&self, base_url: &str, jobs: &[Job], progress: &(dyn Fn(u64, u64) + Send + Sync)) -> Res<()> {
        let total: u64 = jobs.iter().map(|j| j.record.attachment.size).sum();
        let mut done = 0u64;
        let mut reported = 0u64;
        progress(0, total);
        for job in jobs {
            let a = &job.record.attachment;
            let url = format!("{}/{}", base_url.trim_end_matches('/'), a.location.trim_start_matches('/'));
            let mut resp = self.http.get(&url).send().await.and_then(|r| r.error_for_status()).map_err(net_error)?;
            let mut data = Vec::with_capacity(a.size as usize);
            while let Some(chunk) = resp.chunk().await.map_err(net_error)? {
                data.extend_from_slice(&chunk);
                done += chunk.len() as u64;
                // About every 1%, so the UI isn't flooded.
                if done - reported >= total / 100 {
                    reported = done;
                    progress(done.min(total), total);
                }
            }
            let record = job.record.clone();
            let bytes = tokio::task::spawn_blocking(move || unpack(&record, data))
                .await
                .map_err(|e| ApiError::new(ErrorKind::Other, e.to_string()))??;
            self.write_file(&job.path, &bytes).await?;
        }
        progress(total, total);
        Ok(())
    }
}

/// Check a downloaded attachment and unpack it.
fn unpack(record: &Record, data: Vec<u8>) -> Res<Vec<u8>> {
    let corrupt = || ApiError::new(ErrorKind::Network, format!("{} didn't download correctly. Try again.", record.name));
    if hex_sha256(&data) != record.attachment.hash.to_ascii_lowercase() {
        return Err(corrupt());
    }
    if !record.attachment.filename.ends_with(".zst") && !record.attachment.location.ends_with(".zst") {
        return Ok(data);
    }
    let mut out = Vec::new();
    let mut decoder = ruzstd::decoding::StreamingDecoder::new(data.as_slice()).map_err(|_| corrupt())?;
    std::io::Read::read_to_end(&mut decoder, &mut out).map_err(|_| corrupt())?;
    if let Some(hash) = &record.decompressed_hash {
        if hex_sha256(&out) != hash.to_ascii_lowercase() {
            return Err(corrupt());
        }
    }
    Ok(out)
}

// ── Choosing records (as Firefox does) ───────────────────────────────────────

/// The language pairs a translation goes through: English is the hub.
fn route(from: &str, to: &str) -> Res<Vec<(String, String)>> {
    let (from, to) = (safe_language(from)?, safe_language(to)?);
    if from == to {
        return Err(ApiError::invalid("The message is already in that language."));
    }
    Ok(if from == "en" || to == "en" {
        vec![(from.to_string(), to.to_string())]
    } else {
        vec![(from.to_string(), "en".to_string()), ("en".to_string(), to.to_string())]
    })
}

/// The newest engine of the major version the glue was built for.
fn pick_engine(records: &[Record]) -> Option<&Record> {
    records
        .iter()
        .filter(|r| r.name == "bergamot-translator" && applies(r.filter_expression.as_deref()))
        .filter_map(|r| version(&r.version).filter(|v| v[0] == ENGINE_MAJOR).map(|v| (v, r)))
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, r)| r)
}

/// A pair's newest model version and every record of that version.
fn pick_model(records: &[Record], from: &str, to: &str) -> Option<(String, Vec<Record>)> {
    let usable: Vec<&Record> = records
        .iter()
        .filter(|r| r.source == from && r.target == to && applies(r.filter_expression.as_deref()))
        .filter(|r| version(&r.version).is_some_and(|v| v[0] == MODEL_MAJOR))
        .collect();
    let best = usable
        .iter()
        .filter(|r| r.file_type == "model")
        .max_by(|a, b| version(&a.version).cmp(&version(&b.version)))?
        .version
        .clone();
    let files: Vec<Record> = usable.into_iter().filter(|r| r.version == best).cloned().collect();
    Some((best, files))
}

/// Where a pair's files go, and which is which.
fn model_files(from: &str, to: &str, records: &[Record]) -> Res<ModelFiles> {
    let path = |r: &Record| -> Res<String> { Ok(format!("models/{from}-{to}/{}", safe_component(&r.name)?)) };
    let of = |kind: &str| records.iter().find(|r| r.file_type == kind);
    let missing = || ApiError::new(ErrorKind::Other, format!("The {from}–{to} model is incomplete on Mozilla's server."));
    let model = of("model").ok_or_else(missing)?;
    let vocab = match (of("vocab"), of("srcvocab"), of("trgvocab")) {
        (Some(v), _, _) => vec![path(v)?],
        (None, Some(s), Some(t)) => vec![path(s)?, path(t)?],
        _ => return Err(missing()),
    };
    Ok(ModelFiles {
        from:      from.to_string(),
        to:        to.to_string(),
        model:     path(model)?,
        lex:       of("lex").map(path).transpose()?,
        vocab,
        precision: if model.name.ends_with("intgemm8.bin") { "int8shiftAll" } else { "int8shiftAlphaAll" }.to_string(),
    })
}

/// Whether a record's JEXL filter holds for a desktop release build.  Only
/// the forms Mozilla uses here are understood (`env.appinfo.OS` and
/// `env.channel` compared with `==` / `!=`, joined by `||` / `&&`); anything
/// else is taken as not for us.
fn applies(filter: Option<&str>) -> bool {
    let filter = filter.unwrap_or("").trim();
    if filter.is_empty() {
        return true;
    }
    let os = if cfg!(windows) { "WINNT" } else if cfg!(target_os = "macos") { "Darwin" } else { "Linux" };
    let term = |t: &str| -> Option<bool> {
        let (lhs, op, rhs) = if let Some((l, r)) = t.split_once("!=") {
            (l, "!=", r)
        } else {
            let (l, r) = t.split_once("==")?;
            (l, "==", r)
        };
        let value = rhs.trim().trim_matches(|c| c == '\'' || c == '"');
        let actual = match lhs.trim() {
            "env.appinfo.OS" => os,
            "env.channel" => "release",
            _ => return None,
        };
        Some((actual == value) == (op == "=="))
    };
    filter.split("||").any(|clause| clause.split("&&").all(|t| term(t.trim()).unwrap_or(false)))
}

/// `3.1` → `[3, 1]`.  Pre-releases (`3.0a1`) are `None`: they're for Nightly.
fn version(v: &str) -> Option<Vec<u32>> {
    v.split('.').map(|p| p.parse().ok()).collect::<Option<Vec<u32>>>().filter(|v| !v.is_empty())
}

// ── Helpers ──────────────────────────────────────────────────────────────────

/// Split a pair folder name (`fr-en`, `zh-Hans-en`, `en-zh-Hant`).
fn split_pair(name: &str) -> Option<(String, String)> {
    if let Some(rest) = name.strip_prefix("en-") {
        return Some(("en".into(), rest.into()));
    }
    name.strip_suffix("-en").map(|f| (f.into(), "en".into()))
}

fn is_safe(part: &str) -> bool {
    !part.is_empty() && !part.starts_with('.') && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn safe_component(part: &str) -> Res<&str> {
    if is_safe(part) {
        Ok(part)
    } else {
        Err(ApiError::new(ErrorKind::Other, format!("Unexpected file name from Mozilla's server: {part}")))
    }
}

fn safe_language(code: &str) -> Res<&str> {
    let ok = (2..=12).contains(&code.len()) && code.chars().all(|c| c.is_ascii_alphabetic() || c == '-') && !code.starts_with('-');
    if ok {
        Ok(code)
    } else {
        Err(ApiError::invalid(format!("Not a language code: {code}")))
    }
}

fn hex_sha256(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

async fn dir_size(dir: &Path) -> u64 {
    let mut total = 0;
    if let Ok(mut entries) = tokio::fs::read_dir(dir).await {
        while let Ok(Some(e)) = entries.next_entry().await {
            if let Ok(meta) = e.metadata().await {
                if meta.is_file() {
                    total += meta.len();
                }
            }
        }
    }
    total
}

fn net_error(e: reqwest::Error) -> ApiError {
    ApiError::new(ErrorKind::Network, format!("Couldn't download the translation model: {e}"))
}

fn io_error(what: &str, path: &Path, e: std::io::Error) -> ApiError {
    ApiError::new(ErrorKind::Other, format!("Couldn't {what} {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(name: &str, file_type: &str, from: &str, to: &str, version: &str, filter: &str) -> Record {
        Record {
            name:              name.into(),
            version:           version.into(),
            file_type:         file_type.into(),
            source:            from.into(),
            target:            to.into(),
            filter_expression: Some(filter.into()),
            attachment:        Attachment { hash: String::new(), size: 10, location: format!("x/{name}.zst"), filename: format!("{name}.zst") },
            decompressed_hash: None,
        }
    }

    #[test]
    fn routes_through_english() {
        assert_eq!(route("fr", "en").unwrap(), vec![("fr".into(), "en".into())]);
        assert_eq!(route("en", "de").unwrap(), vec![("en".into(), "de".into())]);
        assert_eq!(route("fr", "de").unwrap(), vec![("fr".into(), "en".into()), ("en".into(), "de".into())]);
        assert!(route("fr", "fr").is_err());
        assert!(route("../x", "en").is_err());
    }

    #[test]
    fn filters_for_desktop_release() {
        assert!(applies(None));
        assert!(applies(Some("")));
        assert!(applies(Some("env.appinfo.OS != 'Android'")));
        assert!(!applies(Some("env.appinfo.OS == 'Android' ")));
        assert!(!applies(Some("env.channel == 'default' || env.channel == 'nightly'")));
        assert!(applies(Some("env.channel == 'nightly' || env.channel == 'release'")));
        assert!(!applies(Some("env.appinfo.OS != 'Android' && env.channel == 'beta'")));
        assert!(!applies(Some("env.locale == 'fr'")));
    }

    #[test]
    fn picks_the_newest_model_for_desktop() {
        let records = vec![
            record("model.jaen.intgemm.alphas.bin", "model", "ja", "en", "3.0", "env.appinfo.OS != 'Android'"),
            record("lex.50.50.jaen.s2t.bin", "lex", "ja", "en", "3.0", "env.appinfo.OS != 'Android'"),
            record("vocab.jaen.spm", "vocab", "ja", "en", "3.0", "env.appinfo.OS != 'Android'"),
            record("model.jaen.intgemm.alphas.bin", "model", "ja", "en", "3.1", "env.appinfo.OS == 'Android'"),
            record("vocab.jaen.spm", "vocab", "ja", "en", "3.1", "env.appinfo.OS == 'Android'"),
            record("model.jaen.intgemm8.bin", "model", "ja", "en", "3.2a1", ""),
            record("model.jaen.intgemm.alphas.bin", "model", "ja", "en", "2.9", ""),
        ];
        let (version, files) = pick_model(&records, "ja", "en").unwrap();
        assert_eq!(version, "3.0");
        assert_eq!(files.len(), 3);
        let files = model_files("ja", "en", &files).unwrap();
        assert_eq!(files.model, "models/ja-en/model.jaen.intgemm.alphas.bin");
        assert_eq!(files.lex.as_deref(), Some("models/ja-en/lex.50.50.jaen.s2t.bin"));
        assert_eq!(files.vocab, vec!["models/ja-en/vocab.jaen.spm".to_string()]);
        assert_eq!(files.precision, "int8shiftAlphaAll");
        assert!(pick_model(&records, "ko", "en").is_none());
    }

    #[test]
    fn separate_vocabularies() {
        let records = vec![
            record("model.zhen.intgemm8.bin", "model", "zh-Hans", "en", "3.0", ""),
            record("srcvocab.zhen.spm", "srcvocab", "zh-Hans", "en", "3.0", ""),
            record("trgvocab.zhen.spm", "trgvocab", "zh-Hans", "en", "3.0", ""),
        ];
        let files = model_files("zh-Hans", "en", &records).unwrap();
        assert_eq!(files.vocab, vec!["models/zh-Hans-en/srcvocab.zhen.spm".to_string(), "models/zh-Hans-en/trgvocab.zhen.spm".to_string()]);
        assert_eq!(files.lex, None);
        assert_eq!(files.precision, "int8shiftAll");
    }

    #[test]
    fn picks_the_engine_for_the_glue() {
        let records = vec![
            record("bergamot-translator", "", "", "", "3.0", ""),
            record("bergamot-translator", "", "", "", "4.0", ""),
            record("bergamot-translator", "", "", "", "4.1", "env.channel == 'nightly'"),
            record("bergamot-translator", "", "", "", "5.0", ""),
            record("fasttext-wasm", "", "", "", "4.2", ""),
        ];
        assert_eq!(pick_engine(&records).unwrap().version, "4.0");
    }

    #[test]
    fn served_paths_stay_inside() {
        let t = Translations::new(PathBuf::from("/data/translations"));
        assert!(t.resolve("engine/bergamot-translator-4.0.wasm").is_ok());
        assert!(t.resolve("models/zh-Hans-en/vocab.zhen.spm").is_ok());
        for bad in ["../x", "engine/../../etc/passwd", "models/fr-en", "catalog.json", "models/../engine/x", "engine/.hidden", "/etc/passwd"] {
            assert!(t.resolve(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn pair_names() {
        assert_eq!(split_pair("fr-en"), Some(("fr".into(), "en".into())));
        assert_eq!(split_pair("zh-Hans-en"), Some(("zh-Hans".into(), "en".into())));
        assert_eq!(split_pair("en-zh-Hant"), Some(("en".into(), "zh-Hant".into())));
    }

    #[test]
    fn checks_and_unpacks() {
        // "hello" compressed with zstd.
        let packed: &[u8] = &[0x28, 0xb5, 0x2f, 0xfd, 0x04, 0x58, 0x29, 0x00, 0x00, 0x68, 0x65, 0x6c, 0x6c, 0x6f, 0xa3, 0x6d, 0x9f, 0x88];
        let mut r = record("vocab.fren.spm", "vocab", "fr", "en", "3.0", "");
        r.attachment.hash = hex_sha256(packed);
        r.decompressed_hash = Some(hex_sha256(b"hello"));
        assert_eq!(unpack(&r, packed.to_vec()).unwrap(), b"hello");
        assert!(unpack(&r, b"tampered".to_vec()).is_err());
        r.decompressed_hash = Some(hex_sha256(b"other"));
        assert!(unpack(&r, packed.to_vec()).is_err());
    }

    #[tokio::test]
    async fn lists_and_deletes_languages() {
        let dir = std::env::temp_dir().join(format!("tokushi-translate-{}", std::process::id()));
        let t = Translations::new(dir.clone());
        for pair in ["fr-en", "en-fr", "zh-Hans-en"] {
            t.write_file(&format!("models/{pair}/model.bin"), &[0u8; 100]).await.unwrap();
            t.write_file(&format!("models/{pair}/manifest.json"), b"{}").await.unwrap();
        }
        // No manifest: an unfinished download.
        t.write_file("models/de-en/model.bin", &[0u8; 100]).await.unwrap();
        let langs = t.downloaded().await.unwrap();
        assert_eq!(langs.iter().map(|l| l.language.as_str()).collect::<Vec<_>>(), vec!["fr", "zh-Hans"]);
        assert_eq!(langs[0].bytes, 2 * 102);
        t.delete(Some("fr")).await.unwrap();
        assert_eq!(t.downloaded().await.unwrap().len(), 1);
        t.delete(None).await.unwrap();
        assert!(!dir.exists());
    }
}
