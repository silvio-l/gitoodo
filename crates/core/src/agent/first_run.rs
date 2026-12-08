//! The first-run screens of an interactive agent, answered before it starts (#2251): a worker
//! or a session on a fresh machine must reach its prompt without anyone pressing a key.
//!
//! - Claude Code asks for a theme and walks through its onboarding until `~/.claude.json` (or
//!   `$CLAUDE_CONFIG_DIR/.claude.json`) says `hasCompletedOnboarding`; its folder trust follows
//!   per worktree (`claude_trust`), which needs the file to exist.
//! - Antigravity shows its welcome and colour-scheme steps until
//!   `~/.gemini/antigravity-cli/cache/onboarding.json` says the onboarding is complete; its folder
//!   trust comes per session (`worker::antigravity_host_args`).
//! - Codex gets its folder trust and notices as session options (`worker::codex_args`,
//!   `codex_trust_args`); Pi trusts the worker folder with `--approve`. Gemini CLI, OpenCode and
//!   configured ACP workers open a protocol session.
//!
//! Only missing answers are added: a theme the person chose, every other key and the rest of the
//! file stay as they are. The files are replaced atomically and keep their permissions; a new
//! one is readable only by the user. A file that is not a JSON object is left alone.

use serde_json::{Map, Value};
use std::io;
use std::path::{Path, PathBuf};

/// Claude Code's flag of a finished onboarding.
pub const CLAUDE_ONBOARDED: &str = "hasCompletedOnboarding";
/// Claude Code's theme; set only where none was chosen.
pub const CLAUDE_THEME: &str = "theme";
/// The theme a fresh machine gets: Claude Code's own first choice.
const DEFAULT_THEME: &str = "dark";

/// Antigravity's onboarding state below its folder.
pub const ANTIGRAVITY_ONBOARDING: &str = "cache/onboarding.json";
/// The flags Antigravity skips its welcome and colour-scheme steps for.
const ANTIGRAVITY_DONE: [&str; 2] = ["consumerOnboardingComplete", "onboardingComplete"];

/// Answers the first-run screens of the agent `program` starts (by its file name), for this
/// user. Failures are logged and never stop the start: the stall guard names a screen that is
/// still there (`stall::blocking_prompt`).
pub fn prepare(program: &Path) {
    let Some(stem) = program.file_stem().and_then(|s| s.to_str()) else {
        return;
    };
    let result = if stem.eq_ignore_ascii_case("claude") {
        super::claude_trust::config_file().map(|config| seed_claude(&config))
    } else if stem.eq_ignore_ascii_case("agy") {
        super::antigravity_login::home().map(|dir| seed_antigravity(&dir))
    } else {
        None
    };
    if let Some(Err(e)) = result {
        tracing::warn!(event = "worker.first_run_failed", agent = stem, error = %e, "cannot answer the agent's first-run screens");
    }
}

/// Marks Claude Code's onboarding as done in `config` and gives it a theme where none was
/// chosen; creates the file when it is missing. `Ok(false)`: nothing to do.
///
/// # Errors
/// The file cannot be read, is not a JSON object, or cannot be written.
pub fn seed_claude(config: &Path) -> io::Result<bool> {
    merge(config, |object| {
        let mut changed = false;
        if object.get(CLAUDE_ONBOARDED) != Some(&Value::Bool(true)) {
            object.insert(CLAUDE_ONBOARDED.to_owned(), Value::Bool(true));
            changed = true;
        }
        if !object.get(CLAUDE_THEME).is_some_and(Value::is_string) {
            object.insert(CLAUDE_THEME.to_owned(), DEFAULT_THEME.into());
            changed = true;
        }
        changed
    })
}

/// Marks Antigravity's onboarding as done in its folder `dir`. `Ok(false)`: nothing to do.
///
/// # Errors
/// The file cannot be read, is not a JSON object, or cannot be written.
pub fn seed_antigravity(dir: &Path) -> io::Result<bool> {
    merge(&dir.join(ANTIGRAVITY_ONBOARDING), |object| {
        let mut changed = false;
        for key in ANTIGRAVITY_DONE {
            if object.get(key) != Some(&Value::Bool(true)) {
                object.insert(key.to_owned(), Value::Bool(true));
                changed = true;
            }
        }
        changed
    })
}

/// Applies `edit` to the JSON object in `path` (an empty one when the file is missing) and
/// writes it back when `edit` changed something.
fn merge(path: &Path, edit: impl FnOnce(&mut Map<String, Value>) -> bool) -> io::Result<bool> {
    let existing = match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let mut root = match existing.as_deref().map(str::trim) {
        None | Some("") => Value::Object(Map::new()),
        Some(text) => serde_json::from_str(text)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?,
    };
    let Some(object) = root.as_object_mut() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a JSON object",
        ));
    };
    if !edit(object) {
        return Ok(false);
    }
    let body = serde_json::to_string_pretty(&root)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    write_replacing(path, body.as_bytes(), existing.is_some())
}

