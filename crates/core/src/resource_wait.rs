//! A worker that waits for a shared resource someone else holds (`gitoodo worker needs
//! --resource`): a slot on a test machine, a device, a benchmark host, a service another job
//! keeps busy. Waiting inside the run held a worker slot for the whole wait and ended as "no
//! result" once the background hold ran out, its measurements lost (whispaste #2467). Instead the
//! worker pushes its work and hands the issue back: the run ends without counting as a failure,
//! the slot is freed, and the issue goes on from its branch after a pause.
//!
//! Gitoodo knows nothing about the resource itself: the name is the worker's own words for it
//! (shown in the log and the run's result), and the pause is the worker's estimate of when it is
//! free (`--minutes`), or, without one, a pause that doubles with each wait on the same issue.
//! After [`MAX_WAITS`] waits the issue no longer waits by itself: the worker is told to ask a
//! person, and a hand-back from a worker machine stalls the issue ("wait limit reached").
//!
//! The dispatcher keeps its holds in `<state dir>/resource-waits.json` ([`Holds`]), so a restart
//! keeps both the pause and the count of waits; the classifier shows a held issue on the board as
//! waiting for its resource until the hold ends ([`ResourceWait`]). A person who answers the
//! resolver's question with "wait until the resource is free" starts such a hold as well.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Longest resource name.
pub const MAX_NAME: usize = 80;
/// Shortest pause a worker may name.
pub const MIN_MINUTES: u32 = 5;
/// Longest pause, named or doubled.
pub const MAX_MINUTES: u32 = 8 * 60;
/// The first pause without an estimate; it doubles with each further wait on the same issue.
pub const DEFAULT_MINUTES: u32 = 30;
/// Waits on one issue before it no longer waits by itself.
pub const MAX_WAITS: u32 = 6;

/// What a worker waits for: the resource in its own words and its estimate of the wait.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceNeed {
    pub name: String,
    /// Minutes until the resource is likely free; `None`: unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u32>,
}

/// The resource name a worker gave: one line of printable characters, trimmed, at most
/// [`MAX_NAME`] bytes.
///
/// # Errors
/// A worker-readable reason.
pub fn parse_name(value: &str) -> Result<String, String> {
    let name = value.trim();
    if name.is_empty() {
        return Err("name the resource you wait for with --resource NAME".into());
    }
    if name.len() > MAX_NAME {
        return Err(format!("the resource name is longer than {MAX_NAME} bytes"));
    }
    if name.chars().any(char::is_control) {
        return Err("the resource name must be one line without control characters".into());
    }
    Ok(name.to_owned())
}

/// The `--minutes` a worker gave.
///
/// # Errors
/// Not a number from [`MIN_MINUTES`] to [`MAX_MINUTES`].
pub fn parse_minutes(value: &str) -> Result<u32, String> {
    value
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|m| (MIN_MINUTES..=MAX_MINUTES).contains(m))
        .ok_or_else(|| {
            format!("--minutes takes a number of minutes from {MIN_MINUTES} to {MAX_MINUTES}")
        })
}

/// The pause in seconds before the issue starts again after its `waits`-th wait (0 for the
/// first): the worker's estimate within the bounds, or, without one, [`DEFAULT_MINUTES`]
/// doubled per earlier wait, at most [`MAX_MINUTES`].
#[must_use]
pub fn pause_secs(minutes: Option<u32>, waits: u32) -> i64 {
    let minutes = minutes.map_or_else(
        || DEFAULT_MINUTES.saturating_mul(1_u32 << waits.min(8)),
        |m| m.max(MIN_MINUTES),
    );
    i64::from(minutes.min(MAX_MINUTES)) * 60
}

/// What the worker reads once its hand-back is taken.
pub const ACCEPTED: &str = "recorded: this run ends now without counting as a failure and frees \
     its slot; the issue goes on from your branch once the wait is over (work you did not push \
     with `gitoodo worker push` may stay behind). Stop now: open no pull request for this issue \
     and ask nobody about the resource.";

