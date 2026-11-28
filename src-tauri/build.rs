use std::path::Path;

fn main() {
    let mut attributes = tauri_build::Attributes::new();

    // tauri-build links the Windows app manifest (Common Controls v6) into
    // the app binary only, so test binaries die at load with
    // STATUS_ENTRYPOINT_NOT_FOUND.  With MSVC, embed it through the linker
    // instead, which covers every binary.  Tauri's own tests do the same.
    let var = |key: &str| std::env::var(key).unwrap_or_default();
    if var("CARGO_CFG_TARGET_OS") == "windows" && var("CARGO_CFG_TARGET_ENV") == "msvc" {
        attributes = attributes.windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest());
        let manifest = Path::new(&var("CARGO_MANIFEST_DIR")).join("windows-app-manifest.xml");
        println!("cargo:rerun-if-changed={}", manifest.display());
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
    }

    if let Err(error) = tauri_build::try_build(attributes) {
        println!("{error:#}");
        std::process::exit(1);
    }
}
