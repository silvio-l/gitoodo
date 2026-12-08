//! #1476: releases never appear by themselves. A milestone is created only by a deliberate act of
//! the person: a confirmed dialog of the release view (`release_create`, `release_cut` with
//! "create the next release" ticked) or their own "yes" to the milestone question on the forge.
//! This test fails as soon as any other place, a view, a read path, a poll or a worker command,
//! calls a milestone-creating method. A new legitimate caller must be added here on purpose.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::path::{Path, PathBuf};

/// The calls that create a milestone on a forge.
const CREATING: &[&str] = &[
    ".create_milestone(",
    ".create_milestone_with(",
    "release::create_milestone(",
    "release::create_release(",
];

/// Where they may stand, relative to the repository root: the forge layer that implements and
/// forwards them, the release logic behind the dialogs, the intake behind the forge answer, and
/// the app commands of the dialogs.
const ALLOWED: &[&str] = &[
    "crates/core/src/forge/",
    "crates/core/src/orchestration/release.rs",
    "crates/core/src/orchestration/intake.rs",
    "src-tauri/src/release_plan.rs",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if path.is_dir() {
            // Tests may create whatever they like.
            if name != "tests" && name != "target" {
                rust_files(&path, out);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" {
            out.push(path);
        }
    }
}

/// The file without its inline test module.
fn production(text: &str) -> &str {
    text.find("#[cfg(test)]\nmod tests")
        .map_or(text, |at| &text[..at])
}

#[test]
fn only_confirmed_actions_create_milestones() {
    let root = root();
    let mut files = Vec::new();
    for dir in ["crates", "src-tauri/src"] {
        rust_files(&root.join(dir), &mut files);
    }
    assert!(files.len() > 50, "found only {} files", files.len());
    let mut found = Vec::new();
    for file in files {
        let relative = file
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if ALLOWED.iter().any(|a| relative.starts_with(a)) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        for (n, line) in production(&text).lines().enumerate() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            if CREATING.iter().any(|c| line.contains(c)) {
                found.push(format!("{relative}:{}: {}", n + 1, line.trim()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "milestones may only be created after a confirmed action (#1476):\n{}",
        found.join("\n")
    );
}

/// The release logic creates in exactly the two confirmed places, each logging its trigger.
#[test]
fn every_creation_names_its_trigger() {
    let release =
        std::fs::read_to_string(root().join("crates/core/src/orchestration/release.rs")).unwrap();
    let release = production(&release);
    assert_eq!(
        release.matches(".create_milestone(").count(),
        1,
        "create_release only"
    );
    assert!(release.contains("log_created(&repo.full_name, title, trigger)"));
    let intake =
        std::fs::read_to_string(root().join("crates/core/src/orchestration/intake.rs")).unwrap();
    let intake = production(&intake);
    assert_eq!(intake.matches(".create_milestone(").count(), 1);
    assert!(intake.contains("Trigger::ForgeAnswer"));
}
