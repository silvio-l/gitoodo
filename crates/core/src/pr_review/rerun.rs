//! A review a person starts again on purpose (#2386), in `<state dir>/pr-review-reruns.json`.
//!
//! Without a push the review answers a diff that did not change in content with its last result
//! ([`super::diff::fingerprint`]). A person with write access can start it again for the current
//! head anyway: with the comment [`COMMAND`] on the pull request, or with the action in the app's
//! review settings ([`request`]). Each head gets at most one forced run ([`grant`]); a second
//! command on the same head starts nothing, and the dispatcher says so on the pull request. The
//! dispatcher grants the request while it waits for the pull request's merge; the review job
//! takes the grant when it starts ([`pending`]) and marks it done when it ends ([`finish`]).
//!
//! The app only adds a [`Wanted`] entry; the dispatcher reads the head and decides. No token,
//! no comment text is kept.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError};

pub const FILE_NAME: &str = "pr-review-reruns.json";

/// The comment that starts the review again: alone on the first line of a comment on the
/// pull request's conversation, case and surrounding blanks do not matter.
pub const COMMAND: &str = "/gitoodo review";

/// Grants are kept this long (their head no longer matters after a merge).
const KEEP_SECS: i64 = 30 * 24 * 3600;

/// A request of the app the dispatcher has not read within this long is dropped (the pull
/// request is no longer waited for).
const WANTED_SECS: i64 = 24 * 3600;

static WRITE: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

/// Whether a comment's `body` is the [`COMMAND`].
#[must_use]
pub fn is_command(body: &str) -> bool {
    body.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .is_some_and(|line| line.eq_ignore_ascii_case(COMMAND))
}

/// A forced run the app asked for, before the dispatcher read the head.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wanted {
    pub key: String,
    pub pull: u64,
    pub at: i64,
}

/// The forced run of one head.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Granted {
    pub key: String,
    pub pull: u64,
    pub head: String,
    pub at: i64,
    /// The review ran on it (or tried): the head has had its forced run.
    #[serde(default)]
    pub done: bool,
}

/// The file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reruns {
    #[serde(default)]
    pub wanted: Vec<Wanted>,
    #[serde(default)]
    pub granted: Vec<Granted>,
}

/// What a request on a head comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grant {
    /// The review starts again for the head.
    Granted,
    /// The head already had (or has waiting) its forced run: nothing starts.
    Used,
}

/// Where the forced run of one pull request stands, for the app.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// None asked for.
    #[default]
    None,
    /// The app asked; the dispatcher has not read it yet.
    Wanted,
    /// Granted, the review has not run yet.
    Pending,
    /// The head `head` had its forced run.
    Used,
}

impl Reruns {
    /// Records the app's request for `key`'s pull request `pull`; `false` when one waits already.
    pub fn want(&mut self, key: &str, pull: u64, now: i64) -> bool {
        if self.wanted.iter().any(|w| w.key == key && w.pull == pull) {
            return false;
        }
        self.wanted.push(Wanted {
            key: key.to_owned(),
            pull,
            at: now,
        });
        true
    }

    /// Takes the app's request for `key`'s pull request `pull`, if there is one.
    pub fn take_wanted(&mut self, key: &str, pull: u64) -> bool {
        let before = self.wanted.len();
        self.wanted.retain(|w| !(w.key == key && w.pull == pull));
        self.wanted.len() != before
    }

    /// Grants the forced run of `head`: at most one per head.
    pub fn grant(&mut self, key: &str, pull: u64, head: &str, now: i64) -> Grant {
        if self.granted.iter().any(|g| g.key == key && g.head == head) {
            return Grant::Used;
        }
        self.granted.push(Granted {
            key: key.to_owned(),
            pull,
            head: head.to_owned(),
            at: now,
            done: false,
        });
        Grant::Granted
    }

    /// Whether `head` of `key` has a forced run that has not run yet.
    #[must_use]
    pub fn pending(&self, key: &str, head: &str) -> bool {
        self.granted
            .iter()
            .any(|g| g.key == key && g.head == head && !g.done)
    }

    /// Marks the forced run of `head` as done.
    pub fn finish(&mut self, key: &str, head: &str) -> bool {
        let mut changed = false;
        for g in &mut self.granted {
            if g.key == key && g.head == head && !g.done {
                g.done = true;
                changed = true;
            }
        }
        changed
    }

