//! Closing what a worker opened on a test desktop (#2824). When a session's turn at a desktop
//! begins, the apps with a window there are noted; when the turn ends, the apps that started
//! since then are closed, gracefully first and by force only when that fails. A turn ends when
//! the worker gives the desktop back (`gitoodo desktop-turn --done`), when the next session takes
//! a desktop whose turn ran out, or when the satellite finds it ran out.
//!
//! Apps that ran before the turn stay, and so does every app when a person used the desktop after
//! the worker's last command: what started then may be theirs. An app that started during the
//! turn but shares its name with one that ran before is left open as well, because closing goes
//! by name. Windows a worker opened in an app that was already running are the worker's to close
//! (its brief says so).
//!
//! The note lives next to the turn's lease (`desktop-wait/<target>.before`) on the machine that
//! owns the desktop; Agent Desktop commands reach its desktop session through the caller's `run`.

use crate::desktop_turn::{INPUT_SLACK_SECS, Lease};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// An app with a window on the desktop (`agent-desktop list-apps`, presentation `foreground`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub name: String,
    pub instance: String,
}

/// The apps that had a window when `session`'s turn began.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Before {
    pub session: String,
    pub since: i64,
    pub instances: Vec<String>,
}

/// What the closing did, by app name.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// Closed as when a person quits them.
    pub closed: Vec<String>,
    /// Closed by force after the graceful close failed (an open dialog, for example).
    pub forced: Vec<String>,
    /// Started during the turn, but left open: another instance of that name ran before.
    pub left: Vec<String>,
    /// Still open: neither close worked.
    pub failed: Vec<String>,
}

/// Which new apps to close and which to leave open.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Plan {
    pub close: Vec<String>,
    pub left: Vec<String>,
}

/// Apps never closed, even when they started during a turn: the desktop's own shell, Gitoodo and
/// Agent Desktop. A test build of Gitoodo is the worker's to close.
const KEEP: &[&str] = &[
    "finder",
    "explorer",
    "explorer.exe",
    "gitoodo",
    "gitoodo.exe",
    "gitoodo service",
    "gitoodoservice",
    "agent-desktop",
    "agent-desktop.exe",
];

/// Runs one Agent Desktop command in the desktop's session and returns its stdout when it
/// succeeded.
pub type Run<'a> = &'a mut dyn FnMut(&[&str]) -> Option<Vec<u8>>;

/// The apps with a window in a `list-apps` reply; `None` when the reply is unreadable or failed.
#[must_use]
pub fn parse(reply: &[u8]) -> Option<Vec<App>> {
    let value: serde_json::Value = serde_json::from_slice(reply).ok()?;
    if value["ok"] != serde_json::Value::Bool(true) {
        return None;
    }
    let apps = value["data"]["apps"].as_array()?;
    Some(
        apps.iter()
            .filter(|app| app["presentation"] == "foreground")
            .filter_map(|app| {
                Some(App {
                    name: app["name"].as_str()?.to_owned(),
                    instance: app["process_instance"].as_str()?.to_owned(),
                })
            })
            .collect(),
    )
}

/// The apps of `now` that started after `before` was noted, each name once.
#[must_use]
pub fn plan(before: &Before, now: &[App]) -> Plan {
    let ran = |app: &App| before.instances.contains(&app.instance);
    let mut plan = Plan::default();
    for app in now.iter().filter(|app| !ran(app)) {
        let name = app.name.as_str();
        let lower = name.to_lowercase();
        if KEEP.contains(&lower.as_str()) || plan.close.iter().chain(&plan.left).any(|n| n == name)
        {
            continue;
        }
        let older = now
            .iter()
            .any(|other| other.name.eq_ignore_ascii_case(name) && ran(other));
        if older {
            plan.left.push(name.to_owned());
        } else {
            plan.close.push(name.to_owned());
        }
    }
    plan
}

/// Whether someone used mouse or keyboard after the holder last acted (`idle`: seconds since the
/// last input there; unknown counts as nobody).
fn person_since(acted: i64, now: i64, idle: impl FnOnce() -> Option<u64>) -> bool {
    idle().is_some_and(|secs| {
        now - i64::try_from(secs).unwrap_or(i64::MAX) > acted + INPUT_SLACK_SECS
    })
}

fn path(state_dir: &Path, target: &str) -> PathBuf {
    state_dir
        .join(crate::desktop_wait::DIR)
        .join(format!("{}.before", crate::desktop_turn::file_name(target)))
}

/// The note of the turn at `target`, if one is open.
#[must_use]
pub fn load(state_dir: &Path, target: &str) -> Option<Before> {
    serde_json::from_slice(&std::fs::read(path(state_dir, target)).ok()?).ok()
}

fn save(state_dir: &Path, target: &str, before: &Before) -> std::io::Result<()> {
    let file = path(state_dir, target);
    let dir = file.parent().unwrap_or(state_dir);
    std::fs::create_dir_all(dir)?;
    let mut staged = tempfile::NamedTempFile::new_in(dir)?;
    std::io::Write::write_all(&mut staged, &serde_json::to_vec(before)?)?;
    staged.persist(&file)?;
    Ok(())
}

