//! Marks a worker's worktree as trusted in Claude Code's own config, so an interactive worker
//! does not stop at the "Do you trust this folder?" prompt of a folder it has never seen. Every
//! worker gets a fresh worktree, and `--dangerously-skip-permissions` does not skip that prompt.
//!
//! Claude Code keeps the answer per folder in `~/.claude.json` (or `$CLAUDE_CONFIG_DIR/.claude.json`)
//! under `projects.<path>.hasTrustDialogAccepted`. Only that one flag is added; every other entry
//! of the file stays as it is. The file is replaced atomically and keeps its permissions. A
//! missing or unreadable file is left alone: Claude Code is then not set up here and asks itself.

use serde_json::{Map, Value};
use std::io;
use std::path::{Path, PathBuf};

/// The config file of Claude Code for this user.
#[must_use]
pub fn config_file() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir).join(".claude.json"));
    }
    super::detect::home_dir().map(|h| h.join(".claude.json"))
}

/// The key Claude Code uses for `folder`: the resolved path, with forward slashes on Windows.
fn project_key(folder: &Path) -> String {
    let resolved = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    let text = resolved.display().to_string();
    if cfg!(windows) {
        text.strip_prefix(r"\\?\")
            .unwrap_or(&text)
            .replace('\\', "/")
    } else {
        text
    }
}

/// Marks `folder` as trusted in `config`. `Ok(false)`: nothing written (already trusted, or the
/// file does not exist).
///
/// # Errors
/// The file cannot be read, is not a JSON object, or cannot be replaced.
pub fn trust_folder(config: &Path, folder: &Path) -> io::Result<bool> {
    let text = match std::fs::read_to_string(config) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    let mut root: Value = serde_json::from_str(&text)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    let Some(object) = root.as_object_mut() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a JSON object",
        ));
    };
    let projects = object
        .entry("projects")
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(projects) = projects.as_object_mut() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "projects is not an object",
        ));
    };
    let entry = projects
        .entry(project_key(folder))
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(entry) = entry.as_object_mut() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "project entry is not an object",
        ));
    };
    if entry.get("hasTrustDialogAccepted") == Some(&Value::Bool(true)) {
        return Ok(false);
    }
    entry.insert("hasTrustDialogAccepted".to_owned(), Value::Bool(true));
    let body = serde_json::to_string_pretty(&root)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    let name = config.file_name().map_or_else(
        || ".claude.json".into(),
        |n| n.to_string_lossy().into_owned(),
    );
    let temp = config.with_file_name(format!("{name}.gitoodo-{}", std::process::id()));
    std::fs::write(&temp, body)?;
    let result = std::fs::metadata(config)
        .and_then(|m| std::fs::set_permissions(&temp, m.permissions()))
        .and_then(|()| std::fs::rename(&temp, config));
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result.map(|()| true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_only_the_trust_flag_and_keeps_everything_else() {
        let dir = tempfile::tempdir().unwrap();
        let worktree = dir.path().join("wt");
        std::fs::create_dir(&worktree).unwrap();
        let key = project_key(&worktree);
        let config = dir.path().join(".claude.json");
        let before = serde_json::json!({
            "oauthAccount": {"emailAddress": "x"},
            "projects": {"/other": {"allowedTools": ["a"]}, key.clone(): {"history": [1]}},
        });
        std::fs::write(&config, before.to_string()).unwrap();

        assert!(trust_folder(&config, &worktree).unwrap());
        let after: Value =
            serde_json::from_str(&std::fs::read_to_string(&config).unwrap()).unwrap();
        assert_eq!(after["oauthAccount"], before["oauthAccount"]);
        assert_eq!(after["projects"]["/other"], before["projects"]["/other"]);
        assert_eq!(after["projects"][&key]["history"], serde_json::json!([1]));
        assert_eq!(after["projects"][&key]["hasTrustDialogAccepted"], true);
        // Second call: nothing to do, no leftover temp file.
        assert!(!trust_folder(&config, &worktree).unwrap());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn a_missing_config_is_left_alone_and_a_broken_one_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join(".claude.json");
        assert!(!trust_folder(&config, dir.path()).unwrap());
        assert!(!config.exists());
        std::fs::write(&config, "{broken").unwrap();
        assert!(trust_folder(&config, dir.path()).is_err());
        assert_eq!(std::fs::read_to_string(&config).unwrap(), "{broken");
    }

    #[cfg(unix)]
    #[test]
    fn keeps_the_file_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join(".claude.json");
        std::fs::write(&config, "{}").unwrap();
        std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(trust_folder(&config, dir.path()).unwrap());
        let mode = std::fs::metadata(&config).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
}
