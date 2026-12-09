//! Machine faults (#982): a worker start that fails before the agent runs (the agent program is
//! missing or signed out, the process cannot be spawned, the clone or the worktree cannot be made
//! on the machine) is the machine's fault, not the issue's. It never counts as a restart of the
//! issue and never sets `stalled`; the issue goes back into the queue unchanged.
//!
//! The machine is paused for new starts after the first such failure ([`Faults`]): it is tried
//! again after a back-off ([`backoff_secs`]) and resumes by itself once a start succeeds. Which
//! issues lost a start that way, without any run that reached the agent, is kept per issue in
//! [`Ledger`] (`start-faults.json` in the state folder), so issues an older version (or another
//! path) set `stalled` for nothing but machine faults can be put back into the queue.

use crate::logging::run::{RUN_END, SPAN_START};
use crate::logging::timeline::Line;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// File of the [`Ledger`] in the dispatcher's state folder.
pub const FILE_NAME: &str = "start-faults.json";

/// Run results that end a run before its agent ran (`run.end`, `docs/logging.md`).
pub const PRE_AGENT_RESULTS: [&str; 7] = [
    "start_failed",
    "machine_fault",
    "lease_refused",
    "lease_wait",
    "host_gone",
    "skipped",
    "update_pending",
];

/// Failed starts in a row after which a worker machine's start or copy fault is said (#1466);
/// fewer are retried quietly, the app's status counts the same.
pub const NOTICED_FAILURES: u32 = 3;

/// Whether a fault on a worker machine waits for [`NOTICED_FAILURES`] before it is said: a
/// failed start or copy without a known cause often clears by itself on the next retry, and so
/// may this computer's network ([`CAUSE_LOCAL_GIT_NETWORK`]).
#[must_use]
pub fn said_after_retries(kind: FaultKind, reason: &str) -> bool {
    matches!(kind, FaultKind::StartFailed | FaultKind::NoCheckout)
        && matches!(cause_of(reason), None | Some(CAUSE_LOCAL_GIT_NETWORK))
}

/// The start stopped at a confirmation screen a worker cannot answer ([`blocked_start`]).
pub const CAUSE_START_CONFIRMATION: &str = "start_confirmation";

/// Start of [`blocked_start`]'s reason for a start confirmation, after the agent's name.
const START_CONFIRMATION: &str = "stopped at a start confirmation";

/// The copy for a worker machine failed here, because git on this computer cannot reach the
/// forge at all (#2068, [`local_network_failure`]); the machine's own git access did not help
/// either. The fix is on this computer, not on the worker machine.
pub const CAUSE_LOCAL_GIT_NETWORK: &str = "local_git_network";

/// Start of [`this_computer_offline`]'s reason.
const LOCAL_GIT_NETWORK: &str = "this computer cannot reach the forge with git";

/// What a fault's reason says beyond its kind (#1466), as a stable code the app translates;
/// `None` when the kind says it all.
#[must_use]
pub fn cause_of(reason: &str) -> Option<&'static str> {
    if reason.contains(START_CONFIRMATION) {
        Some(CAUSE_START_CONFIRMATION)
    } else if reason.contains(LOCAL_GIT_NETWORK) {
        Some(CAUSE_LOCAL_GIT_NETWORK)
    } else {
        None
    }
}

/// Whether a git error here is this computer's own lack of network (#2068): the connection was
/// refused by this computer before it reached anything ("No route to host", `EHOSTUNREACH`,
/// "Network is unreachable", or a failed connection "after 0 ms"). On macOS it is what git gets
/// when the local network is closed to Gitoodo's programs, for instance for services that still
/// run a program replaced on disk. A refusal of the forge, a timeout or a sign-in error is not.
#[must_use]
pub fn local_network_failure(error: &str) -> bool {
    let text = error.to_ascii_lowercase();
    text.contains("no route to host")
        || text.contains("ehostunreach")
        || text.contains("network is unreachable")
        || text.contains("enetunreach")
        || (text.contains("after 0 ms") && text.contains("couldn't connect"))
}

/// The reason of a start on `host` whose copy from here failed with a local network error
/// ([`local_network_failure`]) and whose own git access failed too (`there`): it names this
/// computer first, so the app says where to look ([`CAUSE_LOCAL_GIT_NETWORK`]).
#[must_use]
pub fn this_computer_offline(host: &str, copy: &str, there: &str) -> String {
    format!(
        "{LOCAL_GIT_NETWORK} (local network access, or services still running a replaced \
         program), so no copy went to {host}: {copy}; {host}'s own git access failed too: {there}"
    )
}

/// How long a ledger entry is kept without a new fault: an issue stalled that long ago for
/// another reason is not touched any more.
pub const LEDGER_MAX_AGE_SECS: i64 = 30 * 24 * 3600;

/// What kept a machine from starting a worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaultKind {
    /// The coding agent's program cannot be found on the machine.
    AgentMissing,
    /// The coding agent is installed but not signed in.
    AgentLogin,
    /// Anything else before the agent ran: the process, the clone or the worktree.
    StartFailed,
    /// A worker machine has no copy of the repository and could not create one (its git has no
    /// access to the forge), or could not cut the worktree from it.
    NoCheckout,
    /// A worker machine did not answer at all (down, asleep, ssh refused). It is retried by
    /// itself; the machine's status in the settings says offline.
    Unreachable,
    /// A worker machine runs an outdated Gitoodo build (another build of this version, one too
    /// old to name its build, or one that did not understand the request). It gets no new
    /// worker until it was updated (Settings → Worker machines); its running workers go on.
    Outdated,
}

impl FaultKind {
    /// Sorts an error of the spawn step (the agent check's reasons, the spawn error) by its
    /// readable, token-free text. Unknown texts are [`Self::StartFailed`]; clone and worktree
    /// errors are always that and never come here (their texts may say "not found" too).
    #[must_use]
    pub fn of(error: &str) -> Self {
        let text = error.to_ascii_lowercase();
        // An outdated build fails in ways that look like anything else (a git error from code it
        // lacks); the handshake and the protocol name it first.
        if text.contains(crate::orchestration::dispatch::satellite::OUTDATED_BUILD) {
            return Self::Outdated;
        }
        // A satellite's copy and worktree errors (`checkout:`, `worktree:`) are git's, whose
        // texts say "no such file" too; they are never a missing agent.
        if text.contains("checkout:") || text.contains("worktree:") {
            return Self::NoCheckout;
        }
        if [
            "no viable candidates",
            "doesn't exist on the filesystem",
            "no such file",
            "not found",
            "not installed",
            "no worker program",
        ]
        .iter()
        .any(|needle| text.contains(needle))
        {
            Self::AgentMissing
        } else if [
            "not logged in",
            "not signed in",
            "log in",
            "sign in",
            "login",
        ]
        .iter()
        .any(|needle| text.contains(needle))
        {
            Self::AgentLogin
        } else {
            Self::StartFailed
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AgentMissing => "agent_missing",
            Self::AgentLogin => "agent_login",
            Self::StartFailed => "start_failed",
            Self::NoCheckout => "no_checkout",
            Self::Unreachable => "unreachable",
            Self::Outdated => "outdated",
        }
    }
}

