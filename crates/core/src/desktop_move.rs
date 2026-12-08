//! Desktop tests on another machine: a worker on this machine that waits for a test desktop
//! (someone works there, or another worker holds it) does not wait for hours while another worker
//! machine's desktop of the same system is free. After [`MOVE_AFTER_SECS`] of waiting the
//! dispatcher moves the run there once: its work is committed and pushed, the worker here ends and
//! the run goes on there with a note in the brief. An issue whose run waited for a desktop is
//! remembered ([`Needs`]), so its next start prefers a machine whose desktop is free right away.
//! The pure decisions live here; the dispatcher (`dispatcher_desktop.rs`) does the work.
use crate::desktop_wait::DesktopWait;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// A wait for a desktop this long moves the run to a free desktop elsewhere, if there is one.
pub const MOVE_AFTER_SECS: i64 = 180;
/// How often a waiting run looks for another machine again once none fitted.
pub const RECHECK_SECS: i64 = 60;
/// How long a look at another machine's desktop counts.
pub const PROBE_FRESH_SECS: i64 = 90;
/// How long "no other machine fits" counts on the board without a new look.
pub const NO_OTHER_FRESH_SECS: i64 = 3 * RECHECK_SECS;
/// How long an issue that needed a desktop is remembered without a new wait.
pub const NEED_KEEP_SECS: i64 = 14 * 24 * 3600;
/// File of the remembered desktop needs in the state folder.
const NEEDS: &str = "desktop-needs.json";
/// The session label of a look at another desktop (never holds it).
pub const PROBE_SESSION: &str = "Gitoodo desktop check";

/// Whether a worker has waited long enough for its desktop to move.
#[must_use]
pub fn due(wait: &DesktopWait, now: i64) -> bool {
    now - wait.since >= MOVE_AFTER_SECS
}

/// Whether a `host:` label pins the issue to one machine: it names a machine (by name or alias,
/// `names_machine`). A `host:` value that only stands for a system (`host:mac` without a machine
/// of that name) does not pin it; the run may go to any machine of that system.
#[must_use]
pub fn pinned(host_label: Option<&str>, names_machine: impl Fn(&str) -> bool) -> bool {
    host_label.is_some_and(|label| names_machine(label.trim()))
}

/// Another machine whose desktop could take the tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherDesktop {
    /// The machine's name.
    pub name: String,
    /// `macos`, `windows` or `linux`.
    pub platform: String,
    /// Its desktop setting: seconds without input before a turn, 0 = any time.
    pub guard: u32,
    /// The machine takes this run now: online, the agent ready, a free slot, its labels allow it.
    pub takes_worker: bool,
    /// The last look at its desktop: `Some(true)` when a turn would be granted now, `None` while
    /// no fresh look is in.
    pub free: Option<bool>,
}

/// What to do with a run that waits for a desktop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// Move it to this machine.
    Move(String),
    /// A look at a fitting machine's desktop is still under way: decide at the next round.
    Pending,
    /// No other machine fits: the run keeps waiting where it is.
    NoOther,
}

/// Where a run that waits for the desktop `waited` of `platform` can go: another machine of the
/// same system that takes the run and whose desktop is free now. Machines whose desktop may be
/// used any time come first, then by name, so the choice is stable.
#[must_use]
pub fn choose(platform: &str, waited: &str, others: &[OtherDesktop]) -> Choice {
    let fitting: Vec<&OtherDesktop> = others
        .iter()
        .filter(|d| {
            d.platform == platform && !d.name.eq_ignore_ascii_case(waited) && d.takes_worker
        })
        .collect();
    let best = fitting
        .iter()
        .filter(|d| d.free == Some(true))
        .min_by(|a, b| (a.guard > 0, &a.name).cmp(&(b.guard > 0, &b.name)));
    match best {
        Some(d) => Choice::Move(d.name.clone()),
        None if fitting.iter().any(|d| d.free.is_none()) => Choice::Pending,
        None => Choice::NoOther,
    }
}

/// What the board shows next to a desktop wait, written by the dispatcher next to the worker's
/// wait file (`desktop-wait/<key>.elsewhere.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Elsewhere {
    /// The dispatcher looked and no other machine fits.
    NoOther { at: i64 },
    /// The run was moved to `to` for its desktop tests.
    Moved { from: String, to: String, at: i64 },
}

