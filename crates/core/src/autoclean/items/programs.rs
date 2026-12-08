//! Caches of other programs: B16 the cache folders of desktop apps built on a browser engine,
//! B20 the cache folder of an installed program. Never a browser profile, never local storage,
//! cookies or databases, never while the program runs (its open files and its command line
//! are checked), never a folder that holds model files or carries a state word in its name.

use super::{estimate, newest, subdirs};
use crate::autoclean::{Context, DAY, Item, Reason, Step};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The cache folders an engine-based app rebuilds by itself.
const ENGINE_CACHES: [&str; 6] = [
    "Cache",
    "Code Cache",
    "GPUCache",
    "DawnWebGPUCache",
    "GraphiteDawnCache",
    "ShaderCache",
];

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Where apps keep their data: macOS Application Support, Linux `~/.config`, Windows
/// `%APPDATA%`.
fn app_data(ctx: &Context<'_>) -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        Some(ctx.home.join("Library/Application Support"))
    } else if cfg!(windows) {
        super::env_path("APPDATA")
    } else {
        Some(super::env_path("XDG_CONFIG_HOME").unwrap_or_else(|| ctx.home.join(".config")))
    }
}

/// B16: the engine cache folders of an app's data folder (an app is recognised by its
/// `Local State` or `Preferences` file next to them), when they rested 30 days or the disk runs
/// low; never while anything in the app's folder is open.
pub fn electron(ctx: &Context<'_>, reason: Reason) -> Result<Vec<Step>, String> {
    let Some(base) = app_data(ctx).and_then(|b| std::fs::canonicalize(b).ok()) else {
        return Ok(Vec::new());
    };
    let mut steps = Vec::new();
    for app in subdirs(&base) {
        if crate::autoclean::guard::never(&app, &ctx.home).is_some()
            || crate::autoclean::guard::prompting(&app, &ctx.home)
        {
            continue;
        }
        let engine = app.join("Local State").is_file() || app.join("Preferences").is_file();
        if !engine {
            continue;
        }
        for name in ENGINE_CACHES {
            let dir = app.join(name);
            if !std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
                continue;
            }
            if !reason.low() && newest(&dir).is_none_or(|t| ctx.now - t < 30 * DAY) {
                continue;
            }
            let bytes = estimate(&dir, ctx);
            let mut step = Step::remove(Item::ElectronCaches, dir, app.clone(), bytes);
            // The app runs when anything in its folder is open or its command line names it.
            step.quiet = vec![app.clone()];
            steps.push(step);
        }
    }
    Ok(steps)
}

/// Words that mark a folder as state, not cache.
const STATE_WORDS: &[&str] = &[
    "cookie",
    "session",
    "token",
    "profile",
    "config",
    "auth",
    "login",
    "credential",
    "account",
    "keychain",
    "state",
    "storage",
    "secret",
    "license",
    "backup",
    "model",
];

/// File endings of models (never a cache to drop: large downloads, sometimes made by hand).
const MODEL_ENDINGS: &[&str] = &[
    ".gguf",
    ".safetensors",
    ".onnx",
    ".mlmodel",
    ".mlmodelc",
    ".mlpackage",
    ".pt",
    ".ckpt",
    ".tflite",
];

/// Caches other items handle, or that are no program's own.
const HANDLED: &[&str] = &[
    "ms-playwright",
    "CocoaPods",
    "Homebrew",
    "pnpm",
    "go-build",
    "uv",
    "pip",
    "node-gyp",
    "Yarn",
    "yarn",
    "JetBrains",
    "Google",
    "Mozilla",
    "Firefox",
    "BraveSoftware",
    "Microsoft Edge",
    "Chromium",
    "gitoodo",
    "de.gitoodo.app",
    "huggingface",
    "whisper",
    "ollama",
    "lm-studio",
];

