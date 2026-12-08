//! The window's last view (#940): a compact copy of what the window showed (repo list, questions
//! and tasks, dashboard rows, counts, the release planning's last report with its own read time,
//! #1694), so the next start paints it at once and replaces it part
//! by part as the forges answer. The window composes it; this module only cleans and stores it.
//!
//! Stored in `start-view.json` in the app's state folder. It is local only: not part of the
//! settings export and never sent anywhere. It holds what the window already showed (titles,
//! numbers, issue texts the user's own token read), never a token or another secret: keys that
//! name a secret are dropped and every text passes the log redaction
//! ([`crate::logging::redact::scrub`]: registered tokens, token prefixes, URL credentials).

use super::StoreError;
use super::fsutil::write_atomic;
use crate::logging::redact::scrub;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// File name in the state folder.
pub const FILE: &str = "start-view.json";
/// Format of the file; another version is ignored (the next save replaces it).
pub const VERSION: u64 = 1;
/// Largest file written. A bigger view first loses its long texts, then is not stored at all.
pub const MAX_BYTES: usize = 4 * 1024 * 1024;

/// Field names whose values never reach the file, matched case-insensitively as substrings
/// (`auth` only exactly, so `author` stays).
const SECRET_KEY_PARTS: &[&str] = &[
    "token",
    "password",
    "passwd",
    "secret",
    "cookie",
    "credential",
    "authorization",
    "api_key",
    "apikey",
    "private_key",
];

/// Long texts left out when the view is too big: they only feed the detail, which reads the
/// issue again anyway.
const BULKY_KEYS: &[&str] = &["body", "comments"];

fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

fn is_secret_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    key == "auth" || SECRET_KEY_PARTS.iter().any(|part| key.contains(part))
}