    /// Where the forced run of `key`'s pull request `pull` stands on `head` (the last head the
    /// review saw).
    #[must_use]
    pub fn state(&self, key: &str, pull: u64, head: &str) -> State {
        if self.wanted.iter().any(|w| w.key == key && w.pull == pull) {
            return State::Wanted;
        }
        match self
            .granted
            .iter()
            .find(|g| g.key == key && g.pull == pull && g.head == head)
        {
            Some(g) if g.done => State::Used,
            Some(_) => State::Pending,
            None => State::None,
        }
    }

    fn prune(&mut self, now: i64) {
        self.wanted.retain(|w| now - w.at <= WANTED_SECS);
        self.granted.retain(|g| now - g.at <= KEEP_SECS);
    }
}

#[must_use]
pub fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

/// The file; a missing or broken one holds nothing.
#[must_use]
pub fn load(state_dir: &Path) -> Reruns {
    std::fs::read_to_string(path_in(state_dir))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save(state_dir: &Path, reruns: &Reruns) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    let path = path_in(state_dir);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(reruns).map_err(std::io::Error::other)?,
    )?;
    std::fs::rename(&tmp, &path)
}

/// Reads the file, applies `change` and writes it back when `change` says it changed.
fn update<T>(
    state_dir: &Path,
    now: i64,
    change: impl FnOnce(&mut Reruns) -> (T, bool),
) -> std::io::Result<T> {
    let _guard = WRITE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut reruns = load(state_dir);
    let (out, changed) = change(&mut reruns);
    if changed {
        reruns.prune(now);
        save(state_dir, &reruns)?;
    }
    Ok(out)
}

/// The app's "Review again" on `key`'s pull request `pull`: `false` when one waits already.
///
/// # Errors
/// The file cannot be written.
pub fn request(state_dir: &Path, key: &str, pull: u64, now: i64) -> std::io::Result<bool> {
    update(state_dir, now, |r| {
        let added = r.want(key, pull, now);
        (added, added)
    })
}

/// Takes the app's request on `key`'s pull request `pull` (the dispatcher, while it waits).
#[must_use]
pub fn take_wanted(state_dir: &Path, key: &str, pull: u64, now: i64) -> bool {
    if !load(state_dir)
        .wanted
        .iter()
        .any(|w| w.key == key && w.pull == pull)
    {
        return false;
    }
    update(state_dir, now, |r| {
        let taken = r.take_wanted(key, pull);
        (taken, taken)
    })
    .unwrap_or(false)
}

/// Grants the forced run of `head` ([`Reruns::grant`]).
///
/// # Errors
/// The file cannot be written.
pub fn grant(
    state_dir: &Path,
    key: &str,
    (pull, head): (u64, &str),
    now: i64,
) -> std::io::Result<Grant> {
    update(state_dir, now, |r| {
        let grant = r.grant(key, pull, head, now);
        (grant, grant == Grant::Granted)
    })
}

/// Whether `head` of `key` has a forced run waiting.
#[must_use]
pub fn pending(state_dir: &Path, key: &str, head: &str) -> bool {
    load(state_dir).pending(key, head)
}

/// Marks the forced run of `head` as done.
///
/// # Errors
/// The file cannot be written.
pub fn finish(state_dir: &Path, key: &str, head: &str, now: i64) -> std::io::Result<()> {
    update(state_dir, now, |r| ((), r.finish(key, head)))
}

/// What a `/gitoodo review` comment comes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// The author has no write access: nothing starts, nothing is written, no answer.
    Refused,
    /// The repository's review is off: nothing starts, the answer says so.
    Off,
    /// The review starts again for the head.
    Granted,
    /// The head already had (or has waiting) its forced run: nothing starts, the answer says so.
    Used,
}

/// Decides a `/gitoodo review` comment on `key`'s pull request `pull` at `head` by an author
/// with `permission`, in a repository whose review is on (`review_on`): only write access or
/// more grants, and each head at most once ([`grant`]).
///
/// # Errors
/// The file cannot be written.
pub fn on_command(
    state_dir: &Path,
    key: &str,
    (pull, head): (u64, &str),
    (permission, review_on): (crate::orchestration::trust::Permission, bool),
    now: i64,
) -> std::io::Result<Command> {
    if !permission.trusted() {
        return Ok(Command::Refused);
    }
    if !review_on {
        return Ok(Command::Off);
    }
    Ok(match grant(state_dir, key, (pull, head), now)? {
        Grant::Granted => Command::Granted,
        Grant::Used => Command::Used,
    })
}

