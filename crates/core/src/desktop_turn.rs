//! Turns at the test desktops (#986, #995): every machine whose desktop workers may use is a
//! test desktop for its platform, and workers use each one session at a time through
//! `gitoodo desktop [--on NAME]`. The first desktop command of a worker takes the desktop when it
//! is free; a worker that finds it taken (or a person working there) waits with
//! `gitoodo desktop-turn [--on NAME] "WHAT"`, which reports the wait in its
//! [`crate::desktop_wait`] file so the board can say why it stands still, and gives it back with
//! `gitoodo desktop-turn [--on NAME] --done`. The lease of a desktop always lives on the machine
//! that owns it (under [`OWN`]), so a worker running there and one reaching it over SSH never
//! hold it at the same time.
use crate::desktop_wait::{DesktopWait, DesktopWaitReason};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The worker's session label (`Gitoodo repo#12`), set by the dispatcher.
pub const SESSION_ENV: &str = "GITOODO_DESKTOP_SESSION";
/// The desktops a worker may use, as a JSON list of [`Desktop`], set by the dispatcher.
pub const DESKTOPS_ENV: &str = "GITOODO_DESKTOPS";
/// The lease name of a machine's own desktop in its state folder.
pub const OWN: &str = "local";

/// One desktop a worker may use for checks in native apps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Desktop {
    /// The machine's name (`host:` labels, worker computer list).
    pub name: String,
    /// `macos`, `windows` or `linux`.
    pub platform: String,
    /// Seconds without input before a new turn starts there; 0 = act regardless.
    pub guard: u32,
    /// The machine the worker runs on (reached without `--on`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own: bool,
    /// A permission there still waits for the person at that machine.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_permission: bool,
}

/// The test desktops of this Gitoodo a worker on a worker computer cannot reach, as JSON
/// [`Elsewhere`], set by the dispatcher. Kept apart from [`DESKTOPS_ENV`] so an
/// older `gitoodo` on the worker computer, which knows nothing of it, never takes one of them for
/// a desktop it may use.
pub const ELSEWHERE_ENV: &str = "GITOODO_DESKTOPS_ELSEWHERE";

/// The test desktops of this Gitoodo that a worker cannot reach from where it runs: a worker on
/// a worker computer reaches only that computer's own desktop (the SSH sign-in for the others
/// stays on the main machine). Such a desktop is never used; the worker hands the issue over
/// with `gitoodo worker needs --desktop NAME`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Elsewhere {
    /// The machine the worker runs on.
    #[serde(default)]
    pub here: String,
    /// The desktops it cannot reach from there.
    #[serde(default)]
    pub desktops: Vec<Desktop>,
}

/// The desktops in [`DESKTOPS_ENV`]; empty outside a worker or when unreadable.
#[must_use]
pub fn desktops_from_env() -> Vec<Desktop> {
    std::env::var(DESKTOPS_ENV)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// The desktops in [`ELSEWHERE_ENV`]; empty outside a worker on a worker computer or when
/// unreadable.
#[must_use]
pub fn elsewhere_from_env() -> Elsewhere {
    std::env::var(ELSEWHERE_ENV)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// What a worker on the worker computer `here` is told when it asks for the desktop `name` that
/// only another machine reaches: hand the issue over, never ask a person to register it.
#[must_use]
pub fn hand_over_hint(name: &str, here: &str) -> String {
    let place = if here.is_empty() {
        "a worker computer".to_owned()
    } else {
        format!("the worker computer {here}")
    };
    format!(
        "{name} is a test desktop of this Gitoodo, but this worker runs on {place} and reaches \
         only its own desktop. Commit and run `gitoodo worker push`, then hand the issue over \
         with `gitoodo worker needs --desktop {name} --reason \"why\"` and stop: it goes on \
         from your branch on the main machine, which reaches {name}. Never ask a person to \
         register or set up {name}"
    )
}

/// The desktop a command means: `on` names one, `None` is the worker's own machine. A desktop
/// of `elsewhere` is never picked; its refusal says how to hand the issue over.
///
/// # Errors
/// Names the desktops the worker may use when `on` is none of them, or that there is none.
pub fn pick<'a>(
    desktops: &'a [Desktop],
    elsewhere: &Elsewhere,
    on: Option<&str>,
) -> Result<&'a Desktop, String> {
    let found = match on {
        Some(name) => desktops.iter().find(|d| d.name.eq_ignore_ascii_case(name)),
        None => desktops.iter().find(|d| d.own),
    };
    found.ok_or_else(|| {
        if let Some(other) = on.and_then(|name| {
            elsewhere
                .desktops
                .iter()
                .find(|d| d.name.eq_ignore_ascii_case(name))
        }) {
            return hand_over_hint(&other.name, &elsewhere.here);
        }
        let names: Vec<_> = desktops
            .iter()
            .map(|d| format!("{} ({})", d.name, d.platform))
            .collect();
        let wanted = on.map_or_else(
            || "this computer's desktop is not available to workers".to_owned(),
            |n| format!("{n} is not a test desktop for this worker"),
        );
        if names.is_empty() {
            format!("{wanted}; no desktop is available")
        } else {
            format!("{wanted}; use --on with one of: {}", names.join(", "))
        }
    })
}