/// A worker that sat at a screen it cannot pass alone and was stopped for it: the sign-in
/// (`LoginPrompt`: the agent is not signed in on that machine) or a start confirmation
/// (`TrustPrompt`: folder trust, Claude Code's one-time permission-mode confirmation). That is
/// the machine's fault, not the issue's: the issue goes back into the queue for another machine
/// or agent, and the reason names the fix. `None` for every other stall cause.
#[must_use]
pub fn blocked_start(
    agent: crate::agent::AgentKind,
    cause: crate::stall::StallCause,
) -> Option<(FaultKind, String)> {
    use crate::agent::AgentKind;
    use crate::stall::StallCause;
    let (name, login) = match agent {
        AgentKind::ClaudeCode => ("Claude Code", "claude"),
        AgentKind::Codex => ("Codex", "codex login"),
        AgentKind::Gemini => ("Gemini CLI", "gemini"),
        AgentKind::Antigravity => ("Antigravity", "agy"),
        AgentKind::OpenCode => ("OpenCode", "opencode auth login"),
        AgentKind::Pi => ("Pi", "pi"),
        AgentKind::Acp => ("the ACP agent", "its own login"),
    };
    match cause {
        StallCause::LoginPrompt => Some((
            FaultKind::AgentLogin,
            format!(
                "{name} is not signed in on this machine: the worker stopped at its sign-in \
                 screen. Sign in there with `{login}`."
            ),
        )),
        StallCause::TrustPrompt => Some((
            FaultKind::StartFailed,
            format!(
                "{name} {START_CONFIRMATION} on this machine (folder trust, permission mode or \
                 a first-run screen such as the theme choice) that a worker cannot answer, so \
                 the worker was stopped."
            ),
        )),
        _ => None,
    }
}

/// Whether a failed start concerns only its issue, not the machine (#1491): the issue's own
/// worktree is gone or is not the one it was assigned (removed by a cleanup, moved). Other issues
/// start there as before, so the machine is never paused for it; the issue goes back into the
/// queue and its next start cuts a new worktree.
#[must_use]
pub fn issue_level(error: &str) -> bool {
    let text = error.to_ascii_lowercase();
    text.contains("worker worktree is unavailable")
        || text.contains("worker worktree does not match its assignment")
}

/// Failed starts in a row before a paused machine is worth a notice (#1491): the first retries
/// come after one and two minutes and usually succeed, so a passing fault never reaches anyone.
pub const NOTICE_AFTER_FAILURES: u32 = 3;
/// How long a pause lasts before it is worth a notice even with fewer failed starts.
pub const NOTICE_AFTER_SECS: i64 = 10 * 60;
/// For a missing or signed-out agent only the person helps, unless it is replaced right now (an
/// update): one retry, or two minutes, then the notice comes.
const NOTICE_AFTER_FAILURES_USER: u32 = 2;
const NOTICE_AFTER_SECS_USER: i64 = 2 * 60;

/// Whether a pause of `kind` with `failures` failed starts in a row since `since` lasts long
/// enough at `now` to tell someone (#1491). The app's notices follow the same rule
/// (`src/views/status/persistence.ts`).
#[must_use]
pub const fn lasting(kind: FaultKind, failures: u32, since: i64, now: i64) -> bool {
    let (most, secs) = match kind {
        FaultKind::AgentMissing | FaultKind::AgentLogin => {
            (NOTICE_AFTER_FAILURES_USER, NOTICE_AFTER_SECS_USER)
        }
        _ => (NOTICE_AFTER_FAILURES, NOTICE_AFTER_SECS),
    };
    failures >= most || now.saturating_sub(since) >= secs
}

/// How long a worker machine has to stay unreachable before the regular check tells (#2540).
pub const UNREACHABLE_NOTICE_AFTER_SECS: i64 = 10 * 60;

/// Seconds a machine waits after its `failures`-th failed start in a row: 1, 2, 5, 10, then
/// 15 minutes.
#[must_use]
pub const fn backoff_secs(failures: u32) -> i64 {
    match failures {
        0 | 1 => 60,
        2 => 120,
        3 => 300,
        4 => 600,
        _ => 900,
    }
}

/// A failed exit sooner than this after the process started counts as instant (#3013).
pub const EARLY_EXIT_SECS: i64 = 30;

/// Most characters of a log line the status carries.
const ERROR_LINE_CHARS: usize = 200;

/// How long a series of instant exits is shown without a new one: longer than any back-off.
pub const EARLY_EXITS_FORGET_SECS: i64 = 60 * 60;

/// `line` as it may be shown: no control or invisible direction characters, no credentials,
/// at most [`ERROR_LINE_CHARS`]. `None` when nothing is left.
#[must_use]
pub fn shown_line(line: &str) -> Option<String> {
    let plain: String = line
        .chars()
        .map(|c| if c == '\t' { ' ' } else { c })
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .collect();
    let text = crate::logging::redact::scrub(plain.trim());
    if text.is_empty() {
        return None;
    }
    Some(match text.char_indices().nth(ERROR_LINE_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    })
}

/// The first error line of a worker's terminal output (#3013), for a process that ran `ran`
/// seconds and ended with `code`: the first line that names an error, else the first line.
/// `None` unless it failed within [`EARLY_EXIT_SECS`] and said something. A clean exit, an end
/// without a code and `EX_TEMPFAIL` (75, the provider's own backoff) are no failure.
#[must_use]
pub fn early_exit_line(code: Option<u32>, ran: i64, output: &[u8]) -> Option<String> {
    if code.is_none_or(|c| c == 0 || c == 75) || !(0..EARLY_EXIT_SECS).contains(&ran) {
        return None;
    }
    let mut plain = crate::logging::transcript::Plain::default();
    let mut text = Vec::new();
    plain.feed(output, &mut |line| text.extend_from_slice(line));
    plain.finish(&mut |line| text.extend_from_slice(line));
    let text = String::from_utf8_lossy(&text);
    let named = text.lines().find(|line| {
        let line = line.to_ascii_lowercase();
        ["error", "fatal", "panic", "fehler"]
            .iter()
            .any(|word| line.contains(word))
    });
    named
        .and_then(shown_line)
        .or_else(|| text.lines().find_map(shown_line))
}

