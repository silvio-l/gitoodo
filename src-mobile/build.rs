include!("windows_icon.rs");

// Only the app's own commands are reachable from the page, each one granted by name in
// `capabilities/default.json` (docs/mobile.md, "Native app").
fn main() {
    println!("cargo:rerun-if-changed=windows_icon.rs");
    let mut attributes =
        tauri_build::Attributes::new().app_manifest(tauri_build::AppManifest::new().commands(&[
            "paired",
            "pair",
            "call",
            "route",
            "forget",
            "watch_switch",
            "watch_visible",
            "app_badge",
            "take_open",
            "arrived",
        ]));
    // `gitoodo-mobile` targets iOS and Android only and keeps no `icons/icon.ico`, while
    // `tauri-build` always compiles a Windows resource file on Windows targets (#2960).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=icons/32x32.png");
        let manifest = PathBuf::from(
            std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_else(|| fail("no CARGO_MANIFEST_DIR")),
        );
        let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_else(|| fail("no OUT_DIR")));
        let icon = write_windows_icon(&manifest, &out)
            .unwrap_or_else(|err| fail(&format!("writing Windows check icon: {err}")));
        attributes = attributes
            .windows_attributes(tauri_build::WindowsAttributes::new().window_icon_path(icon));
    }
    tauri_build::try_build(attributes)
        .unwrap_or_else(|err| fail(&format!("tauri-build failed: {err:#}")));
    ios_plugin();
}

#[expect(clippy::panic, reason = "a build script reports failure by panicking")]
fn fail(message: &str) -> ! {
    panic!("{message}");
}

/// The app's own iOS plugin (`ios/`, `init_plugin_gitoodo` in `src/notify.rs`): built and linked
/// like a plugin crate's, against the Tauri Swift API copied next to it (`.tauri/`, ignored).
fn ios_plugin() {
    println!("cargo:rerun-if-changed=ios/Package.swift");
    println!("cargo:rerun-if-changed=ios/Sources");
    // Only a Mac builds for iOS; elsewhere there is nothing to link.
    #[cfg(target_os = "macos")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios") {
        link_ios_plugin();
    }
}

#[cfg(target_os = "macos")]
fn link_ios_plugin() {
    use std::path::{Path, PathBuf};

    fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            let name = entry.file_name();
            if [".build", "Package.resolved", "Tests"]
                .iter()
                .any(|skip| name == *skip)
            {
                continue;
            }
            if entry.file_type()?.is_dir() {
                copy(&entry.path(), &to.join(&name))?;
            } else {
                std::fs::copy(entry.path(), to.join(&name))?;
            }
        }
        Ok(())
    }

    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let api = std::env::var("DEP_TAURI_IOS_LIBRARY_PATH")
        .unwrap_or_else(|_| fail("no DEP_TAURI_IOS_LIBRARY_PATH: tauri must be a dependency"));
    println!("cargo:rerun-if-env-changed=DEP_TAURI_IOS_LIBRARY_PATH");
    let target = manifest.join(".tauri").join("tauri-api");
    let _ = std::fs::remove_dir_all(&target);
    copy(Path::new(&api), &target)
        .unwrap_or_else(|err| fail(&format!("copying the Tauri Swift API: {err}")));
    tauri_utils::build::link_apple_library("gitoodo-mobile-ios", manifest.join("ios"));
}