/// `value` without secret keys and with every text redacted; `bulky` also drops the long texts.
fn clean(value: Value, bulky: bool) -> Value {
    match value {
        Value::String(text) => Value::String(scrub(&text)),
        Value::Array(items) => Value::Array(items.into_iter().map(|v| clean(v, bulky)).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .filter(|(key, _)| !is_secret_key(key))
                .filter(|(key, _)| !bulky || !BULKY_KEYS.contains(&key.as_str()))
                .map(|(key, v)| (key, clean(v, bulky)))
                .collect::<Map<String, Value>>(),
        ),
        other => other,
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// The file content for `view`: cleaned, stamped with the version and the time; `None` when it
/// stays above [`MAX_BYTES`] even without its long texts.
fn encode(view: Value, saved_at: u64) -> Result<Option<Vec<u8>>, StoreError> {
    for bulky in [false, true] {
        let envelope = serde_json::json!({
            "schema_version": VERSION,
            "saved_at": saved_at,
            "view": clean(view.clone(), bulky),
        });
        let bytes = serde_json::to_vec(&envelope)?;
        if bytes.len() <= MAX_BYTES {
            return Ok(Some(bytes));
        }
    }
    Ok(None)
}

/// Stores `view` (any JSON object the window composed). A view that is too big removes an older
/// file instead, so the next start never shows a view older than the last one that fitted.
///
/// # Errors
/// The file could not be written or removed.
pub fn save_start_view(dir: &Path, view: Value) -> Result<(), StoreError> {
    if !view.is_object() {
        return Ok(());
    }
    match encode(view, now_ms())? {
        Some(bytes) => write_atomic(&path(dir), &bytes),
        None => match std::fs::remove_file(path(dir)) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
            _ => Ok(()),
        },
    }
}

/// The stored view with `savedAt` (unix ms) added, as the window reads it; `None` when there is
/// none, it is damaged or of another version.
#[must_use]
pub fn load_start_view(dir: &Path) -> Option<Value> {
    let bytes = std::fs::read(path(dir)).ok()?;
    if bytes.len() > MAX_BYTES {
        return None;
    }
    let mut envelope: Value = serde_json::from_slice(&bytes).ok()?;
    if envelope.get("schema_version").and_then(Value::as_u64) != Some(VERSION) {
        return None;
    }
    let saved_at = envelope.get("saved_at").and_then(Value::as_u64)?;
    let mut view = envelope.get_mut("view").map(Value::take)?;
    let fields = view.as_object_mut()?;
    fields.insert("savedAt".into(), Value::from(saved_at));
    Some(view)
}

/// Removes the stored view (an account removed, the settings reset).
pub fn clear_start_view(dir: &Path) {
    std::fs::remove_file(path(dir)).ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn view() -> Value {
        json!({
            "accounts": [{ "id": "a1", "kind": "gitea", "label": "Forge", "base_url": "https://git.example.org", "login": "alex" }],
            "snapshots": [{
                "account": "a1",
                "questions": [{ "repo": "o/r", "number": 7, "title": "Which database?", "body": "Pick one", "author": "agent" }],
                "dashboard": [{ "full_name": "o/r", "counts": [] }],
                "repos": ["o/r"],
                "synced": true
            }],
            "counts": { "questions": 1, "tasks": 0, "approvals": 0, "total": 1, "unseen": 0 }
        })
    }

    #[test]
    fn a_saved_view_comes_back_with_its_time() {
        let dir = tempfile::tempdir().expect("dir");
        save_start_view(dir.path(), view()).expect("save");
        let mut loaded = load_start_view(dir.path()).expect("load");
        let saved_at = loaded
            .as_object_mut()
            .and_then(|o| o.remove("savedAt"))
            .and_then(|v| v.as_u64());
        assert!(saved_at.is_some_and(|t| t > 0));
        assert_eq!(loaded, view());
    }

    #[test]
    fn releases_are_stored_with_their_time_and_without_secrets() {
        let dir = tempfile::tempdir().expect("dir");
        let mut with_releases = view();
        with_releases["releases"] = json!({
            "at": 1_763_904_720_000_u64,
            "report": {
                "polled_at": "2026-11-23T13:32:00Z",
                "repos": [{
                    "account_id": "a1",
                    "full_name": "o/r",
                    "release": {
                        "enabled": true,
                        "items": [{ "number": 7, "title": "Ship https://alex:hunter2hunter2@git.example.org/o/r" }],
                        "releases": [{ "title": "v1.2.0" }],
                        "token": "plain-secret-value"
                    }
                }]
            }
        });
        save_start_view(dir.path(), with_releases).expect("save");
        let text = std::fs::read_to_string(path(dir.path())).expect("read");
        assert!(!text.contains("plain-secret-value"));
        assert!(!text.contains("hunter2hunter2"));
        let loaded = load_start_view(dir.path()).expect("load");
        let releases = &loaded["releases"];
        assert_eq!(releases["at"], 1_763_904_720_000_u64);
        let repo = &releases["report"]["repos"][0];
        assert_eq!(repo["full_name"], "o/r");
        assert_eq!(repo["release"]["releases"][0]["title"], "v1.2.0");
        assert!(repo["release"].get("token").is_none());
    }

    #[test]
    fn nothing_stored_or_damaged_or_foreign_reads_as_none() {
        let dir = tempfile::tempdir().expect("dir");
        assert_eq!(load_start_view(dir.path()), None);
        std::fs::write(path(dir.path()), b"{not json").expect("write");
        assert_eq!(load_start_view(dir.path()), None);
        let newer = json!({ "schema_version": VERSION + 1, "saved_at": 1, "view": view() });
        std::fs::write(path(dir.path()), newer.to_string()).expect("write");
        assert_eq!(load_start_view(dir.path()), None);
    }

    #[test]
    fn secrets_never_reach_the_file() {
        // A made-up token, split so no secret scanner takes the source for a real one.
        const FAKE_GH: &str = concat!("gh", "p_abcdefghijklmnopqrstuvwxyz0123456789");
        let dir = tempfile::tempdir().expect("dir");
        let registered = "f3a9c1d2e4b5a6978877665544332211aabbccdd";
        crate::logging::redact::register_secret(registered);
        let leaky = json!({
            "accounts": [{ "id": "a1", "token": "plain-secret-value", "apiKey": "k-123456789", "Authorization": "Bearer abc" }],
            "snapshots": [{
                "account": "a1",
                "questions": [{
                    "title": "Clone from https://alex:hunter2hunter2@git.example.org/o/r",
                    "author": "agent",
                    "url": "https://git.example.org/o/r/issues/7",
                    "note": format!("leaked {registered} and {FAKE_GH}")
                }],
                "error": null
            }],
            "client_secret": "s3cr3t", "password": "pw", "cookie": "c=1"
        });
        save_start_view(dir.path(), leaky).expect("save");
        let text = std::fs::read_to_string(path(dir.path())).expect("read");
        for secret in [
            "plain-secret-value",
            "k-123456789",
            "Bearer abc",
            "hunter2hunter2",
            registered,
            FAKE_GH,
            "s3cr3t",
            "\"pw\"",
            "c=1",
        ] {
            assert!(!text.contains(secret), "{secret} reached the file");
        }
        // What the window needs stays: titles, authors, issue links.
        assert!(text.contains("\"author\":\"agent\""));
        assert!(text.contains("https://git.example.org/o/r/issues/7"));
        assert!(text.contains("git.example.org/o/r"));
    }

    #[test]
    fn a_big_view_drops_its_long_texts_and_a_huge_one_is_not_kept() {
        let dir = tempfile::tempdir().expect("dir");
        let long = "x".repeat(MAX_BYTES);
        let big = json!({ "snapshots": [{ "account": "a1", "questions": [{ "title": "kept", "body": long }] }] });
        save_start_view(dir.path(), big).expect("save");
        let loaded = load_start_view(dir.path()).expect("load");
        let question = &loaded["snapshots"][0]["questions"][0];
        assert_eq!(question["title"], "kept");
        assert!(question.get("body").is_none());

        let huge =
            json!({ "snapshots": [{ "account": "a1", "titles": vec!["t".repeat(1024); 5000] }] });
        save_start_view(dir.path(), huge).expect("save");
        assert_eq!(load_start_view(dir.path()), None);
    }

    #[test]
    fn only_objects_are_stored_and_clear_removes_the_file() {
        let dir = tempfile::tempdir().expect("dir");
        save_start_view(dir.path(), json!([1, 2])).expect("save");
        assert!(!path(dir.path()).exists());
        save_start_view(dir.path(), view()).expect("save");
        clear_start_view(dir.path());
        assert_eq!(load_start_view(dir.path()), None);
    }
}
