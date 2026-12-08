//! Windows: the self-check and self-repair of the interactive session that desktop control
//! reaches from SSH (`agent_desktop::BRIDGE`, a short-lived scheduled task per command).
//!
//! A session can be signed in and still start nothing: every program a scheduled task starts
//! there hangs (seen with even `cmd.exe`), leftover `gitoodo-desktop-*` tasks and their stuck
//! PowerShell helpers pile up, and every desktop command ends with "no interactive Windows
//! session answered". That is Gitoodo's own fault to handle, never a question for a person.
//!
//! [`check`] therefore probes with a trivial task (`cmd.exe` echoing a word, [`PROBE_SECS`]); when
//! it does not answer, it ends Gitoodo's own stuck helpers and removes its leftover tasks
//! ([`Host::repair`]) and probes again. Only what that cannot fix is left for the person: nobody
//! signed in, a locked session, or a session that still starts nothing ([`Health::Stuck`]), which
//! the app shows as one guided recovery card for that computer. The newest result lives in
//! [`FILE`] in the state folder; desktop turns read it, and a broken one is checked again after
//! [`RECHECK_SECS`]. The decisions are pure ([`check`], [`Record::missing`]) and tested with a
//! mock [`Host`]; [`Windows`] runs the real commands.
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Duration;

/// File of the newest check in the state folder.
pub const FILE: &str = "desktop-session.json";
/// How long the trivial task may take before the session counts as not answering.
pub const PROBE_SECS: u32 = 20;
/// How old a broken record may be before a desktop turn checks again.
pub const RECHECK_SECS: i64 = 60;
/// How long a record counts at all (a turn without a younger one assumes the session works).
pub const FRESH_SECS: i64 = 15 * 60;
/// Helpers younger than this may belong to a command that is still starting; repair leaves them.
pub const REPAIR_GRACE_SECS: u32 = 10;
/// The missing "permission" of a computer where nobody is signed in or the session is locked.
pub const SIGNED_OUT: &str = "interactive_session";
/// The missing "permission" of a computer whose signed-in session starts no programs.
pub const STUCK: &str = "session_stuck";
/// Exit code of the bridge (and of `gitoodo desktop`) when no interactive session answered:
/// nobody signed in, or locked.
pub const NO_SESSION_EXIT: i32 = 124;
/// Exit code of `gitoodo desktop` when a signed-in session starts no programs even after repair.
pub const STUCK_EXIT: i32 = 125;

/// Whether someone is signed in at the computer's screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Session {
    /// Signed in and unlocked.
    Active,
    /// Signed in, the lock screen shows.
    Locked,
    /// Nobody of this account is signed in at the screen.
    SignedOut,
    /// Could not be read.
    Unknown,
}

impl Session {
    /// Parses the session script's one word.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        match text.trim() {
            "active" => Self::Active,
            "locked" => Self::Locked,
            "signed_out" => Self::SignedOut,
            _ => Self::Unknown,
        }
    }
}

/// What a repair removed of Gitoodo's own leftovers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repair {
    /// Scheduled tasks `gitoodo-desktop-*` stopped and removed.
    pub tasks: u32,
    /// Stuck helper processes ended (and what they started).
    pub processes: u32,
}

/// The state of desktop control in the interactive session after a check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    /// A task ran at once.
    Ok,
    /// It ran after Gitoodo ended its own stuck helpers.
    Repaired,
    /// Nobody is signed in: someone signs in at the computer.
    SignedOut,
    /// The session is locked: someone unlocks it.
    Locked,
    /// The bridge probe did not answer after repair.
    Stuck,
}

impl Health {
    /// Whether desktop commands can run.
    #[must_use]
    pub const fn works(self) -> bool {
        matches!(self, Self::Ok | Self::Repaired)
    }