/// What the worker reads when its issue waited [`MAX_WAITS`] times already.
#[must_use]
pub fn exhausted(name: &str) -> String {
    format!(
        "the issue waited {MAX_WAITS} times for a busy resource already and no longer waits by \
         itself. Finish without `{name}` if you can and say what is left unchecked; otherwise ask \
         a person with `gitoodo ask` how to go on (wait longer, free the resource, or drop that \
         part)."
    )
}

/// The file of the dispatcher's holds in its state folder.
pub const FILE_NAME: &str = "resource-waits.json";

/// How long the count of an issue's waits is kept past the end of its last hold: a wait soon
/// after still counts on, one much later starts afresh.
pub const WAITS_KEPT_SECS: i64 = 86_400;

/// One issue's wait for a resource: held off every machine until `until` (unix seconds), its
/// `waits`-th wait lately.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    pub until: i64,
    pub waits: u32,
    pub resource: String,
}

impl Hold {
    /// Whether the record still counts at `now`: its hold lasts, or it ended less than
    /// [`WAITS_KEPT_SECS`] ago.
    #[must_use]
    pub const fn counts(&self, now: i64) -> bool {
        self.until > now.saturating_sub(WAITS_KEPT_SECS)
    }
}

/// The holds by work key (`account/owner/repo#n`).
pub type Holds = BTreeMap<String, Hold>;

/// Where the holds live below `state_dir`.
#[must_use]
pub fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

/// The holds that still count at `now` ([`Hold::counts`]); expired records are dropped, a missing
/// or unreadable file reads as none.
#[must_use]
pub fn load(state_dir: &Path, now: i64) -> Holds {
    let mut holds: Holds = std::fs::read(path_in(state_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    holds.retain(|_, h| h.counts(now));
    holds
}

/// Writes `holds` (through a temporary file, so a reader never sees half of it).
///
/// # Errors
/// The file cannot be written.
pub fn save(state_dir: &Path, holds: &Holds) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    let path = path_in(state_dir);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(holds).map_err(std::io::Error::other)?,
    )?;
    std::fs::rename(&tmp, &path)
}

/// Holds `key` for its next wait for `need` at `now` ([`pause_secs`]) and returns the hold's end,
/// or `None` once the issue waited [`MAX_WAITS`] times lately: it no longer waits by itself.
/// Records that no longer count are dropped on the way.
pub fn hold(holds: &mut Holds, key: &str, need: &ResourceNeed, now: i64) -> Option<i64> {
    holds.retain(|_, h| h.counts(now));
    let waits = holds.get(key).map_or(0, |h| h.waits);
    if waits >= MAX_WAITS {
        return None;
    }
    let until = now.saturating_add(pause_secs(need.minutes, waits));
    holds.insert(
        key.to_owned(),
        Hold {
            until,
            waits: waits.saturating_add(1),
            resource: need.name.clone(),
        },
    );
    Some(until)
}

/// The waits `key` had lately at `now`.
#[must_use]
pub fn waits(holds: &Holds, key: &str, now: i64) -> u32 {
    holds
        .get(key)
        .filter(|h| h.counts(now))
        .map_or(0, |h| h.waits)
}

/// The hold of `key` while it lasts at `now`.
#[must_use]
pub fn held<'a>(holds: &'a Holds, key: &str, now: i64) -> Option<&'a Hold> {
    holds.get(key).filter(|h| h.until > now)
}

/// A held issue in the read model: what it waits for and until when (unix seconds). The board
/// shows it as waiting instead of ready.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceWait {
    pub resource: String,
    pub until: i64,
}

