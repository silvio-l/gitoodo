//! Log excerpt for feedback (#213): the user may attach the latest log entries, after seeing a
//! preview of exactly that text.
//!
//! Built by allowlist, not by redaction: of every JSON line only the timestamp, the level and the
//! `component/event` names survive, and each must match a narrow pattern. Messages and context
//! (hosts, repos, accounts, paths, status texts) never leave the app; a line that does not parse
//! or whose names look unusual is dropped entirely.

use std::path::Path;

use serde_json::Value;

use super::writer::LOG_FILE_NAME;

/// Entries attached at most; enough to see what happened right before the feedback.
pub const MAX_ENTRIES: usize = 20;

/// Only the tail of the file is read; a full 5 MiB file is never loaded.
const TAIL_BYTES: u64 = 64 * 1024;

const LEVELS: &[&str] = &["error", "warn", "info", "debug", "trace"];

/// Snake-case identifier, optionally dotted (`dispatch.host_wait`), as used for `event` and
/// `component` (at most 48 chars).
fn is_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 48
        && value.starts_with(|c: char| c.is_ascii_lowercase())
        && value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.'))
}

/// RFC 3339 timestamp as the log writes it (digits and `-:.TZ+`, at most 35 chars).
fn is_timestamp(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 35
        && value.starts_with(|c: char| c.is_ascii_digit())
        && value
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '-' | ':' | '.' | 'T' | 'Z' | '+'))
}

/// One log line reduced to `<ts> <level> <component>/<event>`; `None` drops the line.
#[must_use]
pub fn entry(line: &str) -> Option<String> {
    let value: Value = serde_json::from_str(line.trim()).ok()?;
    let field = |key: &str| value.get(key).and_then(Value::as_str);
    let ts = field("ts").filter(|ts| is_timestamp(ts))?;
    let level = field("level").filter(|level| LEVELS.contains(level))?;
    let component = field("component").filter(|name| is_name(name))?;
    let event = field("event").filter(|name| is_name(name))?;
    Some(format!("{ts} {level} {component}/{event}"))
}

/// The last `max` usable entries of `text`, oldest first.
#[must_use]
pub fn excerpt(text: &str, max: usize) -> Vec<String> {
    let mut entries: Vec<String> = text.lines().rev().filter_map(entry).take(max).collect();
    entries.reverse();
    entries
}

/// Reads the tail of the current log file in `dir`; no file (or no access) means no entries, so
/// the dialog offers no log choice.
#[must_use]
pub fn read_excerpt(dir: &Path, max: usize) -> Vec<String> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let Ok(mut file) = std::fs::File::open(dir.join(LOG_FILE_NAME)) else {
        return Vec::new();
    };
    let len = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    let start = len.saturating_sub(TAIL_BYTES);
    if file.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let mut bytes = Vec::new();
    if file.read_to_end(&mut bytes).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&bytes);
    // Reading from the middle of the file, the first line is cut; it then fails to parse.
    excerpt(&text, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = concat!(
        r#"{"ts":"2026-11-10T09:15:02.123Z","level":"warn","component":"sync","event":"sync_failed","msg":"run failed for alice on git.example.com","ctx":{"host":"git.example.com","repo":"alice/secret","path":"/Users/alice/.claude","token":"ghp"#,
        r#"_abcdefghijklmnopqrstuvwxyz0123456789"}}"#
    );

    #[test]
    fn keeps_only_time_level_and_names() {
        assert_eq!(
            entry(LINE).as_deref(),
            Some("2026-11-10T09:15:02.123Z warn sync/sync_failed")
        );
    }

    #[test]
    fn never_carries_message_or_context() {
        let out = excerpt(LINE, MAX_ENTRIES).join("\n");
        for secret in [
            "alice",
            "example.com",
            "secret",
            "/Users",
            "ghp_",
            "run failed",
        ] {
            assert!(!out.contains(secret), "{secret} leaked into {out}");
        }
    }

    #[test]
    fn drops_lines_with_unusual_values() {
        let bad = [
            r#"{"ts":"2026-11-10T09:15:02Z","level":"warn","component":"sync","event":"https://git.example.com/a"}"#,
            r#"{"ts":"2026-11-10T09:15:02Z","level":"warn","component":"Alice","event":"x"}"#,
            r#"{"ts":"alice","level":"warn","component":"sync","event":"x"}"#,
            r#"{"ts":"2026-11-10T09:15:02Z","level":"loud","component":"sync","event":"x"}"#,
            r#"{"ts":"2026-11-10T09:15:02Z","level":"info","component":"sync"}"#,
            r#"{"ts":"2026-11-10T09:15:02Z","level":"info","component":"sync","event":1}"#,
            "not json at all",
            "",
        ];
        for line in bad {
            assert_eq!(entry(line), None, "{line}");
        }
    }

    #[test]
    fn takes_the_latest_entries_oldest_first() {
        let text: String = (0..30)
            .map(|i| {
                format!(
                    r#"{{"ts":"2026-11-10T09:00:{i:02}Z","level":"info","component":"sync","event":"run_{i}"}}"#
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let out = excerpt(&format!("garbage\n{text}\n{{broken"), 3);
        assert_eq!(
            out,
            [
                "2026-11-10T09:00:27Z info sync/run_27",
                "2026-11-10T09:00:28Z info sync/run_28",
                "2026-11-10T09:00:29Z info sync/run_29",
            ]
        );
    }

    #[test]
    fn missing_log_means_no_entries() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_excerpt(dir.path(), MAX_ENTRIES).is_empty());
        std::fs::write(dir.path().join(LOG_FILE_NAME), format!("{LINE}\n")).unwrap();
        assert_eq!(read_excerpt(dir.path(), MAX_ENTRIES).len(), 1);
    }
}