/// Instant exits in a row of one agent on one machine, all with the same first error line.
#[derive(Debug, Clone, PartialEq, Eq)]
struct EarlyExits {
    name: String,
    line: String,
    count: u32,
    since: i64,
    last_at: i64,
    repo: String,
}

/// A machine paused for new starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostFault {
    /// The machine's name as people know it (alerts, status).
    pub name: String,
    pub kind: FaultKind,
    /// The last error, readable and token-free.
    pub reason: String,
    /// Unix seconds of the first failure of this period.
    pub since: i64,
    /// Failed starts in a row.
    pub failures: u32,
    /// Unix seconds from which one start is tried again.
    pub retry_at: i64,
    /// The agent of the failed start, so the notice names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::agent::AgentKind>,
    /// The repository (`owner/name`) of the failed start, for a copy that could not be created.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// The notice of this pause went out (#1491): it comes once, and only once the pause lasts.
    #[serde(default)]
    pub noticed: bool,
}

impl HostFault {
    /// Whether this pause lasts long enough at `now` for a notice ([`lasting`]). A start
    /// confirmation (#1466) is said once it came back [`NOTICED_FAILURES`] times in a row, never by
    /// age alone (#1703): Gitoodo marks every worktree trusted before the start, so a single prompt
    /// is a passing race on the agent's config file, and a machine that got no start since proves
    /// nothing.
    #[must_use]
    pub fn lasting(&self, now: i64) -> bool {
        if cause_of(&self.reason) == Some(CAUSE_START_CONFIRMATION) {
            return self.failures >= NOTICED_FAILURES;
        }
        !said_after_retries(self.kind, &self.reason)
            && matches!(self.kind, FaultKind::StartFailed | FaultKind::NoCheckout)
            || lasting(self.kind, self.failures, self.since, now)
    }
}

/// A paused machine as the dispatcher's status reports it (#982).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineFault {
    /// The machine's name as people know it.
    pub host: String,
    /// This machine, not a satellite.
    pub local: bool,
    pub kind: FaultKind,
    /// The last error, readable and token-free.
    pub reason: String,
    pub since: i64,
    pub failures: u32,
    pub retry_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<crate::agent::AgentKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// What the reason says beyond the kind ([`cause_of`]), for the app's translated text; the
    /// reason itself is English and shown only on request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
    /// The first error line of the worker log, when the agent there exits right after every
    /// start with the same one (#3013): cleaned, shortened and without credentials.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log_line: Option<String>,
}

/// What [`Faults::record`] made of a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Noted {
    /// The machine was fine until now: it is paused now (alert once).
    Paused,
    /// The machine was already paused; the retry failed and the back-off grows.
    StillPaused,
}

/// The paused machines by host id (`local` for this one). In memory: a restarted dispatcher
/// tries every machine at once, and the agent check at its start reports a missing agent.
#[derive(Debug, Default, Clone)]
pub struct Faults {
    hosts: BTreeMap<String, HostFault>,
    /// Repositories held back on one machine (`(host, owner/name)`): a start confirmation that
    /// comes from the repository's own settings (pre-approved tools, its own hooks) stops every
    /// worker of that repository there, but not the others, so only the repository waits.
    repos: BTreeMap<(String, String), RepoHold>,
    /// Series of instant exits by host id and agent (#3013). Apart from `hosts`: an accepted
    /// start ends a pause, but says nothing about a process that dies a second later.
    early: BTreeMap<(String, &'static str), (crate::agent::AgentKind, EarlyExits)>,
}

/// How long after a repository's hold ran out without a new start confirmation it is forgotten,
/// and the next one counts as the first again.
pub const REPO_HOLD_FORGET_SECS: i64 = 30 * 60;

/// A repository held back on one machine after its workers sat at a start confirmation there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RepoHold {
    /// Start confirmations in a row of this repository on this machine.
    pub failures: u32,
    /// Unix seconds from which one worker of it is tried there again.
    pub retry_at: i64,
}

impl Faults {
    /// Records a failed start on `host` (shown as `name`) at `now` and pauses it until the
    /// back-off is over.
    pub fn record(
        &mut self,
        host: &str,
        name: &str,
        kind: FaultKind,
        reason: &str,
        now: i64,
    ) -> Noted {
        match self.hosts.get_mut(host) {
            Some(fault) => {
                fault.failures = fault.failures.saturating_add(1);
                fault.kind = kind;
                reason.clone_into(&mut fault.reason);
                fault.retry_at = now + backoff_secs(fault.failures);
                Noted::StillPaused
            }
            None => {
                self.hosts.insert(
                    host.to_owned(),
                    HostFault {
                        name: name.to_owned(),
                        kind,
                        reason: reason.to_owned(),
                        since: now,
                        failures: 1,
                        retry_at: now + backoff_secs(1),
                        agent: None,
                        repo: None,
                        noticed: false,
                    },
                );
                Noted::Paused
            }
        }
    }

    /// A worker of `agent` for `repo` on `host` (shown as `name`) failed right after its start
    /// at `now`, its log beginning with `line` ([`early_exit_line`]).
    pub fn early_exit(
        &mut self,
        (host, name): (&str, &str),
        agent: crate::agent::AgentKind,
        repo: &str,
        line: &str,
        now: i64,
    ) {
        let Some(line) = shown_line(line) else {
            return;
        };
        let (_, seen) = self
            .early
            .entry((host.to_owned(), agent.program()))
            .or_insert_with(|| {
                (
                    agent,
                    EarlyExits {
                        name: name.to_owned(),
                        line: line.clone(),
                        count: 0,
                        since: now,
                        last_at: now,
                        repo: repo.to_owned(),
                    },
                )
            });
        if seen.line != line {
            seen.line = line;
            seen.count = 0;
            seen.since = now;
        }
        seen.count = seen.count.saturating_add(1);
        seen.last_at = now;
        repo.clone_into(&mut seen.repo);
    }

    /// A worker of `agent` on `host` ran or ended in another way: the series is over.
    pub fn early_over(&mut self, host: &str, agent: crate::agent::AgentKind) {
        self.early.remove(&(host.to_owned(), agent.program()));
    }