/// Drops everything of `key` (its pull request merged or closed).
///
/// # Errors
/// The file cannot be written.
pub fn clear(state_dir: &Path, key: &str, now: i64) -> std::io::Result<()> {
    update(state_dir, now, |r| {
        let before = (r.wanted.len(), r.granted.len());
        r.wanted.retain(|w| w.key != key);
        r.granted.retain(|g| g.key != key);
        ((), before != (r.wanted.len(), r.granted.len()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_stands_alone_on_the_first_line() {
        assert!(is_command("/gitoodo review"));
        assert!(is_command(
            "\n  /Gitoodo Review  \nbecause the instructions changed"
        ));
        assert!(!is_command("please /gitoodo review"));
        assert!(!is_command("/gitoodo reviewed"));
        assert!(!is_command(""));
    }

    /// Contract (#2386): at most one forced run per head; a second request on the same head
    /// starts nothing, a new head can be forced again.
    #[test]
    fn one_forced_run_per_head() {
        let mut r = Reruns::default();
        assert_eq!(r.grant("a/o/r#1", 5, "h1", 10), Grant::Granted);
        assert!(r.pending("a/o/r#1", "h1"));
        assert_eq!(
            r.grant("a/o/r#1", 5, "h1", 11),
            Grant::Used,
            "still waiting"
        );
        assert!(r.finish("a/o/r#1", "h1"));
        assert!(!r.pending("a/o/r#1", "h1"));
        assert_eq!(r.grant("a/o/r#1", 5, "h1", 12), Grant::Used, "already ran");
        assert_eq!(r.state("a/o/r#1", 5, "h1"), State::Used);
        assert_eq!(r.grant("a/o/r#1", 5, "h2", 13), Grant::Granted);
        assert_eq!(r.grant("a/o/r#2", 6, "h1", 13), Grant::Granted, "per issue");
    }

    /// Contract (#2386): only people with write access (or more) start the review again; anyone
    /// else's command starts nothing and leaves no trace; a second command on the same head
    /// starts nothing either.
    #[test]
    fn only_write_access_starts_the_review_again_once_per_head() {
        use crate::orchestration::trust::Permission;
        let dir = tempfile::tempdir().unwrap();
        let at = (5, "h1");
        for permission in [Permission::Read, Permission::Unknown] {
            assert_eq!(
                on_command(dir.path(), "a/o/r#1", at, (permission, true), 10).unwrap(),
                Command::Refused
            );
        }
        assert!(!pending(dir.path(), "a/o/r#1", "h1"));
        assert_eq!(
            load(dir.path()),
            Reruns::default(),
            "a refusal writes nothing"
        );
        assert_eq!(
            on_command(dir.path(), "a/o/r#1", at, (Permission::Write, false), 10).unwrap(),
            Command::Off
        );
        assert_eq!(load(dir.path()), Reruns::default());
        assert_eq!(
            on_command(dir.path(), "a/o/r#1", at, (Permission::Write, true), 11).unwrap(),
            Command::Granted
        );
        assert!(pending(dir.path(), "a/o/r#1", "h1"));
        for permission in [Permission::Admin, Permission::Maintain] {
            assert_eq!(
                on_command(dir.path(), "a/o/r#1", at, (permission, true), 12).unwrap(),
                Command::Used,
                "one forced run per head"
            );
        }
        assert_eq!(
            on_command(
                dir.path(),
                "a/o/r#1",
                (5, "h2"),
                (Permission::Admin, true),
                13
            )
            .unwrap(),
            Command::Granted,
            "a new head can be forced again"
        );
    }

    #[test]
    fn the_apps_request_waits_until_the_dispatcher_takes_it() {
        let dir = tempfile::tempdir().unwrap();
        assert!(request(dir.path(), "a/o/r#1", 5, 100).unwrap());
        assert!(!request(dir.path(), "a/o/r#1", 5, 101).unwrap(), "once");
        assert_eq!(load(dir.path()).state("a/o/r#1", 5, "h1"), State::Wanted);
        assert!(
            !take_wanted(dir.path(), "a/o/r#1", 6, 102),
            "another pull request"
        );
        assert!(take_wanted(dir.path(), "a/o/r#1", 5, 102));
        assert!(!take_wanted(dir.path(), "a/o/r#1", 5, 103), "taken once");
        assert_eq!(
            grant(dir.path(), "a/o/r#1", (5, "h1"), 103).unwrap(),
            Grant::Granted
        );
        assert!(pending(dir.path(), "a/o/r#1", "h1"));
        finish(dir.path(), "a/o/r#1", "h1", 104).unwrap();
        assert_eq!(load(dir.path()).state("a/o/r#1", 5, "h1"), State::Used);
        clear(dir.path(), "a/o/r#1", 105).unwrap();
        assert_eq!(load(dir.path()), Reruns::default());
    }
}