/// Most desktops one `gitoodo worker needs --desktop` names.
pub const MAX_NEEDED: usize = 8;
/// Longest machine name `gitoodo worker needs --desktop` takes.
const MAX_NAME: usize = 64;

/// The machine names of `gitoodo worker needs --desktop` (separated by commas or spaces, each
/// once).
///
/// # Errors
/// None given, too many, or one that is no machine name.
pub fn parse_needed(value: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for name in value
        .split([',', ' '])
        .map(str::trim)
        .filter(|n| !n.is_empty())
    {
        let valid = name.len() <= MAX_NAME
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if !valid {
            let shown: String = name.chars().take(MAX_NAME).collect();
            return Err(format!(
                "`{shown}` is no machine name (letters, digits, `.`, `_` and `-` only)"
            ));
        }
        if !out.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            out.push(name.to_owned());
        }
    }
    if out.is_empty() {
        return Err("name the test desktop with --desktop NAME".into());
    }
    if out.len() > MAX_NEEDED {
        return Err(format!("at most {MAX_NEEDED} desktops"));
    }
    Ok(out)
}

/// A turn ends by itself after this long without a desktop command.
pub const HOLD_SECS: i64 = 600;

/// Who holds a desktop and until when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lease {
    pub holder: String,
    #[serde(default)]
    pub what: String,
    pub until: i64,
    /// When the holder's last desktop command ended (or the turn began): input after this moment
    /// came from a person, not from the worker. Absent in leases of older versions; then the
    /// last renewal counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acted: Option<i64>,
}

impl Lease {
    /// When the holder last acted; input after it (plus [`INPUT_SLACK_SECS`]) was a person's.
    #[must_use]
    pub fn acted_at(&self) -> i64 {
        self.acted.unwrap_or(self.until - HOLD_SECS)
    }
}

/// The answer to a request for the desktop; also the reply line of a remote request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "turn", rename_all = "snake_case")]
pub enum Turn {
    /// The caller holds the desktop now.
    Granted,
    /// Another session holds it.
    Busy { holder: String, what: String },
    /// Someone has used mouse or keyboard there within the guard, or since the holder's last
    /// command (then the turn has ended and the desktop is the person's again).
    Person,
    /// macOS refuses desktop control there: these permissions are missing for the program the
    /// workers run under (#1451). No turn until they are granted.
    Permission { missing: Vec<String> },
}

/// Seconds of input the worker's own command may still cause after it ended (events the system
/// delivers late), so they are not taken for a person.
pub const INPUT_SLACK_SECS: i64 = 2;