/// Replaces `path` with `bytes` through a staged file beside it, keeping the old file's
/// permissions; a new file is the user's alone.
fn write_replacing(path: &Path, bytes: &[u8], existed: bool) -> io::Result<bool> {
    let name = path
        .file_name()
        .map_or_else(|| "config".into(), |n| n.to_string_lossy().into_owned());
    let temp: PathBuf = path.with_file_name(format!(".{name}.gitoodo-{}", std::process::id()));
    std::fs::write(&temp, bytes)?;
    let permissions = if existed {
        std::fs::metadata(path).map(|m| Some(m.permissions()))
    } else {
        Ok(private_permissions(&temp))
    };
    let result = permissions
        .and_then(|p| p.map_or(Ok(()), |p| std::fs::set_permissions(&temp, p)))
        .and_then(|()| std::fs::rename(&temp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result.map(|()| true)
}

#[cfg(unix)]
fn private_permissions(_: &Path) -> Option<std::fs::Permissions> {
    use std::os::unix::fs::PermissionsExt;
    Some(std::fs::Permissions::from_mode(0o600))
}

/// Windows: a file in the user's profile inherits the profile's user-only access.
#[cfg(not(unix))]
fn private_permissions(_: &Path) -> Option<std::fs::Permissions> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(path: &Path) -> Value {
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn a_fresh_machine_gets_claude_onboarded_with_a_theme() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join(".claude.json");
        assert!(seed_claude(&config).unwrap());
        let value = read(&config);
        assert_eq!(value[CLAUDE_ONBOARDED], true);
        assert_eq!(value[CLAUDE_THEME], DEFAULT_THEME);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&config).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0);
        }
        assert!(!seed_claude(&config).unwrap(), "nothing left to answer");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        // Its folder trust can follow now that the file exists.
        let worktree = dir.path().join("wt");
        std::fs::create_dir(&worktree).unwrap();
        assert!(super::super::claude_trust::trust_folder(&config, &worktree).unwrap());
    }

    #[test]
    fn the_persons_theme_and_other_keys_stay() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join(".claude.json");
        let before = serde_json::json!({
            "theme": "light-daltonized",
            "oauthAccount": {"emailAddress": "x"},
            "projects": {"/a": {"hasTrustDialogAccepted": true}},
        });
        std::fs::write(&config, before.to_string()).unwrap();
        assert!(seed_claude(&config).unwrap());
        let after = read(&config);
        assert_eq!(after["theme"], "light-daltonized");
        assert_eq!(after["oauthAccount"], before["oauthAccount"]);
        assert_eq!(after["projects"], before["projects"]);
        assert_eq!(after[CLAUDE_ONBOARDED], true);
    }

    #[test]
    fn a_broken_file_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join(".claude.json");
        std::fs::write(&config, "[1, 2]").unwrap();
        assert!(seed_claude(&config).is_err());
        assert_eq!(std::fs::read_to_string(&config).unwrap(), "[1, 2]");
    }

    #[test]
    fn antigravity_skips_its_welcome_and_colour_scheme_steps() {
        let dir = tempfile::tempdir().unwrap();
        assert!(seed_antigravity(dir.path()).unwrap());
        let value = read(&dir.path().join(ANTIGRAVITY_ONBOARDING));
        assert_eq!(value["consumerOnboardingComplete"], true);
        assert_eq!(value["onboardingComplete"], true);
        assert!(!seed_antigravity(dir.path()).unwrap());

        // The state a fresh machine's Antigravity writes itself: completed, enterprise kept.
        let file = dir.path().join(ANTIGRAVITY_ONBOARDING);
        std::fs::write(
            &file,
            r#"{"consumerOnboardingComplete":false,"enterpriseOnboardingComplete":false,"onboardingComplete":false}"#,
        )
        .unwrap();
        assert!(seed_antigravity(dir.path()).unwrap());
        let value = read(&file);
        assert_eq!(value["consumerOnboardingComplete"], true);
        assert_eq!(value["onboardingComplete"], true);
        assert_eq!(value["enterpriseOnboardingComplete"], false);
    }

    #[test]
    fn only_interactive_agents_with_first_run_screens_are_touched() {
        // No panic and no file for programs without such screens.
        prepare(Path::new("/usr/bin/codex"));
        prepare(Path::new("gemini"));
        prepare(Path::new(""));
    }
}
