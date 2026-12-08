//! A running worker that waits for a test desktop (#986). Computer Use checks share one desktop
//! per machine: `cu task` waits in the target's first-come-first-served line while another session
//! holds it, or while the person at it works. The dispatcher hands each local worker a file path
//! in [`ENV`]; `cu` writes what it waits for there and removes the file once it has the desktop.
//! The classifier shows the wait in the read model, so the board says why the worker stands still.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Environment variable with the file `cu` writes while it waits.
pub const ENV: &str = "GITOODO_DESKTOP_WAIT";
/// Folder of the wait files in the state folder.
pub const DIR: &str = "desktop-wait";
/// A file not refreshed for this long is left over (the worker or `cu` ended without removing
/// it); `cu` rewrites it at every poll, at most every few seconds.
pub const STALE_AFTER_SECS: i64 = 60;

/// Why the worker waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesktopWaitReason {
    /// Another session holds the desktop, or others waited longer.
    Busy,
    /// Someone works at the test desktop; the worker waits until they pause.
    Person,
    /// macOS refuses desktop control there until a permission is granted (#1451); Gitoodo asks
    /// the person in the app, the worker does other work meanwhile.
    Permission,
}

/// What a worker waits for; part of the read model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopWait {
    /// The name of the machine whose desktop the worker waits for (#995); `local` in waits
    /// written before the per-machine desktops (the worker's own computer).
    pub target: String,
    pub reason: DesktopWaitReason,
    /// Place in the line, 1 = next.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<u32>,
    /// Who holds the desktop now (`user / session` label), if anyone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holder: Option<String>,
    /// Unix seconds since the wait began.
    pub since: i64,
    /// Unix seconds of the last update.
    pub updated: i64,
    /// The dispatcher looked for another machine to run the desktop tests and found none that
    /// fits (`desktop_move`); set when the read model is served, never by the worker.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_other: bool,
}

/// The wait file of the worker of `key` (`<account>/<owner/repo>#<number>`).
#[must_use]
pub fn path_for(state_dir: &Path, key: &str) -> PathBuf {
    let name: String = key
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    state_dir.join(DIR).join(format!("{name}.json"))
}

/// The wait of the worker of `key` at `now`; `None` without a file, with a broken or a stale one.
#[must_use]
pub fn load(state_dir: &Path, key: &str, now: i64) -> Option<DesktopWait> {
    let text = std::fs::read_to_string(path_for(state_dir, key)).ok()?;
    parse(&text, now)
}

/// [`load`] without the file.
#[must_use]
pub fn parse(text: &str, now: i64) -> Option<DesktopWait> {
    let wait: DesktopWait = serde_json::from_str(text).ok()?;
    (now - wait.updated <= STALE_AFTER_SECS).then_some(wait)
}

/// Removes the wait file of a worker that ended (best effort).
pub fn clear(state_dir: &Path, key: &str) {
    let _ = std::fs::remove_file(path_for(state_dir, key));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_keeps_keys_apart_and_inside_the_folder() {
        let dir = Path::new("/state");
        let a = path_for(dir, "acc/owner/repo#12");
        assert_eq!(a, Path::new("/state/desktop-wait/acc_owner_repo_12.json"));
        assert_ne!(a, path_for(dir, "acc/owner/repo#1"));
        assert!(path_for(dir, "../../x#1").starts_with("/state/desktop-wait"));
    }

    #[test]
    fn parse_reads_cu_file_and_drops_stale_ones() {
        let text = r#"{"target":"winpc","reason":"busy","position":2,"holder":"me / gitoodo#3",
            "remaining":40,"since":100,"updated":150}"#;
        let wait = parse(text, 160).expect("fresh");
        assert_eq!(wait.reason, DesktopWaitReason::Busy);
        assert_eq!(wait.position, Some(2));
        assert_eq!(wait.holder.as_deref(), Some("me / gitoodo#3"));
        assert!(parse(text, 150 + STALE_AFTER_SECS + 1).is_none());
        let person = r#"{"target":"local","reason":"person","position":1,"holder":null,"since":1,"updated":1}"#;
        assert_eq!(
            parse(person, 2).map(|w| w.reason),
            Some(DesktopWaitReason::Person)
        );
        assert!(parse("broken", 0).is_none());
    }

    #[test]
    fn load_and_clear_round_trip() {
        let dir = tempfile::tempdir().expect("tmp");
        let key = "acc/o/r#5";
        assert!(load(dir.path(), key, 10).is_none());
        let path = path_for(dir.path(), key);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        std::fs::write(
            &path,
            r#"{"target":"local","reason":"busy","since":5,"updated":9}"#,
        )
        .expect("write");
        assert_eq!(
            load(dir.path(), key, 10).map(|w| w.target),
            Some("local".to_owned())
        );
        clear(dir.path(), key);
        assert!(!path.exists());
    }
}