    /// A worker of `agent` started on `host` at `started` still runs at `now`: past
    /// [`EARLY_EXIT_SECS`] it ends a series that is older than its start.
    pub fn still_running(
        &mut self,
        host: &str,
        agent: crate::agent::AgentKind,
        started: i64,
        now: i64,
    ) {
        let key = (host.to_owned(), agent.program());
        if now.saturating_sub(started) >= EARLY_EXIT_SECS
            && self
                .early
                .get(&key)
                .is_some_and(|(_, seen)| started >= seen.last_at)
        {
            self.early.remove(&key);
        }
    }

    /// Whether `host` takes no new start at `now`: paused and its back-off not over yet. Once it
    /// is over, the next start is the retry.
    #[must_use]
    pub fn blocks(&self, host: &str, now: i64) -> bool {
        self.hosts.get(host).is_some_and(|f| now < f.retry_at)
    }

    /// Whether the pause of `host` is due its one notice at `now`: it lasts ([`lasting`]) and
    /// was not told yet. Marks it told.
    pub fn notice_due(&mut self, host: &str, now: i64) -> bool {
        match self.hosts.get_mut(host) {
            Some(fault) if !fault.noticed && fault.lasting(now) => {
                fault.noticed = true;
                true
            }
            _ => false,
        }
    }

    /// The regular check found worker machine `host` (shown as `name`) not reachable at `now`,
    /// whether or not work waits for it (#2540). It takes no pause (starts go elsewhere anyway,
    /// the fleet knows it is offline); the entry carries the cause for the status. A pause of
    /// another kind (agent missing, ...) stays as it is. True once, when the outage lasted
    /// [`UNREACHABLE_NOTICE_AFTER_SECS`]: shorter ones end by themselves (a computer that wakes
    /// up, a service that starts) and tell nobody.
    pub fn away(&mut self, host: &str, name: &str, reason: &str, now: i64) -> bool {
        let fault = self
            .hosts
            .entry(host.to_owned())
            .or_insert_with(|| HostFault {
                name: name.to_owned(),
                kind: FaultKind::Unreachable,
                reason: reason.to_owned(),
                since: now,
                failures: 1,
                retry_at: now,
                agent: None,
                repo: None,
                noticed: false,
            });
        if fault.kind != FaultKind::Unreachable {
            return false;
        }
        reason.clone_into(&mut fault.reason);
        if fault.noticed || now.saturating_sub(fault.since) < UNREACHABLE_NOTICE_AFTER_SECS {
            return false;
        }
        fault.noticed = true;
        true
    }

    /// The regular check reached worker machine `host` again (#2540): an entry of its
    /// unreachability ends, and with it the notice. The entry it ended, if there was one.
    pub fn reached(&mut self, host: &str) -> Option<HostFault> {
        if self
            .hosts
            .get(host)
            .is_some_and(|f| f.kind == FaultKind::Unreachable)
        {
            return self.hosts.remove(host);
        }
        None
    }

    /// A start on `host` succeeded: the pause ends. The fault it ended, if there was one.
    pub fn resume(&mut self, host: &str) -> Option<HostFault> {
        self.hosts.remove(host)
    }

    /// A worker of `repo` sat at a start confirmation on `host` at `now`: the repository is held
    /// back there until the back-off is over, the machine keeps taking the other repositories'
    /// workers. The hold after this one.
    pub fn hold_repo(&mut self, host: &str, repo: &str, now: i64) -> RepoHold {
        let hold = self
            .repos
            .entry((host.to_owned(), repo.to_owned()))
            .or_insert(RepoHold {
                failures: 0,
                retry_at: now,
            });
        // A start reached the confirmation again only long after the last hold ran out: the
        // earlier ones no longer count in a row.
        if now >= hold.retry_at + REPO_HOLD_FORGET_SECS {
            hold.failures = 0;
        }
        hold.failures = hold.failures.saturating_add(1);
        hold.retry_at = now + backoff_secs(hold.failures);
        *hold
    }

    /// The machines on which `repo` is held back at `now`.
    #[must_use]
    pub fn repo_held_on(&self, repo: &str, now: i64) -> Vec<String> {
        self.repos
            .iter()
            .filter(|((_, r), hold)| r == repo && now < hold.retry_at)
            .map(|((host, _), _)| host.clone())
            .collect()
    }

    /// Drops the holds that ran out [`REPO_HOLD_FORGET_SECS`] ago at `now`. A started worker
    /// does not end a hold: the confirmation shows only after the start, so the retry counts in
    /// a row until a quiet stretch shows the repository passes it there.
    pub fn forget_repo_holds(&mut self, now: i64) {
        self.early
            .retain(|_, (_, seen)| now < seen.last_at + EARLY_EXITS_FORGET_SECS);
        self.repos
            .retain(|_, hold| now < hold.retry_at + REPO_HOLD_FORGET_SECS);
    }

    /// Notes the agent and the repository of the failed start that paused `host`.
    pub fn note_context(
        &mut self,
        host: &str,
        agent: Option<crate::agent::AgentKind>,
        repo: Option<&str>,
    ) {
        if let Some(fault) = self.hosts.get_mut(host) {
            fault.agent = agent;
            fault.repo = repo.map(str::to_owned);
        }
    }

    /// The dispatcher was resumed at `now`: every paused machine takes its retry with the next
    /// start, and a failed retry waits the first back-off again, not a longer one. The pauses
    /// stay, so a machine whose retry fails is not reported a second time. How many were paused.
    pub fn retry_now(&mut self, now: i64) -> usize {
        for fault in self.hosts.values_mut() {
            fault.retry_at = fault.retry_at.min(now);
            fault.failures = 0;
        }
        for hold in self.repos.values_mut() {
            hold.retry_at = hold.retry_at.min(now);
            hold.failures = 0;
        }
        self.hosts.len()
    }

    #[must_use]
    pub fn get(&self, host: &str) -> Option<&HostFault> {
        self.hosts.get(host)
    }

    /// Every paused machine, by host id.
    pub fn iter(&self) -> impl Iterator<Item = (&String, &HostFault)> {
        self.hosts.iter()
    }

