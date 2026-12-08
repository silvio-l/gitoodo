//! Tests never write to the user's keychain. A test that starts Gitoodo with another `HOME` or
//! state folder sets `GITOODO_TEST_FAKE_KEYCHAIN`, so the started process keeps every value in
//! its user-only files: with a temporary `HOME` a keychain write would make macOS ask "Keychain
//! not found" (and with the real one it would leave items behind). Test code never builds the
//! real stores either.

use std::path::{Path, PathBuf};

fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(rust_files(&path));
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    out
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn every_harness_that_starts_gitoodo_elsewhere_switches_the_keychain_off() {
    let mut missing = Vec::new();
    for file in rust_files(&repo().join("crates/cli/tests")) {
        let text = std::fs::read_to_string(&file).unwrap();
        let starts = text.contains("CARGO_BIN_EXE_gitoodo");
        let elsewhere = text.contains("\"HOME\"") || text.contains("GITOODO_STATE_DIR");
        if starts && elsewhere && !text.contains("GITOODO_TEST_FAKE_KEYCHAIN") {
            missing.push(file.display().to_string());
        }
    }
    assert!(
        missing.is_empty(),
        "set GITOODO_TEST_FAKE_KEYCHAIN in {missing:?}"
    );
}

#[test]
fn integration_tests_never_build_the_real_stores() {
    let forbidden = [
        "KeyringStore::new(",
        "KeyringStore::with_service(",
        "ClaudeStore::new(",
        "ClaudeStore::in_state_dir(",
        "Vault::new(",
    ];
    let mut found = Vec::new();
    for dir in ["crates/cli/tests", "crates/core/tests", "src-tauri/tests"] {
        for file in rust_files(&repo().join(dir)) {
            if file.ends_with("no_keychain_in_tests.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&file).unwrap();
            for word in forbidden {
                if text.contains(word) {
                    found.push(format!("{}: {word}", file.display()));
                }
            }
        }
    }
    assert!(
        found.is_empty(),
        "use MemoryStore or a file-only store: {found:?}"
    );
}