fn elsewhere_path(state_dir: &Path, key: &str) -> PathBuf {
    crate::desktop_wait::path_for(state_dir, key).with_extension("elsewhere.json")
}

/// Records what the board shows for the run of `key` (best effort).
pub fn save_elsewhere(state_dir: &Path, key: &str, elsewhere: &Elsewhere) {
    let path = elsewhere_path(state_dir, key);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_vec(elsewhere) {
        let _ = std::fs::write(path, text);
    }
}

/// What the board shows for the run of `key`, if anything.
#[must_use]
pub fn load_elsewhere(state_dir: &Path, key: &str) -> Option<Elsewhere> {
    serde_json::from_slice(&std::fs::read(elsewhere_path(state_dir, key)).ok()?).ok()
}

/// Forgets it when the run ends (best effort).
pub fn clear_elsewhere(state_dir: &Path, key: &str) {
    let _ = std::fs::remove_file(elsewhere_path(state_dir, key));
}

/// The commit message of the work a run had not committed when it moved.
#[must_use]
pub fn wip_message(to: &str) -> String {
    format!("WIP: unfinished work, moved to {to} for desktop tests")
}

/// The brief's section for a run that was moved from `from` to `to` for its desktop tests.
#[must_use]
pub fn moved_note(from: &str, to: &str) -> String {
    format!(
        "## Moved here for desktop tests\nThis run started on `{from}` and was moved to this \
         computer (`{to}`) because the desktop there was not free for its desktop tests. The \
         earlier worker's commits are on your branch; a commit starting with `WIP:` holds what it \
         had not committed yet. Go on from there (you may amend or squash that commit), build \
         the app here and run the pending desktop tests on this computer's desktop."
    )
}

/// One remembered desktop need of an issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Need {
    /// The system of the desktop its run waited for.
    pub platform: String,
    /// Unix seconds of the last wait.
    pub at: i64,
}

/// Issues whose run waited for a desktop, by issue key (`desktop-needs.json` in the state
/// folder). Their next start prefers a machine whose desktop of that system is free.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Needs {
    #[serde(default)]
    pub issues: BTreeMap<String, Need>,
}