pub(crate) fn file_name(target: &str) -> String {
    target
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// The lease file of `target`, replaced on renewal and removed on release.
#[must_use]
pub fn lease_path(state_dir: &Path, target: &str) -> PathBuf {
    state_dir
        .join(crate::desktop_wait::DIR)
        .join(format!("{}.lease", file_name(target)))
}

fn with_lock<T>(
    state_dir: &Path,
    target: &str,
    f: impl FnOnce(&Path) -> std::io::Result<T>,
) -> std::io::Result<T> {
    let dir = state_dir.join(crate::desktop_wait::DIR);
    std::fs::create_dir_all(&dir)?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(format!("{}.lock", file_name(target))))?;
    lock.lock()?;
    f(&lease_path(state_dir, target))
}

fn read(path: &Path) -> Option<Lease> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn write(path: &Path, lease: &Lease, state_dir: &Path) -> std::io::Result<()> {
    let mut staged = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(state_dir))?;
    std::io::Write::write_all(&mut staged, &serde_json::to_vec(lease)?)?;
    staged.persist(path)?;
    Ok(())
}

/// The decisions about a desktop, one JSON line each, kept next to its lease
/// (`desktop-wait/<target>.turns`, the newest [`LOG_LIMIT`] bytes): who asked, what came of it
/// and the idle seconds measured then. No secrets, only session labels.
const LOG_LIMIT: u64 = 256 * 1024;

fn log_turn(path: &Path, now: i64, session: &str, outcome: &str, idle: Option<u64>) {
    use std::io::Write as _;
    let log = path.with_extension("turns");
    if std::fs::metadata(&log).is_ok_and(|m| m.len() > LOG_LIMIT) {
        let _ = std::fs::rename(&log, log.with_extension("turns.1"));
    }
    let line = serde_json::json!({
        "at": now,
        "session": session,
        "turn": outcome,
        "idle_secs": idle,
    });
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
    {
        let _ = writeln!(file, "{line}");
    }
}

/// Takes (or keeps) the desktop `target` for `session` at `now`. `idle` measures how long
/// nobody has used that desktop (when known); it runs once per request under a `guard` (the
/// seconds required, 0 = act regardless), for a new turn as for the holder's next command:
///
/// * a new turn starts only after `guard` seconds without input;
/// * input after the holder's last command ended ([`acted`]) is a person at the desktop: the
///   turn ends at once and the desktop is theirs again ([`Turn::Person`] for everybody), so a
///   worker never keeps acting while someone works there.
///
/// # Errors
/// The state folder cannot be read or written.
pub fn take(
    state_dir: &Path,
    target: &str,
    session: &str,
    what: &str,
    now: i64,
    idle: impl FnOnce() -> Option<u64>,
    guard: u32,
) -> std::io::Result<Turn> {
    with_lock(state_dir, target, |path| {
        let mut current = read(path).filter(|lease| lease.until > now);
        let measured = if guard > 0 { idle() } else { None };
        // Someone used the desktop after the holder's last command: the turn is over.
        if let (Some(lease), Some(secs)) = (current.as_ref(), measured) {
            let last_input = now - i64::try_from(secs).unwrap_or(i64::MAX);
            if last_input > lease.acted_at() + INPUT_SLACK_SECS {
                std::fs::remove_file(path)?;
                log_turn(path, now, &lease.holder, "ended_by_person", measured);
                current = None;
            }
        }
        let ours = current
            .as_ref()
            .is_some_and(|lease| lease.holder == session);
        if let Some(lease) = current.as_ref().filter(|_| !ours) {
            return Ok(Turn::Busy {
                holder: lease.holder.clone(),
                what: lease.what.clone(),
            });
        }
        if !ours && measured.is_some_and(|secs| secs < u64::from(guard)) {
            log_turn(path, now, session, "person", measured);
            return Ok(Turn::Person);
        }
        let (what, acted) = match current {
            Some(lease) => {
                let acted = lease.acted_at();
                let what = if what.is_empty() {
                    lease.what
                } else {
                    what.to_owned()
                };
                (what, acted)
            }
            None => (what.to_owned(), now),
        };
        if !ours {
            log_turn(path, now, session, "granted", measured);
        }
        write(
            path,
            &Lease {
                holder: session.to_owned(),
                what,
                until: now + HOLD_SECS,
                acted: Some(acted),
            },
            state_dir,
        )?;
        Ok(Turn::Granted)
    })
}