fn forget(state_dir: &Path, target: &str) {
    let _ = std::fs::remove_file(path(state_dir, target));
}

/// Serializes the note's readers and writers of `target` (begin, finish, sweep).
fn with_lock<T>(state_dir: &Path, target: &str, f: impl FnOnce() -> T) -> std::io::Result<T> {
    let dir = state_dir.join(crate::desktop_wait::DIR);
    std::fs::create_dir_all(&dir)?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(format!(
            "{}.tidy.lock",
            crate::desktop_turn::file_name(target)
        )))?;
    lock.lock()?;
    Ok(f())
}

fn replied_ok(reply: Option<Vec<u8>>) -> bool {
    reply
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .is_some_and(|value| value["ok"] == serde_json::Value::Bool(true))
}

/// Closes the apps that started since `before`; `None` when the desktop's apps cannot be read.
fn close_new(before: &Before, run: Run<'_>) -> Option<Outcome> {
    let now = parse(&run(&["list-apps"])?)?;
    let plan = plan(before, &now);
    let mut outcome = Outcome {
        left: plan.left,
        ..Outcome::default()
    };
    for name in plan.close {
        if replied_ok(run(&["close-app", &name])) {
            outcome.closed.push(name);
        } else if replied_ok(run(&["close-app", &name, "--force"])) {
            outcome.forced.push(name);
        } else {
            outcome.failed.push(name);
        }
    }
    Some(outcome)
}

/// Closes what the session of a note left behind when its turn ran out and nobody used the
/// desktop after its last command; forgets the note either way.
fn close_left(
    state_dir: &Path,
    target: &str,
    before: &Before,
    lease: Option<&Lease>,
    now: i64,
    idle: impl FnOnce() -> Option<u64>,
    run: Run<'_>,
) -> Option<Outcome> {
    forget(state_dir, target);
    // No lease of that session: a person ended its turn (the lease is gone), so what started
    // since may be theirs.
    let lease = lease.filter(|lease| lease.holder == before.session)?;
    if person_since(lease.acted_at(), now, idle) {
        return None;
    }
    close_new(before, run)
}

/// After `session` was granted the desktop at `target`: closes what an earlier session left
/// behind (`previous`: the lease as it was before this grant), then notes the apps that have a
/// window now. Nothing when this session's turn is already noted, and no note when the apps
/// cannot be read (then nothing is closed at its end).
///
/// # Errors
/// The state folder cannot be written.
pub fn begin(
    state_dir: &Path,
    target: &str,
    session: &str,
    previous: Option<&Lease>,
    now: i64,
    idle: impl FnOnce() -> Option<u64>,
    run: Run<'_>,
) -> std::io::Result<Option<Outcome>> {
    with_lock(state_dir, target, || {
        let mut outcome = None;
        match load(state_dir, target) {
            Some(before) if before.session == session => return Ok(None),
            Some(before) => {
                outcome = close_left(state_dir, target, &before, previous, now, idle, &mut *run);
            }
            None => {}
        }
        if let Some(apps) = run(&["list-apps"]).and_then(|reply| parse(&reply)) {
            save(
                state_dir,
                target,
                &Before {
                    session: session.to_owned(),
                    since: now,
                    instances: apps.into_iter().map(|app| app.instance).collect(),
                },
            )?;
        }
        Ok(outcome)
    })?
}

/// `session` gives the desktop at `target` back: releases its lease
/// ([`crate::desktop_turn::release_lease`]) and closes the apps that started during its turn,
/// unless a person used the desktop after its last command. Returns whether it held the desktop
/// and what was closed.
///
/// # Errors
/// The state folder cannot be read or written.
pub fn finish(
    state_dir: &Path,
    target: &str,
    session: &str,
    now: i64,
    idle: impl FnOnce() -> Option<u64>,
    run: Run<'_>,
) -> std::io::Result<(bool, Option<Outcome>)> {
    with_lock(state_dir, target, || {
        let lease = crate::desktop_turn::release_lease(state_dir, target, session)?;
        let held = lease.is_some();
        let outcome = match load(state_dir, target) {
            Some(before) if before.session == session => {
                close_left(state_dir, target, &before, lease.as_ref(), now, idle, run)
            }
            _ => None,
        };
        Ok((held, outcome))
    })?
}

/// The satellite's look at `target`: closes what a session left when its turn ran out and no
/// other session took the desktop since. A turn that still runs stays as it is.
///
/// # Errors
/// The state folder cannot be read or written.
pub fn sweep(
    state_dir: &Path,
    target: &str,
    now: i64,
    idle: impl FnOnce() -> Option<u64>,
    run: Run<'_>,
) -> std::io::Result<Option<Outcome>> {
    with_lock(state_dir, target, || {
        let before = load(state_dir, target)?;
        let lease = crate::desktop_turn::last_lease(state_dir, target);
        if lease
            .as_ref()
            .is_some_and(|lease| lease.holder == before.session && lease.until > now)
        {
            return None;
        }
        close_left(state_dir, target, &before, lease.as_ref(), now, idle, run)
    })
}

#[cfg(test)]
mod tests;