impl Needs {
    /// The remembered needs; empty when the file is missing or unreadable.
    #[must_use]
    pub fn load(state_dir: &Path) -> Self {
        std::fs::read(state_dir.join(NEEDS))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Writes the needs (best effort).
    pub fn save(&self, state_dir: &Path) {
        if let Ok(text) = serde_json::to_vec_pretty(self) {
            let _ = std::fs::create_dir_all(state_dir);
            let _ = std::fs::write(state_dir.join(NEEDS), text);
        }
    }

    /// Notes that the run of `key` waited for a desktop of `platform` at `now`; drops needs
    /// older than [`NEED_KEEP_SECS`]. Says whether anything changed worth writing (a new issue,
    /// another system, or the last note older than a minute).
    pub fn note(&mut self, key: &str, platform: &str, now: i64) -> bool {
        self.issues.retain(|_, n| now - n.at <= NEED_KEEP_SECS);
        let changed = self
            .issues
            .get(key)
            .is_none_or(|n| n.platform != platform || now - n.at > 60);
        if changed {
            self.issues.insert(
                key.to_owned(),
                Need {
                    platform: platform.to_owned(),
                    at: now,
                },
            );
        }
        changed
    }

    /// The system of the desktop the issue `key` needed, while remembered.
    #[must_use]
    pub fn platform(&self, key: &str, now: i64) -> Option<&str> {
        self.issues
            .get(key)
            .filter(|n| now - n.at <= NEED_KEEP_SECS)
            .map(|n| n.platform.as_str())
    }

    /// Forgets the issue `key` (it was finished); says whether it was remembered.
    pub fn forget(&mut self, key: &str) -> bool {
        self.issues.remove(key).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_wait::DesktopWaitReason;

    fn other(name: &str, platform: &str, guard: u32, free: Option<bool>) -> OtherDesktop {
        OtherDesktop {
            name: name.into(),
            platform: platform.into(),
            guard,
            takes_worker: true,
            free,
        }
    }

    fn wait(since: i64) -> DesktopWait {
        DesktopWait {
            target: "studio".into(),
            reason: DesktopWaitReason::Person,
            position: None,
            holder: None,
            since,
            updated: since,
            no_other: false,
        }
    }

    #[test]
    fn a_run_moves_only_after_the_wait_threshold() {
        assert!(!due(&wait(1000), 1000 + MOVE_AFTER_SECS - 1));
        assert!(due(&wait(1000), 1000 + MOVE_AFTER_SECS));
    }

    /// Only another machine of the same system that takes the run and whose desktop is free;
    /// "any time" before "when idle", then by name.
    #[test]
    fn the_target_is_a_free_desktop_of_the_same_system() {
        let none: [OtherDesktop; 0] = [];
        assert_eq!(choose("macos", "studio", &none), Choice::NoOther);
        let laptop = other("laptop", "macos", 0, Some(true));
        assert_eq!(
            choose("macos", "studio", std::slice::from_ref(&laptop)),
            Choice::Move("laptop".into())
        );
        // Another system (a Windows test) never fits a Mac.
        assert_eq!(
            choose("windows", "studio", std::slice::from_ref(&laptop)),
            Choice::NoOther
        );
        // The waited desktop itself is no alternative.
        assert_eq!(
            choose("macos", "LAPTOP", std::slice::from_ref(&laptop)),
            Choice::NoOther
        );
        // A busy desktop does not fit; a full machine neither.
        let busy = other("air", "macos", 120, Some(false));
        assert_eq!(
            choose("macos", "studio", std::slice::from_ref(&busy)),
            Choice::NoOther
        );
        let full = OtherDesktop {
            takes_worker: false,
            ..laptop.clone()
        };
        assert_eq!(choose("macos", "studio", &[full]), Choice::NoOther);
        // A look still under way: decide later.
        let unknown = other("mini", "macos", 0, None);
        assert_eq!(
            choose("macos", "studio", &[busy.clone(), unknown]),
            Choice::Pending
        );
        // "Any time" first, then by name.
        let idle = other("a-idle", "macos", 300, Some(true));
        assert_eq!(
            choose("macos", "studio", &[idle.clone(), laptop.clone(), busy]),
            Choice::Move("laptop".into())
        );
        let other_idle = other("b-idle", "macos", 60, Some(true));
        assert_eq!(
            choose("macos", "studio", &[other_idle, idle]),
            Choice::Move("a-idle".into())
        );
    }

    #[test]
    fn a_machine_name_pins_and_a_platform_alias_does_not() {
        let names = |label: &str| ["studio", "laptop"].contains(&label);
        assert!(pinned(Some("studio"), names));
        assert!(!pinned(Some("mac"), names));
        assert!(!pinned(None, names));
    }

    #[test]
    fn the_board_state_round_trips_and_goes_with_the_run() {
        let dir = tempfile::tempdir().unwrap();
        let key = "acc/o/r#7";
        assert!(load_elsewhere(dir.path(), key).is_none());
        let moved = Elsewhere::Moved {
            from: "studio".into(),
            to: "laptop".into(),
            at: 5,
        };
        save_elsewhere(dir.path(), key, &moved);
        assert_eq!(load_elsewhere(dir.path(), key), Some(moved));
        // Next to the wait file, never read as one.
        assert!(crate::desktop_wait::load(dir.path(), key, 5).is_none());
        clear_elsewhere(dir.path(), key);
        assert!(load_elsewhere(dir.path(), key).is_none());
    }

    #[test]
    fn needs_are_remembered_refreshed_and_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let mut needs = Needs::load(dir.path());
        assert!(needs.note("a/o/r#1", "macos", 100));
        assert!(!needs.note("a/o/r#1", "macos", 130));
        assert!(needs.note("a/o/r#1", "windows", 140));
        needs.save(dir.path());
        let mut back = Needs::load(dir.path());
        assert_eq!(back.platform("a/o/r#1", 200), Some("windows"));
        assert_eq!(back.platform("a/o/r#1", 140 + NEED_KEEP_SECS + 1), None);
        // An old need goes with the next note.
        assert!(back.note("a/o/r#2", "linux", 140 + NEED_KEEP_SECS + 1));
        assert!(!back.issues.contains_key("a/o/r#1"));
        assert!(back.forget("a/o/r#2"));
        assert!(!back.forget("a/o/r#2"));
    }

    #[test]
    fn the_brief_note_and_the_wip_commit_name_both_machines() {
        let note = moved_note("studio", "laptop");
        assert!(note.contains("`studio`") && note.contains("`laptop`"));
        assert!(note.contains("WIP:") && note.contains("desktop tests"));
        assert!(wip_message("laptop").starts_with("WIP: "));
    }
}
