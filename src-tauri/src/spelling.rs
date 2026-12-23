//! Spelling in the editor: suggestions for the editor's right-click menu,
//! from the system's own spell checker (Enchant on Linux, which WebKitGTK
//! uses too; Windows' spell checker, which WebView2 uses), so they agree with
//! what the webview underlines.

/// How many suggestions a menu has room for.
const MAX_SUGGESTIONS: usize = 6;
/// Longer "words" aren't looked up.
const MAX_WORD: usize = 64;

fn checkable(word: &str) -> bool {
    !word.is_empty() && word.chars().count() <= MAX_WORD && !word.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Corrections for a misspelled word, best first (it may have none).
/// `None`: it's spelled right, or there's no dictionary to tell.
pub async fn check(word: String) -> Option<Vec<String>> {
    if !checkable(&word) {
        return None;
    }
    tauri::async_runtime::spawn_blocking(move || system::check(&word)).await.ok().flatten()
}

/// Add a word to your own dictionary (the system's, shared with other apps).
pub async fn add(word: String) -> Result<(), tokushi_core::ApiError> {
    let failed = || tokushi_core::ApiError::invalid("This word couldn't be added to the dictionary");
    if !checkable(&word) {
        return Err(failed());
    }
    let added = tauri::async_runtime::spawn_blocking(move || system::add(&word)).await.unwrap_or(false);
    added.then_some(()).ok_or_else(failed)
}

/// Have the webview underline misspelled words.  WebKitGTK doesn't unless
/// asked; WebView2 does on its own.
pub fn setup(app: &tauri::App) {
    #[cfg(target_os = "linux")]
    {
        use tauri::Manager;
        use webkit2gtk::{WebContextExt, WebViewExt};
        let Some(window) = app.get_webview_window("main") else { return };
        let enabled = window.with_webview(|webview| {
            let Some(context) = webview.inner().context() else { return };
            let languages = system::languages();
            let languages: Vec<&str> = languages.iter().map(String::as_str).collect();
            context.set_spell_checking_languages(&languages);
            context.set_spell_checking_enabled(!languages.is_empty());
        });
        if let Err(e) = enabled {
            tracing::warn!(error = %e, "couldn't turn on spell checking");
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = app;
}

#[cfg(target_os = "linux")]
mod system {
    use std::ffi::{c_char, c_int, c_void, CStr, CString};
    use std::sync::{Mutex, OnceLock};

    use libloading::{Library, Symbol};

    /// Enchant 2, loaded when first needed.  WebKitGTK depends on it, so
    /// it's there wherever the app runs; linking to it would need its
    /// development package to build.
    struct Enchant {
        lib:    Library,
        broker: *mut c_void,
        /// The dictionaries for your languages, in order.
        dicts:  Vec<(String, *mut c_void)>,
    }

    // SAFETY: the broker and its dictionaries aren't tied to a thread, and
    // are only used one call at a time (behind the mutex in `with`).
    unsafe impl Send for Enchant {}

    type Request = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void;
    type Check = unsafe extern "C" fn(*mut c_void, *const c_char, isize) -> c_int;
    type Suggest = unsafe extern "C" fn(*mut c_void, *const c_char, isize, *mut usize) -> *mut *mut c_char;
    type FreeList = unsafe extern "C" fn(*mut c_void, *mut *mut c_char);
    type Add = unsafe extern "C" fn(*mut c_void, *const c_char, isize);

    impl Enchant {
        fn load() -> Result<Self, libloading::Error> {
            // SAFETY: Enchant 2's documented API (`enchant.h`), with its signatures.
            unsafe {
                let lib = Library::new("libenchant-2.so.2")?;
                let init: Symbol<unsafe extern "C" fn() -> *mut c_void> = lib.get(b"enchant_broker_init\0")?;
                let request: Symbol<Request> = lib.get(b"enchant_broker_request_dict\0")?;
                let broker = init();
                let mut dicts: Vec<(String, *mut c_void)> = Vec::new();
                for group in super::wanted(|name| std::env::var(name).ok()) {
                    // The first of a language's variants that has a dictionary.
                    for tag in group {
                        if dicts.iter().any(|(have, _)| *have == tag) {
                            break;
                        }
                        let Ok(name) = CString::new(tag.as_str()) else { continue };
                        let dict = if broker.is_null() { std::ptr::null_mut() } else { request(broker, name.as_ptr()) };
                        if !dict.is_null() {
                            dicts.push((tag, dict));
                            break;
                        }
                    }
                }
                Ok(Self { lib, broker, dicts })
            }
        }

        /// Any of your languages has the word (as WebKitGTK sees it).
        fn knows(&self, word: &CStr) -> Result<bool, libloading::Error> {
            // SAFETY: as in `load`; `word` ends with a NUL (length -1).
            unsafe {
                let check: Symbol<Check> = self.lib.get(b"enchant_dict_check\0")?;
                Ok(self.dicts.iter().any(|(_, dict)| check(*dict, word.as_ptr(), -1) == 0))
            }
        }

        fn suggest(&self, word: &CStr) -> Result<Vec<String>, libloading::Error> {
            let mut out: Vec<String> = Vec::new();
            // SAFETY: as in `load`; the list has `n` strings and is freed once copied.
            unsafe {
                let suggest: Symbol<Suggest> = self.lib.get(b"enchant_dict_suggest\0")?;
                let free: Symbol<FreeList> = self.lib.get(b"enchant_dict_free_string_list\0")?;
                for (_, dict) in &self.dicts {
                    let mut n = 0usize;
                    let list = suggest(*dict, word.as_ptr(), -1, &mut n);
                    if list.is_null() {
                        continue;
                    }
                    for i in 0..n {
                        let s = CStr::from_ptr(*list.add(i)).to_string_lossy().into_owned();
                        if !out.contains(&s) {
                            out.push(s);
                        }
                    }
                    free(*dict, list);
                }
            }
            out.truncate(super::MAX_SUGGESTIONS);
            Ok(out)
        }

        fn add(&self, word: &CStr) -> Result<bool, libloading::Error> {
            let Some((_, dict)) = self.dicts.first() else { return Ok(false) };
            // SAFETY: as in `load`.
            unsafe {
                let add: Symbol<Add> = self.lib.get(b"enchant_dict_add\0")?;
                add(*dict, word.as_ptr(), -1);
            }
            self.knows(word)
        }
    }

    fn with<T>(f: impl FnOnce(&Enchant) -> Result<T, libloading::Error>) -> Option<T> {
        static ENCHANT: OnceLock<Option<Mutex<Enchant>>> = OnceLock::new();
        let enchant = ENCHANT
            .get_or_init(|| match Enchant::load() {
                Ok(e) => {
                    if e.broker.is_null() || e.dicts.is_empty() {
                        tracing::info!("no spelling dictionary for your languages");
                    }
                    Some(Mutex::new(e))
                }
                Err(e) => {
                    tracing::warn!(error = %e, "no spell checker");
                    None
                }
            })
            .as_ref()?;
        let enchant = enchant.lock().unwrap_or_else(|e| e.into_inner());
        f(&enchant).inspect_err(|e| tracing::warn!(error = %e, "spell checker")).ok()
    }

    /// Your languages that have a dictionary ("en_US").
    pub fn languages() -> Vec<String> {
        with(|e| Ok(e.dicts.iter().map(|(tag, _)| tag.clone()).collect())).unwrap_or_default()
    }

    pub fn check(word: &str) -> Option<Vec<String>> {
        let word = CString::new(word).ok()?;
        with(|e| {
            if e.dicts.is_empty() || e.knows(&word)? {
                return Ok(None);
            }
            e.suggest(&word).map(Some)
        })
        .flatten()
    }

    pub fn add(word: &str) -> bool {
        CString::new(word).ok().and_then(|word| with(|e| e.add(&word))).unwrap_or(false)
    }
}

/// The languages to check, from the locale's variables: each with the names
/// its dictionary may have.  English where the locale names none.
#[cfg(target_os = "linux")]
fn wanted(var: impl Fn(&str) -> Option<String>) -> Vec<Vec<String>> {
    let set = |name: &str| var(name).filter(|v| !v.is_empty());
    let locale = set("LC_ALL").or_else(|| set("LC_MESSAGES")).or_else(|| set("LANG")).unwrap_or_default();
    let list = set("LANGUAGE").unwrap_or_default();
    let mut groups: Vec<Vec<String>> = Vec::new();
    // The locale's own language first: `LANGUAGE` adds to it.
    for name in std::iter::once(locale.as_str()).chain(list.split(':')) {
        let tag = name.split(['.', '@']).next().unwrap_or_default();
        if matches!(tag, "" | "C" | "POSIX") {
            continue;
        }
        let mut names = vec![tag.to_string()];
        if tag == "en" || tag.starts_with("en_") {
            names.extend(["en_US", "en_GB"].map(String::from));
        }
        if !groups.contains(&names) {
            groups.push(names);
        }
    }
    if groups.is_empty() {
        groups.push(["en_US", "en_GB"].map(String::from).to_vec());
    }
    groups
}

#[cfg(windows)]
mod system {
    use windows::core::{Result, HSTRING, PWSTR};
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, ISpellChecker, ISpellCheckerFactory, SpellCheckerFactory, MUI_LANGUAGE_NAME};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    };

    /// COM on this (worker) thread, for one call.
    struct Com;

    impl Com {
        fn start() -> Result<Self> {
            // SAFETY: balanced by `CoUninitialize` in `drop` when it succeeds.
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
            Ok(Self)
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: `start` succeeded on this thread.
            unsafe { CoUninitialize() };
        }
    }

    /// Windows' display languages ("en-US"), in order.
    fn languages() -> Result<Vec<String>> {
        let (mut count, mut len) = (0u32, 0u32);
        // SAFETY: the first call gives the buffer's length, the second fills it.
        unsafe {
            GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut len)?;
            let mut buffer = vec![0u16; len as usize];
            GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(PWSTR(buffer.as_mut_ptr())), &mut len)?;
            // Names each end with a NUL.
            Ok(buffer.split(|c| *c == 0).filter(|name| !name.is_empty()).map(String::from_utf16_lossy).collect())
        }
    }

    /// The spell checkers for your languages, in order.
    fn checkers(_com: &Com) -> Result<Vec<ISpellChecker>> {
        // SAFETY: COM is started on this thread (`_com`).
        unsafe {
            let factory: ISpellCheckerFactory = CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER)?;
            let mut all = Vec::new();
            for language in languages()? {
                let language = HSTRING::from(language);
                if factory.IsSupported(&language)?.as_bool() {
                    all.push(factory.CreateSpellChecker(&language)?);
                }
            }
            Ok(all)
        }
    }

    fn look_up(word: &str) -> Result<Option<Vec<String>>> {
        let com = Com::start()?;
        let checkers = checkers(&com)?;
        let word = HSTRING::from(word);
        let mut out: Vec<String> = Vec::new();
        // SAFETY: COM is started on this thread; `Next` fills at most one
        // string, which is ours to free.
        unsafe {
            for checker in &checkers {
                let mut error = None;
                if checker.Check(&word)?.Next(&mut error).is_err() || error.is_none() {
                    return Ok(None); // right in one of them
                }
            }
            for checker in &checkers {
                let list = checker.Suggest(&word)?;
                loop {
                    let mut item = [PWSTR::null()];
                    let mut got = 0u32;
                    if list.Next(&mut item, Some(&mut got)).is_err() || got == 0 || item[0].is_null() {
                        break;
                    }
                    let text = item[0].to_string();
                    CoTaskMemFree(Some(item[0].0 as *const _));
                    if let Ok(text) = text {
                        if !out.contains(&text) {
                            out.push(text);
                        }
                    }
                }
            }
        }
        out.truncate(super::MAX_SUGGESTIONS);
        Ok((!checkers.is_empty()).then_some(out))
    }

    pub fn check(word: &str) -> Option<Vec<String>> {
        look_up(word).inspect_err(|e| tracing::warn!(error = %e, "spell checker")).ok().flatten()
    }

    pub fn add(word: &str) -> bool {
        let add = || -> Result<bool> {
            let com = Com::start()?;
            let Some(checker) = checkers(&com)?.into_iter().next() else { return Ok(false) };
            // SAFETY: COM is started on this thread.
            unsafe { checker.Add(&HSTRING::from(word))? };
            Ok(true)
        };
        add().inspect_err(|e| tracing::warn!(error = %e, "spell checker")).unwrap_or(false)
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod system {
    pub fn check(_word: &str) -> Option<Vec<String>> {
        None
    }

    pub fn add(_word: &str) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_words_are_looked_up() {
        assert!(checkable("teh") && checkable("don't") && checkable("größer"));
        assert!(!checkable("") && !checkable("two words") && !checkable("a\0b") && !checkable(&"a".repeat(65)));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn languages_from_the_locale() {
        let names = |vars: &[(&str, &str)]| wanted(|n| vars.iter().find(|(k, _)| *k == n).map(|(_, v)| v.to_string()));
        assert_eq!(names(&[("LANG", "de_DE.UTF-8")]), [vec!["de_DE"]]);
        assert_eq!(names(&[("LANG", "en_NZ.UTF-8")]), [vec!["en_NZ", "en_US", "en_GB"]]);
        assert_eq!(names(&[("LANG", "de_DE.UTF-8"), ("LC_ALL", "fr_FR@euro"), ("LANGUAGE", "fr_FR:nl")]), [vec!["fr_FR"], vec!["nl"]]);
        assert_eq!(names(&[("LANG", "C.UTF-8")]), [vec!["en_US", "en_GB"]]);
        assert_eq!(names(&[]), [vec!["en_US", "en_GB"]]);
    }

    /// Needs an English dictionary (`hunspell-en-us`), which not every machine has.
    #[cfg(target_os = "linux")]
    #[test]
    fn corrections_from_enchant() {
        if !system::languages().iter().any(|l| l.starts_with("en")) {
            return;
        }
        assert_eq!(system::check("receive"), None);
        assert!(system::check("recieve").is_some_and(|s| s.contains(&"receive".to_string())));
    }
}