/// What [`take`] would answer `session` at `now`, without taking the desktop or logging a turn:
/// the dispatcher asks it before it moves a run to another machine for its desktop tests
/// (`desktop_move`). A turn a person ended is reported as [`Turn::Person`] but its lease stays
/// for [`take`] to remove.
///
/// # Errors
/// The state folder cannot be read.
pub fn peek(
    state_dir: &Path,
    target: &str,
    session: &str,
    now: i64,
    idle: impl FnOnce() -> Option<u64>,
    guard: u32,
) -> std::io::Result<Turn> {
    with_lock(state_dir, target, |path| {
        let current = read(path).filter(|lease| lease.until > now);
        let measured = if guard > 0 { idle() } else { None };
        if let (Some(lease), Some(secs)) = (current.as_ref(), measured) {
            let last_input = now - i64::try_from(secs).unwrap_or(i64::MAX);
            if last_input > lease.acted_at() + INPUT_SLACK_SECS {
                return Ok(Turn::Person);
            }
        }
        if let Some(lease) = current.filter(|lease| lease.holder != session) {
            return Ok(Turn::Busy {
                holder: lease.holder,
                what: lease.what,
            });
        }
        if measured.is_some_and(|secs| secs < u64::from(guard)) {
            return Ok(Turn::Person);
        }
        Ok(Turn::Granted)
    })
}

/// A desktop command of the current holder of `target` ended at `now`: input up to this moment
/// was the worker's own. Without a lease (a person outside a worker) nothing changes.
///
/// # Errors
/// The state folder cannot be read or written.
pub fn acted(state_dir: &Path, target: &str, now: i64) -> std::io::Result<()> {
    with_lock(state_dir, target, |path| {
        let Some(mut lease) = read(path).filter(|lease| lease.until > now) else {
            return Ok(());
        };
        lease.acted = Some(now);
        write(path, &lease, state_dir)
    })
}

/// A request for a machine's own desktop sent over SSH by a worker elsewhere
/// (`gitoodo desktop-turn --remote`): the lease lives on the machine that owns the desktop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteRequest {
    pub session: String,
    #[serde(default)]
    pub what: String,
    /// Seconds without input required for a new turn; 0 = act regardless.
    #[serde(default)]
    pub guard: u32,
    /// Give the desktop back instead of taking it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
    /// Only say whether a turn would be granted now ([`peek`]); nothing is taken. A machine
    /// with an older Gitoodo ignores the field and takes the turn, so the asker gives it back
    /// with `done` right after.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub probe: bool,
}

/// Gives the desktop back when `session` holds it; returns whether it did.
///
/// # Errors
/// The state folder cannot be read or written.
pub fn release(state_dir: &Path, target: &str, session: &str) -> std::io::Result<bool> {
    release_lease(state_dir, target, session).map(|lease| lease.is_some())
}

/// Like [`release`], but returns the lease it removed (`None`: `session` held none).
///
/// # Errors
/// The state folder cannot be written.
pub fn release_lease(
    state_dir: &Path,
    target: &str,
    session: &str,
) -> std::io::Result<Option<Lease>> {
    with_lock(state_dir, target, |path| match read(path) {
        Some(lease) if lease.holder == session => {
            std::fs::remove_file(path)?;
            Ok(Some(lease))
        }
        _ => Ok(None),
    })
}

/// The last lease of `target`, also one that has run out (`None` when it was given back or a
/// person ended it): [`crate::desktop_tidy`] reads from it when the holder last acted.
#[must_use]
pub fn last_lease(state_dir: &Path, target: &str) -> Option<Lease> {
    read(&lease_path(state_dir, target))
}

/// A wait that goes on within this many seconds of its last update is the same wait: a worker
/// asks again within 90 s of a `BUSY` or `PERSON`, so the wait keeps its start across its
/// requests and the dispatcher sees how long it really lasts (`desktop_move`).
pub const WAIT_CONTINUES_SECS: i64 = 300;

