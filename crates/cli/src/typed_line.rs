//! What a human left in a worker's input line (#883). A viewer who took over and typed without
//! pressing Enter leaves a half line in the agent's prompt; an instruction sent on top would be
//! glued to it and go off as one garbled message. Every key a typing viewer sends passes through
//! [`note`]; [`pending`] tells whether the line holds unsent text, and an instruction is refused
//! while it does. A started or restarted worker begins with an empty line ([`clear`]).
//!
//! The count is an estimate from the keys, not from the screen: printable characters add,
//! Backspace takes one away, Enter, Ctrl-C and Ctrl-U empty the line. Escape sequences (arrows,
//! focus reports, bracketed-paste markers) change nothing; pasted text counts like typed text.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

static LINES: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());
/// When a person last typed into each worker: a session someone talks to is theirs, the
/// dispatcher does not nudge or end it after a turn end.
static TYPED: Mutex<BTreeMap<String, std::time::Instant>> = Mutex::new(BTreeMap::new());

fn lines() -> std::sync::MutexGuard<'static, BTreeMap<String, usize>> {
    LINES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Characters left on the line after `bytes`, starting from `count`.
fn advance(mut count: usize, bytes: &[u8]) -> usize {
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' | b'\n' | 0x03 | 0x15 => count = 0,
            0x7f | 0x08 => count = count.saturating_sub(1),
            0x1b => {
                i += 1;
                // CSI (`ESC [ … final`) and SS3 (`ESC O x`); a lone ESC or `ESC x` is one key.
                match bytes.get(i) {
                    Some(b'[') => {
                        i += 1;
                        while i < bytes.len() && !(0x40..=0x7e).contains(&bytes[i]) {
                            i += 1;
                        }
                    }
                    Some(b'O') => i += 1,
                    _ => {}
                }
            }
            // UTF-8 continuation bytes belong to the character before.
            b if b >= 0x20 && (b & 0xc0) != 0x80 => count += 1,
            _ => {}
        }
        i += 1;
    }
    count
}

/// Keys a typing viewer sent to the worker of `issue`.
pub fn note(issue: &str, bytes: &[u8]) {
    if !bytes.is_empty() {
        TYPED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(issue.to_owned(), std::time::Instant::now());
    }
    let mut map = lines();
    let count = advance(map.get(issue).copied().unwrap_or(0), bytes);
    if count == 0 {
        map.remove(issue);
    } else {
        map.insert(issue.to_owned(), count);
    }
}

/// Whether a person typed into the worker of `issue` within `within`.
pub fn typed_within(issue: &str, within: std::time::Duration) -> bool {
    TYPED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(issue)
        .is_some_and(|at| at.elapsed() < within)
}

/// Unix seconds a person last typed into the worker of `issue`, for the run file: a dispatcher
/// that takes the worker over (#965) knows the session is theirs.
pub fn typed_at(issue: &str, now_unix: i64) -> Option<i64> {
    TYPED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(issue)
        .map(|at| {
            now_unix.saturating_sub(i64::try_from(at.elapsed().as_secs()).unwrap_or(i64::MAX))
        })
}

/// Takes over [`typed_at`] from the run file: a person typed `ago_secs` seconds ago.
pub fn restore_typed(issue: &str, ago_secs: i64) {
    let ago = std::time::Duration::from_secs(u64::try_from(ago_secs).unwrap_or(0));
    if let Some(at) = std::time::Instant::now().checked_sub(ago) {
        TYPED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(issue.to_owned(), at);
    }
}

/// Whether the worker's input line holds text a human typed and did not send.
pub fn pending(issue: &str) -> bool {
    lines().contains_key(issue)
}

/// The keys that put `line` into the input line of an `agent` (without Enter). The Codex
/// terminal UI takes a fast burst of keys as a paste and an Enter inside it as a line break, so
/// for Codex the line goes in as one bracketed paste (#934); the Enter follows as its own write.
/// Other agents get the plain text, as a human types it.
#[must_use]
pub fn keys(agent: Option<gitoodo_core::agent::AgentKind>, line: &str) -> Vec<u8> {
    if agent == Some(gitoodo_core::agent::AgentKind::Codex) {
        format!("\x1b[200~{line}\x1b[201~").into_bytes()
    } else {
        line.as_bytes().to_vec()
    }
}

/// A fresh worker: nothing typed yet.
pub fn clear(issue: &str) {
    lines().remove(issue);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session someone talked to stays theirs across a dispatcher change: the time goes into
    /// the run file and back.
    #[test]
    fn the_last_typing_outlives_a_dispatcher_change() {
        let (recent, old) = ("t/o/r#1", "t/o/r#2");
        restore_typed(recent, 30);
        restore_typed(old, 700);
        let within = std::time::Duration::from_secs(600);
        assert!(typed_within(recent, within));
        assert!(!typed_within(old, within));
        let at = typed_at(recent, 1_000_000).unwrap();
        assert!((999_969..=999_971).contains(&at), "{at}");
        assert_eq!(typed_at("t/o/r#3", 1_000_000), None);
    }

    #[test]
    fn typing_counts_and_enter_empties() {
        assert_eq!(advance(0, b"fix it"), 6);
        assert_eq!(advance(0, b"fix it\r"), 0);
        assert_eq!(advance(3, b"\x03"), 0);
        assert_eq!(advance(3, b"\x15"), 0);
    }

    #[test]
    fn backspace_takes_one_away_and_stops_at_zero() {
        assert_eq!(advance(2, b"\x7f"), 1);
        assert_eq!(advance(0, b"\x7f\x7f"), 0);
        assert_eq!(advance(0, b"ab\x7f\x7f"), 0);
    }

    #[test]
    fn escape_sequences_and_multibyte_characters() {
        assert_eq!(advance(0, b"\x1b[A\x1b[B\x1bOC\x1b[I"), 0);
        assert_eq!(advance(0, b"\x1b[200~ok\x1b[201~"), 2);
        assert_eq!(advance(0, "äö".as_bytes()), 2);
        assert_eq!(advance(1, b"\x1b"), 1);
    }

    #[test]
    fn codex_gets_the_line_as_one_paste() {
        use gitoodo_core::agent::AgentKind;
        assert_eq!(
            keys(Some(AgentKind::Codex), "go on"),
            b"\x1b[200~go on\x1b[201~"
        );
        assert_eq!(keys(Some(AgentKind::ClaudeCode), "go on"), b"go on");
        assert_eq!(keys(None, "go on"), b"go on");
    }

    #[test]
    fn note_pending_and_clear_per_issue() {
        let issue = "typed/o/r#1";
        assert!(!pending(issue));
        note(issue, b"half");
        assert!(pending(issue));
        assert!(!pending("typed/o/r#2"));
        note(issue, b"\r");
        assert!(!pending(issue));
        note(issue, b"again");
        clear(issue);
        assert!(!pending(issue));
    }

    #[test]
    fn typing_is_remembered_per_issue() {
        let issue = "typed/o/r#3";
        let minute = std::time::Duration::from_secs(60);
        assert!(!typed_within(issue, minute));
        note(issue, b"continue\r");
        assert!(typed_within(issue, minute));
        assert!(!typed_within(issue, std::time::Duration::ZERO));
        assert!(!typed_within("typed/o/r#4", minute));
    }
}
