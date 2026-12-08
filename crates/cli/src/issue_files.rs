//! The files of a worker's issue (#1459): `gitoodo worker context` saves them in the temporary
//! folder of the machine the worker runs on and lists their paths, so the agent can open a
//! screenshot the human attached. The machine with the token downloads them; for a satellite
//! worker the main host sends the bytes along with the context and the satellite saves them.

use base64::Engine as _;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The folder in the machine's temporary folder that keeps issue files.
pub const FOLDER: &str = "gitoodo-attachments";

/// Largest sum of files the main host sends a satellite with one context (base64 grows it by a
/// third; the satellite reads a context of at most [`crate::satellite`]'s limit plus this).
pub const MAX_INLINE: usize = 12 * 1024 * 1024;

/// What `gitoodo worker context` does with the issue's files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Files {
    /// Download and save them on this machine (main host workers).
    Save,
    /// Download and send the bytes along (a satellite saves them).
    Inline,
    /// Only names and forge addresses (a satellite too old to take the bytes).
    Links,
}

const NOTE: &str = "Files attached to the issue or to the human's answer. Each saved file has a \
     `path` on this machine: open it (images too) before you start, the issue text or the \
     answer's note links it by its forge address. A file with `skipped` was not saved; say so \
     if it matters.";

fn media_type(kind: Option<gitoodo_core::task_files::FileKind>) -> Value {
    kind.map_or(Value::Null, |k| json!(k.media_type()))
}

/// Adds `attachments` (and `attachments_note`) to `context` for the files of issue `number` in
/// `repo` of `account`; nothing when the issue has none or the forge cannot be read. The files
/// of the human's answer (#2196) count too: a forge that keeps files per issue lists them with
/// the issue's, and one that keeps them per project (GitLab) finds their links in the answered
/// question's section (`answered_question`, trusted answers only) as in the issue text.
pub async fn attach(
    adapter: &dyn gitoodo_core::forge::ForgeAdapter,
    repo: &gitoodo_core::model::Repo,
    number: u64,
    context: &mut Value,
    files: Files,
) {
    let text = |name: &str| {
        context
            .get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let body = format!("{}\n\n{}", text("body"), text("answered_question"));
    let budget = match files {
        Files::Inline => MAX_INLINE,
        _ => gitoodo_core::task_files::MAX_TOTAL_BYTES,
    };
    let found = gitoodo_core::task_files::issue_files(
        adapter,
        repo,
        number,
        &body,
        budget,
        files != Files::Links,
    )
    .await;
    if found.is_empty() {
        return;
    }
    let dir = std::env::temp_dir().join(FOLDER);
    let mut saved = 0usize;
    let list: Vec<Value> = found
        .into_iter()
        .map(|file| {
            let mut entry = json!({
                "name": file.name,
                "link": file.link,
                "media_type": media_type(file.kind),
            });
            if let Some(reason) = file.skipped {
                entry["skipped"] = json!(reason);
            }
            match (files, file.bytes) {
                (Files::Save, Some(bytes)) => match save(&dir, &file.name, &bytes) {
                    Ok(path) => {
                        saved += 1;
                        entry["path"] = json!(path.display().to_string());
                        entry["bytes"] = json!(bytes.len());
                    }
                    Err(_) => entry["skipped"] = json!("unsaved"),
                },
                (Files::Inline, Some(bytes)) => {
                    entry["bytes"] = json!(bytes.len());
                    entry["data"] = json!(base64::engine::general_purpose::STANDARD.encode(&bytes));
                }
                (Files::Links, _) => entry["skipped"] = json!("not_sent"),
                _ => {}
            }
            entry
        })
        .collect();
    tracing::info!(
        event = "worker.attachments",
        repo = %repo.full_name,
        number,
        files = list.len(),
        saved,
        mode = ?files,
        "the issue's files for the worker"
    );
    context["attachments"] = Value::Array(list);
    context["attachments_note"] = json!(NOTE);
}

/// On a satellite: saves the bytes the main host sent (`data`) on this machine and puts their
/// `path` in their place. A context that is no JSON object stays as it is.
#[must_use]
pub fn save_inline(context: &str) -> String {
    let Ok(mut value) = serde_json::from_str::<Value>(context) else {
        return context.to_owned();
    };
    let Some(list) = value.get_mut("attachments").and_then(Value::as_array_mut) else {
        return context.to_owned();
    };
    let dir = std::env::temp_dir().join(FOLDER);
    for entry in list.iter_mut() {
        let Some(data) = entry.get("data").and_then(Value::as_str).map(str::to_owned) else {
            continue;
        };
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("file")
            .to_owned();
        if let Some(object) = entry.as_object_mut() {
            object.remove("data");
        }
        match base64::engine::general_purpose::STANDARD
            .decode(data.as_bytes())
            .ok()
            .and_then(|bytes| save(&dir, &name, &bytes).ok())
        {
            Some(path) => entry["path"] = json!(path.display().to_string()),
            None => entry["skipped"] = json!("unsaved"),
        }
    }
    value.to_string()
}

/// Keeps `bytes` in `dir` (private to the user) as `<hash>-<name>`: the same file asked for
/// again is the same path, not a second copy. Files older than a week are removed.
///
/// # Errors
/// The folder or the file cannot be written.
pub fn save(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    crate::paste_file::create_private(dir)?;
    crate::paste_file::prune_older(dir, std::time::SystemTime::now(), "");
    let hash = gitoodo_core::orchestration::dispatch::satellite::sha256_hex(bytes);
    let path = dir.join(format!(
        "{}-{}",
        &hash[..12],
        crate::paste_file::safe_name(name)
    ));
    if std::fs::metadata(&path).is_ok_and(|m| m.len() == bytes.len() as u64) {
        return Ok(path);
    }
    match crate::paste_file::write_private(&path, bytes) {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            std::fs::write(&path, bytes)?;
            Ok(path)
        }
        other => other.map(|()| path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_saved_once_under_its_hash_and_name() {
        let dir = tempfile::tempdir().unwrap();
        let first = save(dir.path(), "../shot one.png", b"\x89PNG").unwrap();
        let again = save(dir.path(), "../shot one.png", b"\x89PNG").unwrap();
        assert_eq!(first, again);
        let name = first.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.ends_with("-shot_one.png"), "{name}");
        assert_eq!(std::fs::read(&first).unwrap(), b"\x89PNG");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&first).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn inline_bytes_become_paths_on_the_satellite() {
        let data = base64::engine::general_purpose::STANDARD.encode(b"\x89PNG");
        let context = json!({
            "number": 3,
            "attachments": [
                {"name": "a.png", "link": "/attachments/u", "data": data},
                {"name": "b.png", "link": "/attachments/v", "skipped": "too_large"},
                {"name": "c.png", "link": "/attachments/w", "data": "not base64!"}
            ]
        })
        .to_string();
        let out: Value = serde_json::from_str(&save_inline(&context)).unwrap();
        let list = out["attachments"].as_array().unwrap();
        assert!(list[0].get("data").is_none());
        let path = list[0]["path"].as_str().unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"\x89PNG");
        assert_eq!(list[1]["skipped"], "too_large");
        assert_eq!(list[2]["skipped"], "unsaved");
        assert!(list[2].get("data").is_none());
        // Anything else passes unchanged.
        assert_eq!(save_inline("not json"), "not json");
        assert_eq!(save_inline(r#"{"number":3}"#), r#"{"number":3}"#);
    }
}