/// B20: `~/Library/Caches/<bundle id>` of an installed, idle program (Linux: `~/.cache/<name>`
/// of a program on the `PATH`), rested 30 days (a day under pressure, `Reason::rest_days`),
/// without state words or model files.
pub fn caches(ctx: &Context<'_>, reason: Reason) -> Result<Vec<Step>, String> {
    let (root, installed) = if cfg!(target_os = "macos") {
        (ctx.home.join("Library/Caches"), mac_programs(ctx))
    } else if cfg!(target_os = "linux") {
        let root = super::env_path("XDG_CACHE_HOME").unwrap_or_else(|| ctx.home.join(".cache"));
        (root, Vec::new())
    } else {
        return Err("not-on-this-system".into());
    };
    let Ok(root) = std::fs::canonicalize(&root) else {
        return Ok(Vec::new());
    };
    let mut steps = Vec::new();
    for dir in subdirs(&root) {
        let name = name_of(&dir);
        let lower = name.to_lowercase();
        if name.starts_with("com.apple.")
            || name.starts_with('.')
            || HANDLED.iter().any(|h| name.eq_ignore_ascii_case(h))
            || STATE_WORDS.iter().any(|w| lower.contains(w))
            || crate::autoclean::guard::never(&dir, &ctx.home).is_some()
        {
            continue;
        }
        let program = if cfg!(target_os = "macos") {
            installed
                .iter()
                .find(|(id, _)| id == &name)
                .map(|(_, app)| app.clone())
        } else {
            ctx.sys.which(&name)
        };
        let Some(program) = program else { continue };
        if newest(&dir).is_none_or(|t| ctx.now - t < reason.rest_days(30) * DAY)
            || holds_models(&dir)
        {
            continue;
        }
        let bytes = estimate(&dir, ctx);
        let mut step = Step::remove(Item::ProgramCaches, dir.clone(), root.clone(), bytes);
        step.quiet = vec![dir, program];
        steps.push(step);
    }
    Ok(steps)
}

/// `(bundle id, app path)` of the apps in `/Applications` and `~/Applications`.
fn mac_programs(ctx: &Context<'_>) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for base in [
        PathBuf::from("/Applications"),
        ctx.home.join("Applications"),
    ] {
        let Ok(list) = std::fs::read_dir(&base) else {
            continue;
        };
        for app in list
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "app"))
        {
            let plist = app.join("Contents/Info.plist");
            let cmd = crate::autoclean::system::Cmd::new(
                Path::new("/usr/bin/plutil"),
                &[
                    "-extract",
                    "CFBundleIdentifier",
                    "raw",
                    "-o",
                    "-",
                    &plist.to_string_lossy(),
                ],
                &ctx.home,
                Duration::from_secs(5),
            );
            if let Some(id) = ctx
                .sys
                .run(&cmd)
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
            {
                out.push((id, app));
            }
        }
    }
    out
}

/// Whether a model file lies anywhere in `dir` (bounded walk; unknown counts as yes).
fn holds_models(dir: &Path) -> bool {
    let mut stack = vec![dir.to_path_buf()];
    let mut seen = 0_u32;
    while let Some(d) = stack.pop() {
        let Ok(list) = std::fs::read_dir(&d) else {
            return true;
        };
        for e in list.flatten() {
            seen += 1;
            if seen > 200_000 {
                return true;
            }
            let name = e.file_name().to_string_lossy().to_lowercase();
            if MODEL_ENDINGS.iter().any(|m| name.ends_with(m)) {
                return true;
            }
            if e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()) {
                stack.push(e.path());
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_files_keep_a_cache() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a")).unwrap();
        std::fs::write(dir.path().join("a/x.bin"), "x").unwrap();
        assert!(!holds_models(dir.path()));
        std::fs::write(dir.path().join("a/w.gguf"), "x").unwrap();
        assert!(holds_models(dir.path()));
        assert!(
            STATE_WORDS
                .iter()
                .any(|w| "com.foo.SessionStore".to_lowercase().contains(w))
        );
    }
}