/// Writes (or with `Granted` removes) the worker's wait file for the board. A wait for the same
/// desktop that was updated within [`WAIT_CONTINUES_SECS`] keeps its start.
pub fn report_wait(wait_file: &Path, target: &str, turn: &Turn, since: i64, now: i64) {
    let reason = match turn {
        Turn::Granted => {
            let _ = std::fs::remove_file(wait_file);
            return;
        }
        Turn::Busy { .. } => DesktopWaitReason::Busy,
        Turn::Person => DesktopWaitReason::Person,
        Turn::Permission { .. } => DesktopWaitReason::Permission,
    };
    let earlier = std::fs::read(wait_file)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<DesktopWait>(&bytes).ok())
        .filter(|w| w.target == target && now - w.updated <= WAIT_CONTINUES_SECS)
        .map(|w| w.since);
    let wait = DesktopWait {
        target: target.to_owned(),
        reason,
        position: None,
        holder: match turn {
            Turn::Busy { holder, .. } => Some(holder.clone()),
            _ => None,
        },
        since: earlier.map_or(since, |e| e.min(since)),
        updated: now,
        no_other: false,
    };
    if let Some(dir) = wait_file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_vec(&wait) {
        let _ = std::fs::write(wait_file, text);
    }
}

/// Seconds since the last mouse or keyboard input on this computer's desktop; `None` where it is
/// not known (then only the line of sessions applies). macOS reads the HID system, which works
/// from an SSH session too. Windows asks `GetLastInputInfo` in the signed-in user's session; from
/// SSH (a remote turn) through the interactive bridge of [`crate::agent_desktop`], so a person at
/// that desktop is seen there as well. Without a signed-in session it is unknown, and the desktop
/// command itself reports that nobody is signed in. Linux has no common source and stays unknown.
#[must_use]
pub fn idle_seconds() -> Option<u64> {
    if cfg!(target_os = "macos") {
        let output = std::process::Command::new("/usr/sbin/ioreg")
            .args(["-c", "IOHIDSystem", "-d", "4"])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        return parse_idle(&String::from_utf8_lossy(&output.stdout));
    }
    if cfg!(windows) {
        return windows_idle();
    }
    None
}

/// PowerShell that prints the seconds since the last input of the session it runs in.
const WINDOWS_IDLE: &str = r#"Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class GitoodoIdle {
  [StructLayout(LayoutKind.Sequential)] struct Info { public uint Size; public uint Time; }
  [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref Info info);
  public static long Seconds() {
    var info = new Info(); info.Size = (uint)Marshal.SizeOf(info);
    if (!GetLastInputInfo(ref info)) return -1;
    return (long)(unchecked((uint)Environment.TickCount - info.Time) / 1000);
  }
}
'@
[GitoodoIdle]::Seconds()"#;

fn windows_idle() -> Option<u64> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    // Encoded: Windows PowerShell drops the script's double quotes when it passes `-Command` on
    // to another program (the bridge), and the script then fails.
    let encoded: Vec<u8> = WINDOWS_IDLE
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let args: Vec<String> = vec![
        "-NoProfile".to_owned(),
        "-NonInteractive".to_owned(),
        "-EncodedCommand".to_owned(),
        STANDARD.encode(encoded),
    ];
    let stdout = if crate::agent_desktop::needs_bridge() {
        crate::agent_desktop::interactive_output(std::path::Path::new("powershell.exe"), &args, 60)?
    } else {
        let output = std::process::Command::new("powershell.exe")
            .args(&args)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        output.stdout
    };
    parse_seconds(&String::from_utf8_lossy(&stdout))
}

/// The last non-negative number PowerShell printed.
fn parse_seconds(text: &str) -> Option<u64> {
    text.lines().rev().find_map(|line| line.trim().parse().ok())
}