    /// The missing "permission" the app and the dispatcher know, `None` while it works.
    #[must_use]
    pub const fn missing(self) -> Option<&'static str> {
        match self {
            Self::Ok | Self::Repaired => None,
            Self::SignedOut | Self::Locked => Some(SIGNED_OUT),
            Self::Stuck => Some(STUCK),
        }
    }

    /// The exit code `gitoodo desktop` ends with, `None` while it works.
    #[must_use]
    pub const fn exit_code(self) -> Option<i32> {
        match self {
            Self::Ok | Self::Repaired => None,
            Self::SignedOut | Self::Locked => Some(NO_SESSION_EXIT),
            Self::Stuck => Some(STUCK_EXIT),
        }
    }
}

/// The session as the permission list of a Windows computer (`interactive_session`, and
/// `session_stuck` while a signed-in session starts nothing), as the app and the dispatcher read
/// it (`agent_desktop::blocking`).
#[must_use]
pub fn permissions(health: Health) -> Vec<crate::agent_desktop::Permission> {
    let state = |missing: bool| if missing { "denied" } else { "granted" }.to_owned();
    let mut all = vec![crate::agent_desktop::Permission {
        name: SIGNED_OUT.to_owned(),
        state: state(health.missing() == Some(SIGNED_OUT)),
    }];
    if health == Health::Stuck {
        all.push(crate::agent_desktop::Permission {
            name: STUCK.to_owned(),
            state: state(true),
        });
    }
    all
}

/// The computer as [`check`] sees it; [`Windows`] runs the real commands, tests a mock.
pub trait Host {
    /// Runs a trivial task in the interactive session; whether it answered in time.
    fn probe(&mut self) -> bool;
    /// Ends Gitoodo's own stuck helpers and removes its leftover tasks.
    fn repair(&mut self) -> Repair;
    /// Whether someone is signed in at the screen.
    fn session(&mut self) -> Session;
}

/// What one check found and did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    pub health: Health,
    /// What the repair removed, when one ran.
    pub repair: Option<Repair>,
}

/// Probes the session; when it does not answer, repairs and probes again, and names what is left
/// for a person. A signed-out computer is not probed twice: no task can run there.
pub fn check(host: &mut impl Host) -> Outcome {
    if host.probe() {
        return Outcome {
            health: Health::Ok,
            repair: None,
        };
    }
    tracing::warn!(
        event = "desktop_session.probe_failed",
        "a trivial task in the interactive session did not answer; repairing"
    );
    // Gitoodo's own leftovers go in every case: they only pile up otherwise.
    let repair = host.repair();
    tracing::info!(
        event = "desktop_session.repair",
        tasks = repair.tasks,
        processes = repair.processes,
        "ended Gitoodo's stuck desktop helpers and removed its leftover tasks"
    );
    let session = host.session();
    let health = if session == Session::SignedOut {
        Health::SignedOut
    } else if host.probe() {
        Health::Repaired
    } else if session == Session::Locked {
        Health::Locked
    } else {
        Health::Stuck
    };
    if health.works() {
        tracing::info!(
            event = "desktop_session.repaired",
            "the interactive session runs tasks again after the repair"
        );
    } else {
        tracing::warn!(
            event = "desktop_session.unrepaired",
            health = ?health,
            "the interactive session still runs no task; the app guides the person at that computer"
        );
    }
    Outcome {
        health,
        repair: Some(repair),
    }
}

/// The newest check, as [`FILE`] keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub health: Health,
    /// Unix seconds of the check.
    pub at: i64,
    /// Unix seconds since when it has not worked; `None` while it works.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
}

impl Record {
    /// The record after a check at `now` that found `health`.
    #[must_use]
    pub fn after(previous: Option<&Self>, health: Health, now: i64) -> Self {
        let since = (!health.works()).then(|| {
            previous
                .filter(|p| !p.health.works())
                .and_then(|p| p.since)
                .unwrap_or(now)
        });
        Self {
            health,
            at: now,
            since,
        }
    }

    /// Whether the record still counts at `now`.
    #[must_use]
    pub fn fresh(&self, now: i64) -> bool {
        (0..=FRESH_SECS).contains(&(now - self.at))
    }