    /// The paused machines for the status; `local` is this machine's host id. A machine whose
    /// agent exited [`NOTICED_FAILURES`] times in a row right after its start with the same
    /// error line is listed with that line, paused right now or not.
    #[must_use]
    pub fn views(&self, local: &str) -> Vec<MachineFault> {
        let mut views: BTreeMap<&str, MachineFault> = self
            .hosts
            .iter()
            .map(|(id, f)| {
                let view = MachineFault {
                    host: f.name.clone(),
                    local: id == local,
                    kind: f.kind,
                    reason: f.reason.clone(),
                    since: f.since,
                    failures: f.failures,
                    retry_at: f.retry_at,
                    agent: f.agent,
                    repo: f.repo.clone(),
                    cause: cause_of(&f.reason).map(str::to_owned),
                    log_line: None,
                };
                (id.as_str(), view)
            })
            .collect();
        for ((id, _), (agent, seen)) in &self.early {
            if seen.count < NOTICED_FAILURES {
                continue;
            }
            let view = MachineFault {
                host: seen.name.clone(),
                local: id == local,
                kind: FaultKind::StartFailed,
                reason: seen.line.clone(),
                since: seen.since,
                failures: seen.count,
                retry_at: self.hosts.get(id).map_or(seen.last_at, |f| f.retry_at),
                agent: Some(*agent),
                repo: Some(seen.repo.clone()),
                cause: None,
                log_line: Some(seen.line.clone()),
            };
            // A pause that says more (agent missing, a start confirmation, offline) stays.
            match views.get(id.as_str()) {
                Some(other)
                    if other.kind != FaultKind::StartFailed
                        || other.cause.is_some()
                        || (other.log_line.is_some() && other.failures >= view.failures) => {}
                _ => {
                    views.insert(id.as_str(), view);
                }
            }
        }
        views.into_values().collect()
    }
}

/// Machine faults of one issue since its last run that reached the agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueFaults {
    pub faults: u32,
    /// Unix seconds of the newest one.
    pub last_at: i64,
}

/// Issues whose starts failed for their machine only, by issue key. An issue leaves the ledger
/// once a run of it reaches the agent, once it is back in the queue after a recovery, and after
/// [`LEDGER_MAX_AGE_SECS`] without a new fault.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ledger {
    /// The ledger was filled once from the dispatcher's run log ([`Ledger::seed`]), for issues
    /// an older version set `stalled` after machine faults.
    #[serde(default)]
    pub seeded: bool,
    #[serde(default)]
    pub issues: BTreeMap<String, IssueFaults>,
}

#[must_use]
pub fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

impl Ledger {
    /// Reads the file; a missing or broken one is an empty, unseeded ledger.
    #[must_use]
    pub fn load(state_dir: &Path) -> Self {
        std::fs::read_to_string(path_in(state_dir))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Writes the file atomically (temp file, rename).
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn save(&self, state_dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(state_dir)?;
        let path = path_in(state_dir);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(&tmp, &path)
    }

    /// A start of `key` failed for its machine at `now`.
    pub fn note_fault(&mut self, key: &str, now: i64) {
        let entry = self.issues.entry(key.to_owned()).or_insert(IssueFaults {
            faults: 0,
            last_at: now,
        });
        entry.faults = entry.faults.saturating_add(1);
        entry.last_at = now;
    }

    /// A run of `key` reached the agent: its earlier machine faults no longer explain anything.
    /// `true` when the ledger changed.
    pub fn reached(&mut self, key: &str) -> bool {
        self.issues.remove(key).is_some()
    }

    /// Of the `stalled` issues, those stalled only because of machine faults.
    #[must_use]
    pub fn recoverable<'a>(&self, stalled: impl IntoIterator<Item = &'a str>) -> Vec<String> {
        stalled
            .into_iter()
            .filter(|key| self.issues.get(*key).is_some_and(|f| f.faults > 0))
            .map(str::to_owned)
            .collect()
    }

    /// Drops entries without a fault for [`LEDGER_MAX_AGE_SECS`]. `true` when it changed.
    pub fn prune(&mut self, now: i64) -> bool {
        let before = self.issues.len();
        self.issues
            .retain(|_, f| now.saturating_sub(f.last_at) < LEDGER_MAX_AGE_SECS);
        self.issues.len() != before
    }