/// `"HIDIdleTime" = 1234567890` (nanoseconds) from `ioreg`.
fn parse_idle(text: &str) -> Option<u64> {
    text.lines().find_map(|line| {
        let rest = line.split("\"HIDIdleTime\" = ").nth(1)?;
        let nanos: u64 = rest.trim().parse().ok()?;
        Some(nanos / 1_000_000_000)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_session_at_a_time_and_the_person_comes_first() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        assert_eq!(
            take(state, "local", "a", "check", 100, || Some(500), 120).unwrap(),
            Turn::Granted
        );
        assert_eq!(
            take(state, "local", "b", "", 110, || Some(500), 120).unwrap(),
            Turn::Busy {
                holder: "a".into(),
                what: "check".into()
            }
        );
        // The holder's own input (its command ended at 118) does not end its turn.
        acted(state, "local", 118).unwrap();
        assert_eq!(
            take(state, "local", "a", "", 120, || Some(2), 120).unwrap(),
            Turn::Granted
        );
        assert!(!release(state, "local", "b").unwrap());
        assert!(release(state, "local", "a").unwrap());
        assert_eq!(
            take(state, "local", "b", "", 130, || Some(10), 120).unwrap(),
            Turn::Person
        );
        assert_eq!(
            take(state, "local", "b", "", 130, || Some(10), 0).unwrap(),
            Turn::Granted
        );
        // An abandoned turn ends by itself.
        assert_eq!(
            take(state, "local", "c", "", 130 + HOLD_SECS + 1, || None, 120).unwrap(),
            Turn::Granted
        );
        // Desktops are independent.
        assert_eq!(
            take(state, "winpc", "a", "", 140, || None, 120).unwrap(),
            Turn::Granted
        );
    }

    /// A look for another machine's desktop takes nothing: it says what `take` would answer
    /// and leaves the line as it was.
    #[test]
    fn peek_answers_like_take_without_taking() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        assert_eq!(
            peek(state, "local", "probe", 100, || Some(500), 120).unwrap(),
            Turn::Granted
        );
        assert_eq!(
            peek(state, "local", "probe", 100, || Some(10), 120).unwrap(),
            Turn::Person
        );
        assert_eq!(
            peek(state, "local", "probe", 100, || Some(10), 0).unwrap(),
            Turn::Granted
        );
        // Nothing was taken: another session still gets the desktop.
        assert_eq!(
            take(state, "local", "a", "check", 101, || Some(500), 120).unwrap(),
            Turn::Granted
        );
        assert_eq!(
            peek(state, "local", "probe", 102, || None, 0).unwrap(),
            Turn::Busy {
                holder: "a".into(),
                what: "check".into()
            }
        );
        // Input after the holder's last command: the desktop is the person's.
        assert_eq!(
            peek(state, "local", "probe", 200, || Some(1), 120).unwrap(),
            Turn::Person
        );
        assert!(release(state, "local", "a").unwrap());
        let request: RemoteRequest =
            serde_json::from_str(r#"{"session":"s","guard":120,"probe":true}"#).unwrap();
        assert!(request.probe && !request.done);
        let older: RemoteRequest = serde_json::from_str(r#"{"session":"s"}"#).unwrap();
        assert!(!older.probe);
    }

    /// The wait keeps its start across the worker's requests (it asks again within 90 s), so
    /// the dispatcher sees how long it really lasts; a new wait or another desktop starts anew.
    #[test]
    fn a_wait_keeps_its_start_across_requests() {
        let dir = tempfile::tempdir().unwrap();
        let file = crate::desktop_wait::path_for(dir.path(), "acc/o/r#1");
        let load = |now| crate::desktop_wait::parse(&std::fs::read_to_string(&file).unwrap(), now);
        report_wait(&file, "mac", &Turn::Person, 100, 150);
        report_wait(&file, "mac", &Turn::Person, 240, 260);
        assert_eq!(load(260).unwrap().since, 100);
        // Another desktop is another wait.
        report_wait(&file, "winpc", &Turn::Person, 270, 280);
        assert_eq!(load(280).unwrap().since, 270);
        // A wait long over does not count.
        report_wait(&file, "winpc", &Turn::Person, 900, 900);
        assert_eq!(load(900).unwrap().since, 900);
    }

    #[test]
    fn waits_are_reported_for_the_board_and_cleared_on_the_turn() {
        let dir = tempfile::tempdir().unwrap();
        let file = crate::desktop_wait::path_for(dir.path(), "acc/o/r#1");
        let busy = Turn::Busy {
            holder: "Gitoodo r#2".into(),
            what: String::new(),
        };
        report_wait(&file, "local", &busy, 5, 9);
        let wait = crate::desktop_wait::load(dir.path(), "acc/o/r#1", 10).unwrap();
        assert_eq!(wait.reason, DesktopWaitReason::Busy);
        assert_eq!(wait.holder.as_deref(), Some("Gitoodo r#2"));
        report_wait(&file, "local", &Turn::Granted, 5, 11);
        assert!(!file.exists());
    }

    #[test]
    fn idle_time_comes_from_the_hid_system_or_powershell() {
        let text = "    | |   \"HIDIdleTime\" = 2500000000\n";
        assert_eq!(parse_idle(text), Some(2));
        assert_eq!(parse_idle("nothing"), None);
        assert_eq!(parse_seconds("warning\r\n42\r\n"), Some(42));
        assert_eq!(parse_seconds("-1\r\n"), None);
    }

    /// "Always" (guard 0) never measures; under a guard every request measures once, the
    /// holder's next command as well as a new turn.
    #[test]
    fn idle_time_is_measured_for_every_request_under_a_guard() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let never = || -> Option<u64> { panic!("idle measured") };
        assert_eq!(
            take(state, OWN, "a", "", 1, never, 0).unwrap(),
            Turn::Granted
        );
        assert_eq!(
            take(state, OWN, "a", "", 2, never, 0).unwrap(),
            Turn::Granted
        );
        let calls = std::cell::Cell::new(0);
        let counted = || {
            calls.set(calls.get() + 1);
            Some(1000)
        };
        assert_eq!(
            take(state, OWN, "a", "", 3, counted, 600).unwrap(),
            Turn::Granted
        );
        assert_eq!(calls.get(), 1, "the holder's command is checked too");
    }

    /// A fake idle source: the desktop of a person who set "only after 10 minutes without
    /// input". A worker gets it only after 600 s of quiet; its own commands do not count as a
    /// person; the first input of the person after a command ends the turn at once, for the
    /// holder and for anyone waiting, and a new turn again needs 600 s of quiet.
    #[test]
    fn input_of_a_person_during_a_turn_ends_it() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let guard = 600;
        // The person typed 30 s ago: no turn.
        assert_eq!(
            take(state, OWN, "w1", "check", 1_000, || Some(30), guard).unwrap(),
            Turn::Person
        );
        // Ten minutes of quiet: the turn starts.
        assert_eq!(
            take(state, OWN, "w1", "check", 2_000, || Some(700), guard).unwrap(),
            Turn::Granted
        );
        // The worker clicks (its command runs 2_000..2_010, so the last input is at 2_010).
        acted(state, OWN, 2_010).unwrap();
        assert_eq!(
            take(state, OWN, "w1", "", 2_015, || Some(5), guard).unwrap(),
            Turn::Granted,
            "the worker's own input is not a person"
        );
        acted(state, OWN, 2_020).unwrap();
        // The person moves the mouse at 2_030; the worker's next command finds it.
        assert_eq!(
            take(state, OWN, "w2", "", 2_031, || Some(1), guard).unwrap(),
            Turn::Person,
            "another worker sees the person, not a busy desktop"
        );
        assert!(
            read(&lease_path(state, OWN)).is_none(),
            "the turn ended and the desktop is free of workers"
        );
        assert_eq!(
            take(state, OWN, "w1", "", 2_032, || Some(2), guard).unwrap(),
            Turn::Person,
            "the former holder does not act again"
        );
        // The decisions are kept with the idle seconds for later questions.
        let log = std::fs::read_to_string(lease_path(state, OWN).with_extension("turns")).unwrap();
        assert!(log.contains(r#""turn":"ended_by_person""#), "{log}");
        assert!(log.contains(r#""idle_secs":700"#), "{log}");
        // A turn written by an older version (no `acted`): its renewal counts.
        let old = Lease {
            holder: "w1".into(),
            what: String::new(),
            until: 3_000 + HOLD_SECS,
            acted: None,
        };
        write(&lease_path(state, OWN), &old, state).unwrap();
        assert_eq!(
            take(state, OWN, "w1", "", 3_010, || Some(1), guard).unwrap(),
            Turn::Person
        );
    }

    #[test]
    fn acted_without_a_turn_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        acted(dir.path(), OWN, 5).unwrap();
        assert!(read(&lease_path(dir.path(), OWN)).is_none());
    }

    #[test]
    fn a_command_picks_its_desktop_by_name_or_the_own_one() {
        let all = [
            Desktop {
                name: "mac".into(),
                platform: "macos".into(),
                guard: 120,
                own: true,
                needs_permission: false,
            },
            Desktop {
                name: "winpc".into(),
                platform: "windows".into(),
                guard: 0,
                own: false,
                needs_permission: true,
            },
        ];
        let none = Elsewhere::default();
        assert_eq!(pick(&all, &none, None).unwrap().name, "mac");
        assert_eq!(pick(&all, &none, Some("WINPC")).unwrap().name, "winpc");
        let missing = pick(&all, &none, Some("lab")).unwrap_err();
        assert!(
            missing.contains("mac (macos), winpc (windows)"),
            "{missing}"
        );
        assert!(pick(&all[1..], &none, None).unwrap_err().contains("--on"));
        assert!(pick(&[], &none, None).unwrap_err().contains("no desktop"));
        let text = serde_json::to_string(&all).unwrap();
        assert_eq!(serde_json::from_str::<Vec<Desktop>>(&text).unwrap(), all);
    }

    /// A worker on a worker computer that asks for a test desktop only the main machine reaches
    /// learns that it is registered and how to hand the issue over, never that it is missing.
    #[test]
    fn an_unreachable_desktop_is_never_picked_and_says_how_to_hand_over() {
        let own = [Desktop {
            name: "macbook-setup".into(),
            platform: "macos".into(),
            guard: 0,
            own: true,
            needs_permission: false,
        }];
        let elsewhere = Elsewhere {
            here: "macbook-setup".into(),
            desktops: vec![Desktop {
                name: "hpbox".into(),
                platform: "windows".into(),
                guard: 0,
                own: false,
                needs_permission: false,
            }],
        };
        let refused = pick(&own, &elsewhere, Some("HPBOX")).unwrap_err();
        for part in [
            "hpbox is a test desktop of this Gitoodo",
            "runs on the worker computer macbook-setup and reaches only its own desktop",
            "gitoodo worker needs --desktop hpbox --reason",
            "Never ask a person to register",
        ] {
            assert!(refused.contains(part), "missing {part}: {refused}");
        }
        assert!(!refused.contains("is not a test desktop"), "{refused}");
        // Its own desktop is still the default; an unknown name keeps the plain refusal.
        assert_eq!(pick(&own, &elsewhere, None).unwrap().name, "macbook-setup");
        assert!(
            pick(&own, &elsewhere, Some("lab"))
                .unwrap_err()
                .contains("lab is not a test desktop")
        );
        // An older dispatcher sets no list: nothing is read as reachable.
        let text = serde_json::to_string(&elsewhere).unwrap();
        assert_eq!(serde_json::from_str::<Elsewhere>(&text).unwrap(), elsewhere);
        assert_eq!(
            serde_json::from_str::<Elsewhere>("{}").unwrap(),
            Elsewhere::default()
        );
    }

    #[test]
    fn needed_desktops_are_machine_names() {
        assert_eq!(parse_needed("hpbox, lab hpbox").unwrap(), ["hpbox", "lab"]);
        assert!(parse_needed(" , ").is_err());
        assert!(parse_needed("../x").is_err());
        assert!(parse_needed("a;b").is_err());
        let many = (0..=MAX_NEEDED)
            .map(|i| format!("m{i}"))
            .collect::<Vec<_>>();
        assert!(parse_needed(&many.join(",")).is_err());
    }
}