    /// The missing "permission" while the record counts; `None` when it works or is too old.
    #[must_use]
    pub fn missing(&self, now: i64) -> Option<&'static str> {
        self.fresh(now).then(|| self.health.missing()).flatten()
    }

    /// Whether a turn should check again at `now`: the record says broken and is older than
    /// [`RECHECK_SECS`]. A working one is not checked before every turn (a probe costs seconds);
    /// a command that does not answer checks at once.
    #[must_use]
    pub fn recheck_due(&self, now: i64) -> bool {
        !self.health.works() && now - self.at >= RECHECK_SECS
    }
}

/// The record in `state_dir`; `None` without one or when it is unreadable.
#[must_use]
pub fn load(state_dir: &Path) -> Option<Record> {
    let bytes = std::fs::read(state_dir.join(FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Notes a check in `state_dir` and logs when desktop control works again; returns the record.
pub fn note(state_dir: &Path, health: Health, now: i64) -> Record {
    let previous = load(state_dir);
    let record = Record::after(previous.as_ref(), health, now);
    if health.works()
        && let Some(since) = previous.filter(|p| !p.health.works()).and_then(|p| p.since)
    {
        tracing::info!(
            event = "desktop_session.restored",
            down_secs = now - since,
            "desktop control in the interactive session works again"
        );
    }
    let write = std::fs::create_dir_all(state_dir).and_then(|()| {
        let bytes = serde_json::to_vec_pretty(&record).map_err(std::io::Error::other)?;
        let tmp = state_dir.join(format!("{FILE}.{}.tmp", std::process::id()));
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, state_dir.join(FILE))
    });
    if let Err(err) = write {
        tracing::warn!(event = "desktop_session.unwritable", "not recorded: {err}");
    }
    record
}

/// Checks this computer's session now and notes the result (Windows from SSH; elsewhere the
/// session needs no bridge and counts as working).
#[must_use]
pub fn check_here(state_dir: &Path, now: i64) -> Health {
    if !crate::agent_desktop::needs_bridge() {
        return Health::Ok;
    }
    let outcome = check(&mut Windows);
    note(state_dir, outcome.health, now).health
}

/// The missing "permission" of this computer's session for a desktop turn: from the record, and
/// checked again when a broken one is older than [`RECHECK_SECS`]. `None` off the bridge.
#[must_use]
pub fn missing_here(state_dir: &Path, now: i64) -> Option<&'static str> {
    if !crate::agent_desktop::needs_bridge() {
        return None;
    }
    let record = load(state_dir)?;
    if record.recheck_due(now) {
        return check_here(state_dir, now).missing();
    }
    record.missing(now)
}

/// What the worker reads when desktop control on `machine` does not work: Gitoodo repairs it or
/// guides the person itself, so the worker never asks about it and hands back what needs it.
#[must_use]
pub fn down_message(machine: &str, missing: &str) -> String {
    let why = if missing == STUCK {
        "the desktop check did not answer in time after a retry"
    } else {
        "nobody is signed in at that computer's screen, or it is locked"
    };
    format!(
        "DESKTOP_DOWN: desktop control on {machine} does not work right now ({why}). This is a fault \
         of Gitoodo's own machines: Gitoodo checks and repairs it itself and guides the person in \
         its app where only they can act. Never ask anyone about it (no question whether access \
         is back), never sign anyone out and never restart the computer. Use another desktop of \
         that system if there is one; otherwise do the work that needs no desktop, and if the \
         issue cannot go on without it, commit, run `gitoodo worker push`, then `gitoodo worker \
         needs --desktop {machine} --reason \"desktop down\"` and stop: the issue waits and starts \
         again by itself once the check there passes."
    )
}

/// The real Windows computer this process runs on (from SSH).
pub struct Windows;

/// The word the probe's task echoes.
const PROBE_WORD: &str = "gitoodo-probe";

/// Ends Gitoodo's own stuck bridge helpers in the interactive session and removes its leftover
/// `gitoodo-desktop-*` tasks and folders, all older than `$grace` seconds; prints one JSON line
/// `{"tasks":N,"processes":M}`. Touches only what carries Gitoodo's task names: the headless
/// console and PowerShell of a task (their command line names its `run.ps1`), and Agent Desktop,
/// `cmd.exe` or a console they started.
const REPAIR: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
$cutoff = [DateTime]::Now.AddSeconds(-$grace)
$tasks = 0
$processes = 0
$all = @(Get-CimInstance Win32_Process)
$helpers = @($all | Where-Object { $_.CommandLine -like '*gitoodo-desktop-*run.ps1*' -and $_.CreationDate -lt $cutoff })
$ids = @{}
foreach ($p in $helpers) { $ids[[uint32]$p.ProcessId] = $p.CreationDate }
$children = @($all | Where-Object {
    $ids.ContainsKey([uint32]$_.ParentProcessId) -and $_.CreationDate -ge $ids[[uint32]$_.ParentProcessId] -and
    ($_.Name -like 'agent-desktop*' -or $_.Name -eq 'cmd.exe' -or $_.Name -eq 'conhost.exe')
})
foreach ($p in @($children) + @($helpers)) {
    Stop-Process -Id $p.ProcessId -Force -ErrorAction SilentlyContinue
    if ($?) { $processes++ }
}
# The Task Scheduler over COM: its cmdlets need WMI, which an SSH logon may not use (see the bridge).
$root = $null
try { $scheduler = New-Object -ComObject Schedule.Service; $scheduler.Connect(); $root = $scheduler.GetFolder('\') } catch {}
foreach ($t in @(if ($root) { @($root.GetTasks(1)) | Where-Object { $_.Name -like 'gitoodo-desktop-*' } })) {
    $dir = Join-Path $env:LOCALAPPDATA $t.Name
    if ((Test-Path $dir) -and (Get-Item $dir).CreationTime -ge $cutoff) { continue }
    # State 4 is running.
    if ($t.State -eq 4) { try { $t.Stop(0) } catch {} }
    try { $root.DeleteTask($t.Name, 0); $tasks++ } catch {}
}
Get-ChildItem $env:LOCALAPPDATA -Directory -Filter 'gitoodo-desktop-*' -ErrorAction SilentlyContinue |
    Where-Object { $_.CreationTime -lt $cutoff } |
    Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
'{"tasks":' + $tasks + ',"processes":' + $processes + '}'
"#;

/// Prints `active`, `locked` or `signed_out` for this account's session at the screen: an
/// Explorer of this user outside session 0, and the lock screen (LogonUI) in that session. Where
/// the login may not read processes over WMI, `quser` and `Get-Process` answer the same.
const SESSION: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
$me = $env:USERNAME
$sessions = $null
try {
    $sessions = @(Get-CimInstance Win32_Process -Filter "Name='explorer.exe'" -ErrorAction Stop | Where-Object {
        $_.SessionId -ne 0 -and $(
            $owner = Invoke-CimMethod -InputObject $_ -MethodName GetOwner -ErrorAction Stop
            if ($owner.ReturnValue -ne 0) { throw "Cannot determine the session owner" }
            $owner.User -eq $me
        )
    } | ForEach-Object { $_.SessionId })
} catch { $sessions = $null }
if ($null -eq $sessions) {
    # The process list over WMI is denied to this login: quser names this user's sessions (the
    # first number after the name is the ID, whatever the language), Get-Process their Explorer.
    $mine = @(quser 2>$null | ForEach-Object {
        $t = @($_.Trim().TrimStart('>') -split '\s+')
        if ($t.Count -gt 2 -and $t[0] -eq $me) { @($t[1..($t.Count - 1)] | Where-Object { $_ -match '^[0-9]+$' })[0] }
    } | Where-Object { $_ } | ForEach-Object { [int]$_ })
    $sessions = @(Get-Process explorer -ErrorAction SilentlyContinue | Where-Object { $_.SessionId -ne 0 -and $mine -contains $_.SessionId } | ForEach-Object { $_.SessionId })
}
if ($sessions.Count -eq 0) { 'signed_out'; exit 0 }
if (@(Get-Process LogonUI -ErrorAction SilentlyContinue | Where-Object { $sessions -contains $_.SessionId }).Count -gt 0) { 'locked' } else { 'active' }
"#;

/// The repair script with its grace period.
#[must_use]
pub fn repair_script(grace_secs: u32) -> String {
    format!("$ProgressPreference = 'SilentlyContinue'\n$grace = {grace_secs}\n{REPAIR}")
}

/// Parses the repair's JSON line; nothing readable is nothing removed.
#[must_use]
pub fn parse_repair(output: &[u8]) -> Repair {
    String::from_utf8_lossy(output)
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str(line.trim()).ok())
        .unwrap_or_default()
}

/// Whether the probe's output is the word its task echoed.
#[must_use]
pub fn probe_answered(output: &[u8]) -> bool {
    String::from_utf8_lossy(output).contains(PROBE_WORD)
}

fn powershell(script: &str, timeout: Duration) -> Option<Vec<u8>> {
    let args = crate::agent_desktop::powershell_args(script);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    crate::desktop_access::run_blocking(Path::new("powershell.exe"), &args, timeout)
}

impl Host for Windows {
    fn probe(&mut self) -> bool {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let cmd = Path::new(&root).join("System32").join("cmd.exe");
        let args = ["/d", "/c", "echo", PROBE_WORD].map(str::to_owned);
        let script = crate::agent_desktop::bridge_script(&cmd, &args, PROBE_SECS);
        // The bridge gives up after PROBE_SECS; loading the task module takes a few more.
        powershell(&script, Duration::from_secs(u64::from(PROBE_SECS) + 40))
            .is_some_and(|out| probe_answered(&out))
    }

    fn repair(&mut self) -> Repair {
        powershell(&repair_script(REPAIR_GRACE_SECS), Duration::from_secs(90))
            .map(|out| parse_repair(&out))
            .unwrap_or_default()
    }

    fn session(&mut self) -> Session {
        powershell(
            &format!("$ProgressPreference = 'SilentlyContinue'\n{SESSION}"),
            Duration::from_secs(30),
        )
        .map_or(Session::Unknown, |out| {
            Session::parse(&String::from_utf8_lossy(&out))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A computer whose probes answer as listed, one per call.
    struct Mock {
        probes: Vec<bool>,
        session: Session,
        calls: Vec<&'static str>,
    }

    impl Mock {
        fn new(probes: &[bool], session: Session) -> Self {
            Self {
                probes: probes.iter().rev().copied().collect(),
                session,
                calls: Vec::new(),
            }
        }
    }

    impl Host for Mock {
        fn probe(&mut self) -> bool {
            self.calls.push("probe");
            self.probes.pop().unwrap_or(false)
        }
        fn repair(&mut self) -> Repair {
            self.calls.push("repair");
            Repair {
                tasks: 3,
                processes: 4,
            }
        }
        fn session(&mut self) -> Session {
            self.calls.push("session");
            self.session
        }
    }

    #[test]
    fn a_session_that_answers_is_left_alone() {
        let mut host = Mock::new(&[true], Session::Active);
        let outcome = check(&mut host);
        assert_eq!(outcome.health, Health::Ok);
        assert_eq!(outcome.repair, None);
        assert_eq!(host.calls, ["probe"]);
    }

    #[test]
    fn a_hung_session_is_repaired_and_probed_again() {
        let mut host = Mock::new(&[false, true], Session::Active);
        let outcome = check(&mut host);
        assert_eq!(outcome.health, Health::Repaired);
        assert!(outcome.health.works());
        assert_eq!(
            outcome.repair,
            Some(Repair {
                tasks: 3,
                processes: 4
            })
        );
        assert_eq!(host.calls, ["probe", "repair", "session", "probe"]);
    }

    #[test]
    fn what_repair_cannot_fix_names_the_step_for_the_person() {
        // Signed in, still nothing starts: the guided card (sign out and in, restart).
        let mut stuck = Mock::new(&[false, false], Session::Active);
        assert_eq!(check(&mut stuck).health, Health::Stuck);
        // The session could not be read: still the person's step, never a worker's question.
        let mut unknown = Mock::new(&[false, false], Session::Unknown);
        assert_eq!(check(&mut unknown).health, Health::Stuck);
        let mut locked = Mock::new(&[false, false], Session::Locked);
        assert_eq!(check(&mut locked).health, Health::Locked);
        // Nobody signed in: leftovers go, but no task can run, so no second probe.
        let mut out = Mock::new(&[false, true], Session::SignedOut);
        assert_eq!(check(&mut out).health, Health::SignedOut);
        assert_eq!(out.calls, ["probe", "repair", "session"]);
    }

    #[test]
    fn health_maps_to_the_names_and_exit_codes_the_others_know() {
        assert_eq!(Health::Ok.missing(), None);
        assert_eq!(Health::Repaired.exit_code(), None);
        assert_eq!(Health::SignedOut.missing(), Some(SIGNED_OUT));
        assert_eq!(Health::Locked.exit_code(), Some(NO_SESSION_EXIT));
        assert_eq!(Health::Stuck.missing(), Some(STUCK));
        assert_eq!(Health::Stuck.exit_code(), Some(STUCK_EXIT));
    }

    #[test]
    fn the_record_keeps_since_when_it_is_down_and_rechecks_only_broken_ones() {
        let down = Record::after(None, Health::Stuck, 1_000);
        assert_eq!(down.since, Some(1_000));
        let still = Record::after(Some(&down), Health::Locked, 1_100);
        assert_eq!(still.since, Some(1_000));
        let back = Record::after(Some(&still), Health::Repaired, 1_200);
        assert_eq!(back.since, None);
        assert_eq!(back.missing(1_200), None);
        assert!(!back.recheck_due(1_200 + 10 * RECHECK_SECS));

        assert_eq!(down.missing(1_000 + 5), Some(STUCK));
        assert!(!down.recheck_due(1_000 + RECHECK_SECS - 1));
        assert!(down.recheck_due(1_000 + RECHECK_SECS));
        // Too old to count: no longer a reason to hold anything.
        assert_eq!(down.missing(1_000 + FRESH_SECS + 1), None);
    }

    #[test]
    fn records_are_noted_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(dir.path()).is_none());
        note(dir.path(), Health::Stuck, 50);
        assert_eq!(load(dir.path()).unwrap().health, Health::Stuck);
        let back = note(dir.path(), Health::Ok, 90);
        assert_eq!(back, load(dir.path()).unwrap());
        assert_eq!(back.since, None);
    }

    #[test]
    fn outputs_are_read_strictly() {
        assert_eq!(Session::parse("active\r\n"), Session::Active);
        assert_eq!(Session::parse("signed_out"), Session::SignedOut);
        assert_eq!(Session::parse("#< CLIXML"), Session::Unknown);
        assert_eq!(
            parse_repair(b"noise\n{\"tasks\":2,\"processes\":5}\r\n"),
            Repair {
                tasks: 2,
                processes: 5
            }
        );
        assert_eq!(parse_repair(b""), Repair::default());
        assert!(probe_answered(b"gitoodo-probe\r\n"));
        assert!(!probe_answered(b""));
    }

    #[test]
    fn the_repair_touches_only_gitoodo_leftovers() {
        let script = repair_script(10);
        assert!(script.contains("$grace = 10"));
        assert!(script.contains("$_.Name -like 'gitoodo-desktop-*'"));
        // Over COM, not the ScheduledTasks cmdlets that WMI denies an SSH logon.
        assert!(!script.contains("ScheduledTask"));
        assert!(script.contains("'*gitoodo-desktop-*run.ps1*'"));
        // Never a sign-out, a restart or another user's process.
        for forbidden in ["logoff", "shutdown", "Restart-Computer", "Stop-Computer"] {
            assert!(!script.contains(forbidden), "{forbidden}");
        }
        // Helpers still starting are left alone.
        assert!(script.contains("CreationDate -lt $cutoff"));
    }

    #[test]
    fn the_worker_is_told_not_to_ask_and_how_to_hand_back() {
        let text = down_message("hpbox", STUCK);
        assert!(text.starts_with("DESKTOP_DOWN: desktop control on hpbox"));
        assert!(text.contains("Never ask anyone about it"));
        assert!(text.contains("gitoodo worker needs --desktop hpbox"));
        assert!(down_message("hpbox", SIGNED_OUT).contains("nobody is signed in"));
    }
}