impl From<&Hold> for ResourceWait {
    fn from(hold: &Hold) -> Self {
        Self {
            resource: hold.resource.clone(),
            until: hold.until,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lab(minutes: Option<u32>) -> ResourceNeed {
        ResourceNeed {
            name: "test machine slot".into(),
            minutes,
        }
    }

    /// A hold lasts for its pause, counts its waits, refuses after the last one and starts afresh
    /// a day after the last hold.
    #[test]
    fn holds_count_their_waits_and_end() {
        let mut holds = Holds::new();
        let (key, now) = ("a/o/r#1", 1_000_000);
        assert_eq!(held(&holds, key, now), None);
        let until = hold(&mut holds, key, &lab(Some(90)), now).unwrap();
        assert_eq!(until, now + 90 * 60);
        assert_eq!(
            held(&holds, key, now + 1).unwrap().resource,
            "test machine slot"
        );
        assert_eq!(held(&holds, key, until), None, "over at its end");
        assert_eq!(waits(&holds, key, until), 1);
        let second = hold(&mut holds, key, &lab(None), until).unwrap();
        assert_eq!(second, until + 2 * 30 * 60, "the second pause doubles");
        let mut at = second;
        for _ in 2..MAX_WAITS {
            at = hold(&mut holds, key, &lab(Some(5)), at).unwrap();
        }
        assert_eq!(waits(&holds, key, at), MAX_WAITS);
        assert_eq!(hold(&mut holds, key, &lab(Some(5)), at), None);
        let later = at + WAITS_KEPT_SECS + 1;
        assert_eq!(waits(&holds, key, later), 0);
        assert!(hold(&mut holds, key, &lab(None), later).is_some());
        assert_eq!(waits(&holds, key, later), 1);
    }

    /// The holds survive a restart through the state file; records past the day they count are
    /// dropped on load, and a broken file reads as none.
    #[test]
    fn holds_survive_a_restart_and_expired_ones_are_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let now = 1_000_000;
        let mut holds = Holds::new();
        hold(&mut holds, "a/o/r#1", &lab(Some(60)), now).unwrap();
        holds.insert(
            "a/o/r#2".into(),
            Hold {
                until: now - WAITS_KEPT_SECS - 1,
                waits: 3,
                resource: "old".into(),
            },
        );
        save(dir.path(), &holds).unwrap();
        let read = load(dir.path(), now);
        assert_eq!(read.len(), 1);
        assert_eq!(read["a/o/r#1"].until, now + 3600);
        std::fs::write(path_in(dir.path()), "{broken").unwrap();
        assert!(load(dir.path(), now).is_empty());
    }

    #[test]
    fn names_are_one_trimmed_line() {
        assert_eq!(parse_name("  lab slot ").unwrap(), "lab slot");
        assert!(parse_name("   ").is_err());
        assert!(parse_name("a\nb").is_err());
        assert!(parse_name(&"x".repeat(MAX_NAME + 1)).is_err());
        assert_eq!(parse_name(&"x".repeat(MAX_NAME)).unwrap().len(), MAX_NAME);
    }

    #[test]
    fn minutes_stay_within_the_bounds() {
        assert_eq!(parse_minutes("45"), Ok(45));
        assert!(parse_minutes("4").is_err());
        assert!(parse_minutes("481").is_err());
        assert!(parse_minutes("soon").is_err());
        assert_eq!(parse_minutes(" 480 "), Ok(MAX_MINUTES));
    }

    /// The worker's estimate counts as given; without one the pause doubles per wait and stops
    /// at the longest pause.
    #[test]
    fn the_pause_follows_the_estimate_or_doubles() {
        assert_eq!(pause_secs(Some(90), 3), 90 * 60);
        assert_eq!(pause_secs(Some(1), 0), i64::from(MIN_MINUTES) * 60);
        assert_eq!(pause_secs(Some(10_000), 0), i64::from(MAX_MINUTES) * 60);
        assert_eq!(pause_secs(None, 0), 30 * 60);
        assert_eq!(pause_secs(None, 1), 60 * 60);
        assert_eq!(pause_secs(None, 2), 120 * 60);
        assert_eq!(pause_secs(None, 5), i64::from(MAX_MINUTES) * 60);
        assert_eq!(pause_secs(None, 40), i64::from(MAX_MINUTES) * 60);
    }

    #[test]
    fn an_unknown_estimate_is_not_sent() {
        let need = ResourceNeed {
            name: "lab".into(),
            minutes: None,
        };
        assert_eq!(
            serde_json::to_value(&need).unwrap(),
            serde_json::json!({"name": "lab"})
        );
    }
}