    /// Fills the ledger once from the dispatcher's run lines (`run.end` with its `result`, the
    /// `worker.run` step): every issue with a run that ended before its agent ran
    /// ([`PRE_AGENT_RESULTS`], at least one of them a failed start) and no run that reached the
    /// agent. Entries already in the ledger stay.
    pub fn seed(&mut self, lines: &[Line]) {
        #[derive(Default)]
        struct Seen {
            faults: u32,
            reached: bool,
            last_at: i64,
        }
        let mut seen: BTreeMap<&str, Seen> = BTreeMap::new();
        for line in lines.iter().filter(|l| l.remote.is_none()) {
            let Some(issue) = line.issue.as_deref() else {
                continue;
            };
            if line.event == SPAN_START && line.span.as_deref() == Some("worker.run") {
                seen.entry(issue).or_default().reached = true;
            } else if line.event == RUN_END {
                let result = line.result().unwrap_or_default();
                let entry = seen.entry(issue).or_default();
                if result == "start_failed" || result == "machine_fault" {
                    entry.faults += 1;
                    entry.last_at = entry.last_at.max(line.at / 1000);
                } else if !PRE_AGENT_RESULTS.contains(&result) {
                    entry.reached = true;
                }
            }
        }
        for (issue, seen) in seen {
            if seen.faults > 0 && !seen.reached {
                self.issues.entry(issue.to_owned()).or_insert(IssueFaults {
                    faults: seen.faults,
                    last_at: seen.last_at,
                });
            }
        }
        self.seeded = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_error_line_is_clean_short_and_without_credentials() {
        let windows = "\x1b[2J\x1b]0;claude\x07The syntax is wrong.\r\nmore\r\n";
        assert_eq!(
            early_exit_line(Some(255), 1, windows.as_bytes()).as_deref(),
            Some("The syntax is wrong.")
        );
        let secret = "starting\r\n\x1b[31mError:\x1b[0m Authorization: Bearer abcdef0123456789abcdef\u{202e}\r\n";
        let line = early_exit_line(Some(1), 0, secret.as_bytes()).unwrap();
        assert!(line.starts_with("Error:"), "{line}");
        assert!(
            !line.contains("abcdef0123456789") && !line.chars().any(char::is_control),
            "{line}"
        );
        assert!(!line.contains('\u{202e}'));
        let long = early_exit_line(Some(1), 0, "ä".repeat(900).as_bytes()).unwrap();
        assert_eq!(long.chars().count(), ERROR_LINE_CHARS + 1);
        for (code, ran) in [
            (Some(0), 1),
            (Some(75), 1),
            (None, 1),
            (Some(1), EARLY_EXIT_SECS),
        ] {
            assert_eq!(early_exit_line(code, ran, b"boom"), None, "{code:?} {ran}");
        }
        assert_eq!(early_exit_line(Some(1), 1, b"\r\n  \r\n"), None);
    }

    #[test]
    fn repeated_instant_exits_with_one_line_are_listed_with_it() {
        use crate::agent::AgentKind::{ClaudeCode, Codex};
        let mut faults = Faults::default();
        let die = |faults: &mut Faults, line: &str, now| {
            faults.early_exit(("win", "winbox"), ClaudeCode, "o/r", line, now);
        };
        die(&mut faults, "syntax", 10);
        die(&mut faults, "syntax", 20);
        assert!(faults.views("local").is_empty(), "too few to say");
        // An accepted start ends the pause, not the series; another agent's run neither.
        faults.record("win", "winbox", FaultKind::StartFailed, "exit 255", 20);
        faults.resume("win");
        faults.early_over("win", Codex);
        faults.still_running("win", ClaudeCode, 25, 30);
        die(&mut faults, "syntax", 30);
        let view = faults.views("local").remove(0);
        assert_eq!((view.host.as_str(), view.local), ("winbox", false));
        assert_eq!(view.log_line.as_deref(), Some("syntax"));
        assert_eq!((view.failures, view.kind), (3, FaultKind::StartFailed));
        // A worker that stays up ends it; another line starts over; a late end clears it.
        faults.still_running("win", ClaudeCode, 40, 40 + EARLY_EXIT_SECS);
        assert!(faults.views("local").is_empty());
        for now in [50, 51, 52] {
            die(&mut faults, "a", now);
        }
        die(&mut faults, "b", 53);
        assert!(faults.views("local").is_empty());
        die(&mut faults, "b", 54);
        die(&mut faults, "b", 55);
        faults.early_over("win", ClaudeCode);
        assert!(faults.views("local").is_empty());
        for now in [60, 61, 62] {
            die(&mut faults, "c", now);
        }
        faults.forget_repo_holds(62 + EARLY_EXITS_FORGET_SECS);
        assert!(faults.views("local").is_empty());
    }

    /// #2068: git here was refused the network before it reached the forge.
    #[test]
    fn a_local_network_error_of_git_is_this_computers() {
        for local in [
            "git fetch failed: fatal: unable to access 'http://192.168.50.222:3300/o/r.git/': \
             Failed to connect to 192.168.50.222 port 3300 after 0 ms: Couldn't connect to server",
            "fatal: unable to access 'http://forge.local:3300/o/r.git/': Failed to connect to \
             forge.local port 3300 after 1 ms: No route to host",
            "connect: Network is unreachable",
            "os error 65 (EHOSTUNREACH)",
        ] {
            assert!(local_network_failure(local), "{local}");
        }
        for other in [
            "Failed to connect to forge port 443 after 21003 ms: Couldn't connect to server",
            "Connection refused",
            "the connected account was refused (token missing, expired …)",
            "Could not resolve host: forge.example",
            "Operation timed out after 30000 milliseconds",
        ] {
            assert!(!local_network_failure(other), "{other}");
        }
    }

    /// The reason names this computer; the app says so in its own words, after the retries.
    #[test]
    fn a_copy_lost_to_this_computers_network_names_this_computer() {
        let reason = this_computer_offline(
            "hpbox",
            "No route to host",
            "checkout: could not read Username",
        );
        assert_eq!(cause_of(&reason), Some(CAUSE_LOCAL_GIT_NETWORK));
        assert!(reason.contains("hpbox"), "{reason}");
        // A copy fault still: the machine is paused like one and retried quietly first.
        assert_eq!(FaultKind::of(&reason), FaultKind::NoCheckout);
        assert!(said_after_retries(FaultKind::NoCheckout, &reason));
        let mut faults = Faults::default();
        faults.record("hpbox", "hpbox", FaultKind::NoCheckout, &reason, 1_000);
        assert!(!faults.get("hpbox").unwrap().lasting(1_001));
        faults.record("hpbox", "hpbox", FaultKind::NoCheckout, &reason, 1_100);
        faults.record("hpbox", "hpbox", FaultKind::NoCheckout, &reason, 1_200);
        assert!(faults.get("hpbox").unwrap().lasting(1_201));
        assert_eq!(
            faults.views("local")[0].cause.as_deref(),
            Some(CAUSE_LOCAL_GIT_NETWORK)
        );
    }

    #[test]
    fn a_worker_stopped_at_a_sign_in_or_confirmation_is_the_machines_fault() {
        use crate::agent::AgentKind;
        use crate::stall::StallCause;
        let (kind, reason) = blocked_start(AgentKind::Codex, StallCause::LoginPrompt).unwrap();
        assert_eq!(kind, FaultKind::AgentLogin);
        assert!(
            reason.contains("Codex") && reason.contains("`codex login`"),
            "{reason}"
        );
        // The reason sorts the same way where only its text travels.
        assert_eq!(FaultKind::of(&reason), FaultKind::AgentLogin);
        let (kind, reason) = blocked_start(AgentKind::ClaudeCode, StallCause::TrustPrompt).unwrap();
        assert_eq!(kind, FaultKind::StartFailed);
        assert!(reason.contains("Claude Code"), "{reason}");
        // #1466: the app names it in its own words, by its cause.
        assert_eq!(cause_of(&reason), Some(CAUSE_START_CONFIRMATION));
        assert_eq!(cause_of("cannot start on mbs: spawn failed"), None);
        for other in [StallCause::Hung, StallCause::NoResult, StallCause::Conflict] {
            assert!(blocked_start(AgentKind::Codex, other).is_none());
        }
    }

    #[test]
    fn a_start_confirmation_holds_only_its_repository_on_that_machine() {
        let mut faults = Faults::default();
        let hold = faults.hold_repo("mbs", "o/hellerio", 1000);
        assert_eq!(hold.failures, 1);
        assert_eq!(hold.retry_at, 1060);
        assert!(
            !faults.blocks("mbs", 1000),
            "the machine keeps starting workers"
        );
        assert_eq!(
            faults.repo_held_on("o/hellerio", 1000),
            vec!["mbs".to_owned()]
        );
        assert!(faults.repo_held_on("o/other", 1000).is_empty());
        assert!(
            faults.repo_held_on("o/hellerio", 1060).is_empty(),
            "its retry is due"
        );
        // Again in a row: the back-off grows like a machine's.
        assert_eq!(faults.hold_repo("mbs", "o/hellerio", 1060).retry_at, 1180);
        assert_eq!(faults.retry_now(1100), 0);
        assert!(
            faults.repo_held_on("o/hellerio", 1100).is_empty(),
            "a resume retries it"
        );
        // A resume starts the count afresh; the third in a row brings the notice.
        let first = faults.hold_repo("mbs", "o/hellerio", 1100);
        assert_eq!(first.failures, 1);
        let second = faults.hold_repo("mbs", "o/hellerio", first.retry_at);
        assert_eq!(second.failures, 2);
        let third = faults.hold_repo("mbs", "o/hellerio", second.retry_at);
        assert_eq!(third.failures, NOTICED_FAILURES);
        // A quiet half hour after the hold ran out forgets the earlier ones.
        let quiet = faults.hold_repo("mbs", "o/hellerio", third.retry_at + REPO_HOLD_FORGET_SECS);
        assert_eq!(quiet.failures, 1);
        faults.forget_repo_holds(quiet.retry_at + REPO_HOLD_FORGET_SECS - 1);
        assert_eq!(faults.repos.len(), 1);
        faults.forget_repo_holds(quiet.retry_at + REPO_HOLD_FORGET_SECS);
        assert!(faults.repos.is_empty());
    }

    #[test]
    fn a_single_start_confirmation_is_retried_quietly() {
        use crate::agent::AgentKind;
        use crate::stall::StallCause;
        let (kind, reason) = blocked_start(AgentKind::ClaudeCode, StallCause::TrustPrompt).unwrap();
        let mut faults = Faults::default();
        faults.record("mbs", "macbook-setup", kind, &reason, 0);
        // #1703: not at once, not after an hour without another start there.
        assert!(!faults.hosts["mbs"].lasting(0));
        assert!(!faults.hosts["mbs"].lasting(3600));
        faults.record("mbs", "macbook-setup", kind, &reason, 60);
        faults.record("mbs", "macbook-setup", kind, &reason, 180);
        assert!(faults.hosts["mbs"].lasting(180));
    }

    #[test]
    fn spawn_and_check_errors_are_sorted_by_kind() {
        let spawn = "cannot start claude: Unable to spawn claude because:\nNo viable candidates \
                     found in PATH \"/usr/bin:/bin:/usr/sbin:/sbin\"";
        assert_eq!(FaultKind::of(spawn), FaultKind::AgentMissing);
        assert_eq!(
            FaultKind::of("claude was not found in PATH or the usual install folders"),
            FaultKind::AgentMissing
        );
        assert_eq!(
            FaultKind::of("Codex is not logged in; run `codex login`"),
            FaultKind::AgentLogin
        );
        assert_eq!(
            FaultKind::of("worker worktree is unavailable"),
            FaultKind::StartFailed
        );
        assert_eq!(FaultKind::of("pty: out of ptys"), FaultKind::StartFailed);
        // An outdated build is never sorted as the copy error its old code produced.
        assert_eq!(
            FaultKind::of(
                "satellite: outdated build: mbs runs another build of gitoodo 0.1.0 (worktree: no such file)"
            ),
            FaultKind::Outdated
        );
        assert_eq!(FaultKind::Outdated.as_str(), "outdated");
        assert_eq!(
            serde_json::to_value(FaultKind::Outdated).unwrap(),
            "outdated"
        );
    }

    /// One issue's lost worktree is that issue's problem (#1491), never the machine's.
    #[test]
    fn a_missing_worktree_concerns_the_issue_only() {
        assert!(issue_level("worker worktree is unavailable"));
        assert!(issue_level("worker worktree does not match its assignment"));
        for machine in [
            "pty: out of ptys",
            "claude was not found in PATH",
            "cannot clone the repository: connection refused",
        ] {
            assert!(!issue_level(machine), "{machine}");
        }
    }

    /// A pause that the first retries end reaches nobody; one that lasts gets exactly one notice
    /// (#1491). A missing agent is told sooner, since only the person can install it.
    #[test]
    fn a_pause_is_noticed_once_and_only_once_it_lasts() {
        let mut faults = Faults::default();
        let kind = FaultKind::StartFailed;
        faults.record("local", "mac", kind, "pty: out of ptys", 0);
        assert!(!faults.notice_due("local", 0), "first failure: quiet");
        faults.record("local", "mac", kind, "pty: out of ptys", 60);
        assert!(!faults.notice_due("local", 60), "second failure: quiet");
        // Flapping: a start succeeds in between, so the count starts over.
        faults.resume("local");
        faults.record("local", "mac", kind, "pty: out of ptys", 200);
        faults.record("local", "mac", kind, "pty: out of ptys", 260);
        assert!(!faults.notice_due("local", 260));
        faults.record("local", "mac", kind, "pty: out of ptys", 380);
        assert!(faults.notice_due("local", 380), "third failure in a row");
        assert!(!faults.notice_due("local", 2000), "told once");
        // Few failures, but long: told after ten minutes.
        let mut slow = Faults::default();
        slow.record("mbs", "mbs", kind, "x", 0);
        assert!(!slow.notice_due("mbs", NOTICE_AFTER_SECS - 1));
        assert!(slow.notice_due("mbs", NOTICE_AFTER_SECS));
        // A missing agent: after one retry.
        let mut agent = Faults::default();
        agent.record("local", "mac", FaultKind::AgentMissing, "not found", 0);
        assert!(!agent.notice_due("local", 0));
        agent.record("local", "mac", FaultKind::AgentMissing, "not found", 60);
        assert!(agent.notice_due("local", 60));
    }

    /// An outdated machine is paused once (one notice), and each retry that finds it still
    /// outdated waits longer instead of trying again every round.
    #[test]
    fn an_outdated_machine_backs_off_and_is_noticed_once() {
        let mut faults = Faults::default();
        let reason = "satellite: outdated build: mbs runs another build of gitoodo 0.1.0";
        let kind = FaultKind::of(reason);
        assert_eq!(faults.record("mbs", "mbs", kind, reason, 0), Noted::Paused);
        let mut at = 0;
        let mut waits = Vec::new();
        for _ in 0..5 {
            let retry = faults.get("mbs").unwrap().retry_at;
            assert!(
                faults.blocks("mbs", retry - 1),
                "no retry before the back-off"
            );
            waits.push(retry - at);
            at = retry;
            assert_eq!(
                faults.record("mbs", "mbs", kind, reason, at),
                Noted::StillPaused,
                "a failed retry raises no second notice"
            );
        }
        assert_eq!(waits, [60, 120, 300, 600, 900]);
        // Updated: the next start succeeds and the pause ends.
        assert_eq!(
            faults.resume("mbs").map(|f| f.kind),
            Some(FaultKind::Outdated)
        );
    }

    #[test]
    fn a_machine_pauses_at_the_first_fault_backs_off_and_resumes_after_a_start() {
        let mut faults = Faults::default();
        assert!(!faults.blocks("local", 0));
        assert_eq!(
            faults.record(
                "local",
                "studio",
                FaultKind::AgentMissing,
                "not found",
                1000
            ),
            Noted::Paused
        );
        assert!(faults.blocks("local", 1000));
        assert!(faults.blocks("local", 1059));
        assert!(!faults.blocks("local", 1060), "the retry is due");
        assert!(!faults.blocks("mac-mini", 1000), "other machines go on");
        // The retry fails: still paused, longer.
        assert_eq!(
            faults.record(
                "local",
                "studio",
                FaultKind::AgentMissing,
                "not found",
                1060
            ),
            Noted::StillPaused
        );
        let fault = faults.get("local").unwrap().clone();
        assert_eq!(fault.failures, 2);
        assert_eq!(fault.since, 1000);
        assert_eq!(fault.retry_at, 1060 + 120);
        let views = faults.views("local");
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].host, "studio");
        assert!(views[0].local);
        assert_eq!(views[0].failures, 2);
        // A start succeeds: the pause ends, and the next fault alerts again.
        assert_eq!(faults.resume("local").map(|f| f.failures), Some(2));
        assert!(!faults.blocks("local", 1061));
        assert_eq!(faults.resume("local"), None);
        assert_eq!(
            faults.record("local", "studio", FaultKind::StartFailed, "pty", 2000),
            Noted::Paused
        );
    }

    #[test]
    fn an_unreachable_machine_is_told_once_after_the_threshold_and_ends_when_reached() {
        let mut faults = Faults::default();
        let t = UNREACHABLE_NOTICE_AFTER_SECS;
        assert!(!faults.away("nas", "nas", "asleep", 1000));
        assert!(!faults.away("nas", "nas", "asleep", 1000 + t - 1));
        assert!(!faults.blocks("nas", 1000 + t), "no pause for starts");
        assert!(faults.away("nas", "nas", "asleep", 1000 + t));
        assert!(!faults.away("nas", "nas", "asleep", 1000 + t + 30), "once");
        assert!(faults.reached("nas").is_some());
        assert!(faults.get("nas").is_none());
        // A short outage that ends in time never tells.
        assert!(!faults.away("nas", "nas", "asleep", 5000));
        assert!(faults.reached("nas").is_some());
        assert!(!faults.away("nas", "nas", "asleep", 5000 + t));
    }

    #[test]
    fn an_other_pause_is_neither_replaced_nor_ended_by_the_check() {
        let mut faults = Faults::default();
        faults.record("nas", "nas", FaultKind::AgentMissing, "no agent", 100);
        assert!(!faults.away("nas", "nas", "asleep", 100 + UNREACHABLE_NOTICE_AFTER_SECS));
        assert!(faults.reached("nas").is_none());
        assert_eq!(
            faults.get("nas").map(|f| f.kind),
            Some(FaultKind::AgentMissing)
        );
    }

    #[test]
    fn the_backoff_grows_and_stays_bounded() {
        let steps: Vec<i64> = (1..=8).map(backoff_secs).collect();
        assert_eq!(steps, [60, 120, 300, 600, 900, 900, 900, 900]);
    }

    #[test]
    fn only_issues_without_a_run_that_reached_the_agent_are_recoverable() {
        let mut ledger = Ledger::default();
        ledger.note_fault("a/o/r#1", 10);
        ledger.note_fault("a/o/r#1", 20);
        ledger.note_fault("a/o/r#2", 10);
        assert_eq!(ledger.issues["a/o/r#1"].faults, 2);
        assert!(ledger.reached("a/o/r#2"));
        assert!(!ledger.reached("a/o/r#2"));
        let stalled = ["a/o/r#1", "a/o/r#2", "a/o/r#3"];
        assert_eq!(ledger.recoverable(stalled), vec!["a/o/r#1".to_owned()]);
    }

    #[test]
    fn old_entries_are_pruned() {
        let mut ledger = Ledger::default();
        ledger.note_fault("a/o/r#1", 0);
        ledger.note_fault("a/o/r#2", LEDGER_MAX_AGE_SECS);
        assert!(ledger.prune(LEDGER_MAX_AGE_SECS + 1));
        assert_eq!(ledger.issues.keys().collect::<Vec<_>>(), ["a/o/r#2"]);
        assert!(!ledger.prune(LEDGER_MAX_AGE_SECS + 1));
    }

    #[test]
    fn the_ledger_survives_a_restart_and_a_broken_file_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Ledger::load(dir.path()), Ledger::default());
        let mut ledger = Ledger::default();
        ledger.note_fault("a/o/r#1", 5);
        ledger.save(dir.path()).unwrap();
        assert_eq!(Ledger::load(dir.path()), ledger);
        std::fs::write(path_in(dir.path()), "{broken").unwrap();
        assert_eq!(Ledger::load(dir.path()), Ledger::default());
    }

    fn line(event: &str, issue: &str, span: Option<&str>, result: Option<&str>) -> Line {
        let raw = serde_json::json!({
            "v": 2,
            "ts": "2026-11-16T19:50:40.595Z",
            "proc": "dispatcher",
            "event": event,
            "issue": issue,
            "span": span,
            "ctx": result.map_or_else(
                || serde_json::json!({}),
                |r| serde_json::json!({ "result": r })
            ),
        });
        Line::parse(&raw.to_string(), None).unwrap()
    }

    #[test]
    fn seeding_from_the_run_log_takes_issues_whose_runs_all_failed_to_start() {
        let lines = [
            // Only failed starts: recoverable.
            line(RUN_END, "a/o/r#1", None, Some("start_failed")),
            line(RUN_END, "a/o/r#1", None, Some("start_failed")),
            // A failed start, then a run that reached the agent and stalled for real.
            line(RUN_END, "a/o/r#2", None, Some("start_failed")),
            line(SPAN_START, "a/o/r#2", Some("worker.run"), None),
            line(RUN_END, "a/o/r#2", None, Some("stalled")),
            // A run that reached the agent, no machine fault.
            line(RUN_END, "a/o/r#3", None, Some("needs_human")),
            // Pre-agent ends without a failed start (lease refused) are no machine fault.
            line(RUN_END, "a/o/r#4", None, Some("lease_refused")),
            // A failed start after a run that reached the agent (its `worker.run` step).
            line(SPAN_START, "a/o/r#5", Some("worker.run"), None),
            line(RUN_END, "a/o/r#5", None, Some("start_failed")),
        ];
        let mut ledger = Ledger::default();
        ledger.note_fault("a/o/r#9", 1);
        ledger.seed(&lines);
        assert!(ledger.seeded);
        assert_eq!(
            ledger.issues.keys().collect::<Vec<_>>(),
            ["a/o/r#1", "a/o/r#9"]
        );
        assert_eq!(ledger.issues["a/o/r#1"].faults, 2);
        assert!(ledger.issues["a/o/r#1"].last_at > 1_700_000_000);
    }
}
