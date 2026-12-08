//! Why the autopilot gave up on an issue (`stalled`). The dispatcher records the cause when it
//! sets the label, in `<state dir>/stall.json`, keyed like its leases (`<account>/<owner/repo>#n`);
//! the classifier shows it in the read model, so "Asked of me" can say in one line why the issue
//! is stuck and which way out fits ("try again" for a cause that looks passing). The label stays
//! the truth: a record only shows while the issue carries `stalled`, and the next stall of the
//! same issue replaces it. Old records are pruned when the file is written.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const FILE_NAME: &str = "stall.json";

/// Records older than this are dropped on the next write.
const KEEP_SECS: i64 = 60 * 24 * 3600;
/// At most this many records are kept (the newest).
const MAX_ENTRIES: usize = 500;

/// Why the dispatcher set `stalled`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StallCause {
    /// The worker stopped giving signs of life, also after the restarts.
    Hung,
    /// Every run ended without a pull request.
    NoResult,
    /// The checks of the pull request kept failing after the restarts.
    ChecksFailing,
    /// The pull request could not be merged in all attempts.
    MergeFailed,
    /// The worktree of the issue was held by another run, so no worker could start.
    LeaseRefused,
    /// The agent sat at a confirmation it asks before it starts (trusting the folder), so it
    /// never began; [`blocking_prompt`] read it off the worker's screen.
    TrustPrompt,
    /// The agent sat at its sign-in instead of working; [`blocking_prompt`] read it off the
    /// worker's screen.
    LoginPrompt,
    /// The pull request conflicts with its base branch: someone resolves it in the pull request
    /// (the dispatcher left a comment there naming the files).
    Conflict,
    /// The pull request's branch could not be brought up to date with its base (forge, network,
    /// git refused), also after a retry.
    UpdateFailed,
    /// The base branch moved again every time the branch was updated, before the checks finished.
    BaseMoving,
    /// A check the branch rule requires never reported anything for the pull request's head, and
    /// nothing else ran (#2064): CI skipped or never started it, so waiting brought nothing. A new
    /// push of the branch starts CI again; retrying the same head waits for the same nothing.
    ChecksMissing,
    /// Not recorded: the issue was stuck before the dispatcher kept stall records. The backlog
    /// sweep writes such a record afterwards ([`Stall::unrecorded`]) so the resolver gets its one
    /// attempt and works out the cause itself.
    Unknown,
}

impl StallCause {
    /// Whether the cause looks passing, so trying again is worth it: a worktree another run held
    /// is free once that run ended, and a base that was busy for a while calms down. A hang
    /// is not: it hung on every restart already, so a new run would hang the same way. Failing
    /// checks, runs without a result, failed merges, a conflict and an update git refuses come
    /// back unless someone changes the pull request or the repository first; so does a required
    /// check that never reported: the same head gets no new CI run until something pushes it
    /// (the resolver's attempt, which [`crate::resolver`] gives it). The app decides
    /// from the cause, not from this flag of older records (`src/views/questions/needsModel.ts`).
    #[must_use]
    pub const fn transient(self) -> bool {
        matches!(self, Self::LeaseRefused | Self::BaseMoving)
    }

    /// Stable name (the wire spelling).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hung => "hung",
            Self::NoResult => "no_result",
            Self::ChecksFailing => "checks_failing",
            Self::MergeFailed => "merge_failed",
            Self::LeaseRefused => "lease_refused",
            Self::TrustPrompt => "trust_prompt",
            Self::LoginPrompt => "login_prompt",
            Self::Conflict => "conflict",
            Self::UpdateFailed => "update_failed",
            Self::BaseMoving => "base_moving",
            Self::ChecksMissing => "checks_missing",
            Self::Unknown => "unknown",
        }
    }
}

/// One recorded stall; part of the read model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stall {
    pub cause: StallCause,
    /// Runs the issue got before the autopilot gave up; absent when not counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runs: Option<u32>,
    /// Unix seconds when the issue was stalled.
    pub at: i64,
    /// The cause looks passing ([`StallCause::transient`]), so "try again" is recommended.
    #[serde(default)]
    pub transient: bool,
    /// The required checks that never reported, for [`StallCause::ChecksMissing`] (#2064), as
    /// the branch rule names them; empty otherwise and in records of older versions, and then
    /// left out of the file (an older version ignores it).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<String>,
    /// Why the runs ended without a pull request, for [`StallCause::NoResult`] when Gitoodo
    /// could tell; absent otherwise and in records of older versions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<NoResultReason>,
    /// One short line behind [`Self::reason`]: the refusal of the delivery, the question the
    /// worker asked in its text, what it waited for. Credentials scrubbed, one line, at most
    /// [`MAX_DETAIL_CHARS`] ([`detail_line`]); the worker's own words, so only ever shown as
    /// quoted text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl Stall {
    #[must_use]
    pub const fn new(cause: StallCause, runs: Option<u32>, at: i64) -> Self {
        Self {
            cause,
            runs,
            at,
            transient: cause.transient(),
            checks: Vec::new(),
            reason: None,
            detail: None,
        }
    }

    /// The stall naming `checks`, the required checks that never reported (#2064).
    #[must_use]
    pub fn with_checks(mut self, checks: Vec<String>) -> Self {
        self.checks = checks;
        self
    }

    /// The stall saying why its runs ended without a pull request, with the line behind it
    /// ([`detail_line`]); only for [`StallCause::NoResult`], every other cause stays as it is.
    #[must_use]
    pub fn with_reason(mut self, reason: Option<NoResultReason>, detail: Option<&str>) -> Self {
        if self.cause == StallCause::NoResult {
            self.reason = reason;
            self.detail = reason.and(detail).and_then(detail_line);
        }
        self
    }

    /// Whether Gitoodo itself stopped the runs ([`NoResultReason::gitoodo_side`]).
    #[must_use]
    pub fn gitoodo_side(&self) -> bool {
        self.cause == StallCause::NoResult && self.reason.is_some_and(NoResultReason::gitoodo_side)
    }
}

/// Why the runs of a [`StallCause::NoResult`] stall ended without a pull request, as far as
/// Gitoodo could tell at the end of the last run. "Runs without a result" alone left the human to
/// guess, and most of these stops have a cause and a way out of their own. Absent when the last
/// run gave no sign (a worker machine reports no screen) and in records of older versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoResultReason {
    /// `gitoodo worker pr` or `gitoodo worker push` refused the delivery and nothing was
    /// delivered after it: the worker had work and could have fixed what the refusal named.
    DeliveryRefused,
    /// The agent exited right after its start or restart ([`QUICK_EXIT_SECS`]): the restart
    /// failed, not the work.
    StartFailed,
    /// The worker still waited for its own background work (a long test, a busy machine, a
    /// desktop turn) when its run was ended.
    WaitKilled,
    /// The worker's last words were a question, asked in its text instead of with `gitoodo ask`,
    /// so nobody was asked.
    AskedInText,
    /// The run changed nothing against the base branch.
    NoChange,
    /// The run left changes on the branch without delivering them and said nothing Gitoodo
    /// could read as a reason.
    Undelivered,
    /// The worker wanted to wait for a busy shared resource once more after the issue had waited
    /// [`crate::resource_wait::MAX_WAITS`] times within a day (`gitoodo worker needs
    /// --resource`): the wait was refused, or, from a worker machine, the issue stalled.
    WaitLimit,
}

impl NoResultReason {
    /// Stable name (the wire spelling).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DeliveryRefused => "delivery_refused",
            Self::StartFailed => "start_failed",
            Self::WaitKilled => "wait_killed",
            Self::AskedInText => "asked_in_text",
            Self::NoChange => "no_change",
            Self::Undelivered => "undelivered",
            Self::WaitLimit => "wait_limit",
        }
    }

    /// Whether Gitoodo itself stopped the run rather than the work: a delivery it refused for a
    /// reason the worker could have fixed, or a restart that failed. Such a stop does not count as
    /// the issue getting stuck again after the resolver got it moving
    /// ([`crate::resolver::decide`]).
    #[must_use]
    pub const fn gitoodo_side(self) -> bool {
        matches!(self, Self::DeliveryRefused | Self::StartFailed)
    }
}

/// A run that ended this soon after its start (or restart) did no work: the agent exited right
/// away ([`NoResultReason::StartFailed`]).
pub const QUICK_EXIT_SECS: i64 = 120;

/// At most this many characters of a stall's [`Stall::detail`].
pub const MAX_DETAIL_CHARS: usize = 240;

/// `text` as a stall's [`Stall::detail`]: credentials scrubbed, on one line, at most
/// [`MAX_DETAIL_CHARS`]; `None` when nothing is left.
#[must_use]
pub fn detail_line(text: &str) -> Option<String> {
    let one: String = crate::stall_solve::clean(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if one.is_empty() {
        return None;
    }
    if one.chars().count() <= MAX_DETAIL_CHARS {
        return Some(one);
    }
    let cut: String = one.chars().take(MAX_DETAIL_CHARS - 1).collect();
    Some(format!("{}…", cut.trim_end()))
}

/// Why an issue worker that ended its turn again without a result stopped, read off the end of
/// its screen (`screen`, plain text): still waiting for its own background work
/// ([`background_work`]), or a question in its last message ([`last_question`]), with the line
/// behind it. `None` when the screen says neither.
#[must_use]
pub fn idle_reason(screen: &str) -> Option<(NoResultReason, Option<String>)> {
    let tail = screen_tail(screen);
    if background_work(tail) {
        let said = last_message(tail);
        return Some((NoResultReason::WaitKilled, said));
    }
    last_question(tail).map(|q| (NoResultReason::AskedInText, Some(q)))
}

/// The end of `screen` that [`idle_reason`] reads: what the agent showed last.
fn screen_tail(screen: &str) -> &str {
    let start = screen.len().saturating_sub(PROMPT_TAIL);
    let start = (start..screen.len())
        .find(|&i| screen.is_char_boundary(i))
        .unwrap_or(screen.len());
    &screen[start..]
}

/// Marks with which agents start a message or a tool call on their screen.
const MESSAGE_MARKS: [char; 3] = ['⏺', '●', '•'];

/// Whether `line` is the agent's frame rather than its words: the input box, its rules and
/// footer, the spinner and status lines, the hint how to resume.
fn chrome(line: &str) -> bool {
    let line = line.trim();
    line.is_empty()
        || line.starts_with([
            '❯', '>', '─', '━', '⏵', '✻', '✶', '✢', '✳', '✽', '*', '·', '⎿', '↓',
        ])
        || line.starts_with("? for shortcuts")
        || line.starts_with("Resume this session")
        || line.starts_with("claude --resume")
        || line.contains("esc to interrupt")
        || line
            .chars()
            .all(|c| matches!(c, '─' | '━' | '═' | '-' | '│' | '╭' | '╮' | '╰' | '╯'))
}

/// The agent's last message on `screen`: from the last line that starts with a message mark
/// ([`MESSAGE_MARKS`]) to the frame below it, on one line. `None` without such a line.
fn last_message(screen: &str) -> Option<String> {
    let lines: Vec<&str> = screen.lines().collect();
    let start = lines
        .iter()
        .rposition(|l| l.trim_start().starts_with(MESSAGE_MARKS))?;
    let mut words = Vec::new();
    for (i, line) in lines[start..].iter().enumerate() {
        if i > 0 && (chrome(line) || line.trim_start().starts_with(MESSAGE_MARKS)) {
            break;
        }
        words.push(line.trim().trim_start_matches(MESSAGE_MARKS).trim());
    }
    detail_line(&words.join(" "))
}

/// The question the agent's last message on `screen` asks ([`last_message`]), when it asks one:
/// one of its sentences ends with a question mark (one inside a word or a link does not count).
/// A worker that asked with `gitoodo ask` parks and never ends this way, so such a question went
/// to nobody.
#[must_use]
pub fn last_question(screen: &str) -> Option<String> {
    let message = last_message(screen)?;
    let chars: Vec<char> = message.chars().collect();
    let asks = chars.iter().enumerate().any(|(i, c)| {
        matches!(c, '?' | '？' | '؟')
            && chars.get(i + 1).is_none_or(|n| {
                n.is_whitespace() || matches!(n, '"' | '\'' | '”' | '“' | ')' | '*')
            })
    });
    asks.then_some(message)
}

impl Stall {
    /// The record the backlog sweep writes for an issue stuck without one: cause unknown, stalled
    /// when the issue last changed on the forge (`updated_at`, which a label change moves too),
    /// or `now` when that is unknown or in the future. Kept no older than the records are kept,
    /// so it is not dropped (and written again) before the resolver's attempt.
    #[must_use]
    pub fn unrecorded(updated_at: Option<i64>, now: i64) -> Self {
        let at = updated_at
            .filter(|&at| at > 0)
            .map_or(now, |at| at.min(now))
            .max(now - KEEP_SECS / 2);
        Self::new(StallCause::Unknown, None, at)
    }
}

/// Stalls by key `<account>/<owner/repo>#<number>`.
pub type Stalls = BTreeMap<String, Stall>;

#[must_use]
pub fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

/// Reads the file; a missing or broken one knows no cause.
#[must_use]
pub fn load(state_dir: &Path) -> Stalls {
    std::fs::read_to_string(path_in(state_dir))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Writes the file atomically (temp file, rename).
///
/// # Errors
/// The file cannot be written.
fn save(state_dir: &Path, stalls: &Stalls) -> std::io::Result<()> {
    std::fs::create_dir_all(state_dir)?;
    let path = path_in(state_dir);
    let tmp = path.with_extension("json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(stalls).map_err(std::io::Error::other)?,
    )?;
    std::fs::rename(&tmp, &path)
}

/// `stalls` with `key` set to `stall`, without records older than [`KEEP_SECS`] before `now`
/// and at most [`MAX_ENTRIES`], the newest kept.
#[must_use]
pub fn with(mut stalls: Stalls, key: &str, stall: Stall, now: i64) -> Stalls {
    stalls.insert(key.to_owned(), stall);
    stalls.retain(|_, s| now - s.at <= KEEP_SECS);
    if stalls.len() > MAX_ENTRIES {
        let mut ages: Vec<i64> = stalls.values().map(|s| s.at).collect();
        ages.sort_unstable_by(|a, b| b.cmp(a));
        let cut = ages[MAX_ENTRIES - 1];
        stalls.retain(|_, s| s.at >= cut);
    }
    stalls
}

/// Screen text a worker shows while it waits at a prompt it cannot pass alone, without spaces and
/// in lower case: a terminal drawn with cursor moves loses its spaces in the transcript.
/// Start confirmations count as trust prompts: Claude Code's folder trust and its one-time
/// "Bypass Permissions mode" confirmation, Codex's and Antigravity's folder trust, and the
/// first-run screens of a fresh machine (#2251) that `agent::first_run` answers beforehand:
/// Claude Code's theme choice, Antigravity's welcome with its colour scheme. Also the start
/// dialogs an agent may show before its first turn ([`START_DIALOGS`]).
const TRUST_PROMPTS: [&str; 9] = [
    "isthisaprojectyoucreatedoroneyoutrust",
    "doyoutrustthefilesinthisfolder",
    "yes,itrustthisfolder",
    "runninginbypasspermissionsmode",
    "doyoutrustthecontentsofthisdirectory",
    "trustthisfolder?",
    "doyoutrustthecontentsofthisproject",
    "choosethetextstylethatlooksbestwithyourterminal",
    "chooseyourcolorscheme",
];
/// Start dialogs that wait for a choice before the agent's first turn, each by a line only the
/// dialog shows (its options or its title; a notice of the same thing in the history does not
/// count): an update offer with its "skip until next version", the review of new or changed
/// hooks with its "trust all and continue", the offer of a newer model with its "use existing
/// model", and the project's new MCP servers (several, or one with its "use this and all future
/// MCP servers in this project").
const START_DIALOGS: [&str; 5] = [
    "skipuntilnextversion",
    "trustallandcontinue",
    "useexistingmodel",
    "newmcpserversfoundinthisproject",
    "usethisandallfuturemcpserversinthisproject",
];
/// Sign-in screens: Claude Code's, Codex's welcome screen with its ways to sign in (Gemini CLI's:
/// `agent::login::GEMINI_SIGN_IN`), and the question whether to use an API key found in the
/// environment.
const LOGIN_PROMPTS: [&str; 9] = [
    "pleaserun/login",
    "selectloginmethod",
    "signinwithchatgpt",
    "signinwithdevicecode",
    "choosehowyouwanttousecodex",
    "invalidapikey",
    // Codex whose ChatGPT sign-in ended (its token renewal was refused): it offers an API key.
    "provideyourownapikey",
    // An API key in the environment: the agent asks whether to use it instead of the sign-in.
    "detectedacustomapikeyinyourenvironment",
    "doyouwanttousethisapikey?",
];
/// Only the end of the screen counts: a prompt answered earlier in the run is no reason.
const PROMPT_TAIL: usize = 4096;

/// The prompt a worker waits at, read off the end of its plain screen text (see
/// [`crate::logging::transcript::Plain`]): the folder trust confirmation or the sign-in. `None`
/// when the end of the text shows neither.
#[must_use]
pub fn blocking_prompt(text: &str) -> Option<StallCause> {
    // Rows padded to the full width (a wide terminal, the Windows console) would fill the tail
    // with blanks and push the prompt out of it.
    let text = compact(text);
    let text = text.as_str();
    let start = text.len().saturating_sub(PROMPT_TAIL);
    let start = (start..text.len())
        .find(|&i| text.is_char_boundary(i))
        .unwrap_or(text.len());
    let squashed: String = text[start..]
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if TRUST_PROMPTS
        .iter()
        .chain(START_DIALOGS.iter())
        .any(|p| squashed.contains(p))
    {
        return Some(StallCause::TrustPrompt);
    }
    LOGIN_PROMPTS
        .iter()
        .chain(crate::agent::login::GEMINI_SIGN_IN.iter())
        .any(|p| squashed.contains(p))
        .then_some(StallCause::LoginPrompt)
}

/// `text` without the blanks at the end of each line and of the whole.
fn compact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out.truncate(out.trim_end().len());
    out
}

/// Unix seconds from when a worker no longer stalls at a start dialog (folder trust, the bypass
/// confirmation, a sign-in): such a run pauses its machine and its issue goes back into the
/// queue. A stall at such a dialog from before ends differently now.
pub const START_DIALOGS_FIXED: i64 = 1_795_107_031;

/// Whether what stalled an issue no longer holds, so it may go back into the queue by itself:
/// a start dialog stall from before [`START_DIALOGS_FIXED`], or a refused lease that no longer
/// refuses (`lease_held == false`). Every other cause would repeat or needs a person.
#[must_use]
pub const fn resolved(stall: &Stall, lease_held: bool) -> bool {
    match stall.cause {
        StallCause::TrustPrompt | StallCause::LoginPrompt => stall.at < START_DIALOGS_FIXED,
        StallCause::LeaseRefused => !lease_held,
        _ => false,
    }
}

/// What an agent's status line counts while its own background work runs (squashed, lower case):
/// Claude Code's "2 shells, 1 monitor still running", Codex's "1 background terminal running".
const BACKGROUND_UNITS: [&str; 9] = [
    "shells",
    "shell",
    "monitors",
    "monitor",
    "tasks",
    "task",
    "task(s)",
    "monitor(s)",
    "shell(s)",
];
const BACKGROUND_TERMINALS: [&str; 2] = ["backgroundterminalsrunning", "backgroundterminalrunning"];

/// `squashed[..end]` ends with a count and one of `words` ("2shells", "1monitor",
/// "3backgroundtasks").
fn counted(squashed: &str, end: usize, words: &[&str]) -> bool {
    let head = &squashed[..end];
    words.iter().any(|word| {
        head.strip_suffix(word).is_some_and(|rest| {
            let rest = rest.strip_suffix("background").unwrap_or(rest);
            rest.rsplit(|c: char| !c.is_ascii_digit())
                .next()
                .is_some_and(|digits| digits.bytes().any(|b| b != b'0'))
        })
    })
}

/// Whether `part` is exactly a count of background work ("2 shells", "1 monitor",
/// "3 background tasks"), lower case.
fn count_of_work(part: &str) -> bool {
    let part = part.strip_suffix(" running").unwrap_or(part);
    let mut words = part.split_whitespace();
    let count = words
        .next()
        .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()) && n.bytes().any(|b| b != b'0'));
    let mut unit = words.next();
    if unit == Some("background") {
        unit = words.next();
    }
    count && unit.is_some_and(|u| BACKGROUND_UNITS.contains(&u)) && words.next().is_none()
}

/// Claude Code's footer while background work runs: "⏵⏵ bypass permissions on · 2 shells",
/// "… · 1 shell, 1 monitor". Only a whole `·` segment that is nothing but counts counts, so
/// prose ("Run 2 shells") does not.
fn footer_counts(text: &str) -> bool {
    text.lines().any(|line| {
        let line = line.trim().to_ascii_lowercase();
        let hintless = |segment: &str| {
            let segment = segment.trim();
            let count = segment
                .trim_end_matches(" (↓ to manage)")
                .trim_end_matches(" (↓ to view)");
            count.split(',').all(|part| count_of_work(part.trim()))
        };
        line.split(['·', '∙']).skip(1).any(hintless)
            || (line.starts_with(|c: char| c.is_ascii_digit()) && hintless(&line))
    })
}

/// Antigravity renders each active command as a bullet, a clock, the command and its status.
fn antigravity_running(line: &str) -> bool {
    let Some((clock, body)) = line
        .trim()
        .strip_prefix("● [")
        .and_then(|s| s.split_once("] "))
    else {
        return false;
    };
    if clock.len() != 8
        || clock.as_bytes()[2] != b':'
        || clock.as_bytes()[5] != b':'
        || clock.parse::<jiff::civil::Time>().is_err()
    {
        return false;
    }
    let Some((command, status)) = body.rsplit_once(' ') else {
        return false;
    };
    !command.trim().is_empty()
        && matches!(status, "running" | "(running)" | "running…")
        && !command.ends_with(" is")
        && !command.ends_with(" not")
        && !command.ends_with(" still")
}

/// Whether the agent's screen says its own background work still runs (shells, monitors,
/// background terminals it started): a turn that ended to wait for them goes on by itself once
/// they finish, so it owes no result yet. Only a count in front counts ("2 shells still
/// running", the footer's "· 1 shell"), not prose like "the build is still running".
#[must_use]
pub fn background_work(text: &str) -> bool {
    let squashed: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    let claude = squashed
        .match_indices("stillrunning")
        .any(|(at, _)| counted(&squashed, at, &BACKGROUND_UNITS));
    claude
        || footer_counts(text)
        || text.lines().any(antigravity_running)
        || BACKGROUND_TERMINALS.iter().any(|phrase| {
            squashed
                .match_indices(phrase)
                .any(|(at, _)| counted(&squashed, at + "background".len(), &["background"]))
        })
}

/// Plain text of raw terminal output (escape sequences gone), for [`blocking_prompt`].
#[must_use]
pub fn plain_text(bytes: &[u8]) -> String {
    let mut plain = crate::logging::transcript::Plain::default();
    let mut out = Vec::new();
    plain.feed(bytes, &mut |line| out.extend_from_slice(line));
    plain.finish(&mut |line| out.extend_from_slice(line));
    String::from_utf8_lossy(&out).into_owned()
}

/// The prompt the last attempt of run `run_id` ended at, from its transcript in `log_dir`.
#[must_use]
pub fn prompt_in_run(log_dir: &Path, run_id: &str) -> Option<StallCause> {
    let last = crate::logging::transcript::find(log_dir, run_id).pop()?;
    let text =
        crate::logging::transcript::read(&last, crate::logging::transcript::MAX_BYTES).ok()?;
    blocking_prompt(&text)
}

/// Why the autopilot gave up on the issues `keys` whose stall was never recorded (stalled by an
/// older version), read from the log lines of their last run in `log_dir`: a refused merge,
/// failing checks, a held working copy, a hang (and the prompt it hung at), else runs without a
/// result. Issues without lines there are absent.
#[must_use]
pub fn infer(log_dir: &Path, keys: &std::collections::BTreeSet<String>) -> Stalls {
    use crate::logging::run::{RUN_END, SPAN_END};
    use crate::logging::timeline::{Line, log_files, read_files};
    if keys.is_empty() {
        return Stalls::new();
    }
    let lines = read_files(&log_files(log_dir), |line: &Line| {
        (line.event == SPAN_END || line.event == RUN_END)
            && line.run_id.as_deref().is_some_and(|r| !r.is_empty())
            && line.issue.as_ref().is_some_and(|i| keys.contains(i))
    });
    let mut by_key: BTreeMap<&str, Vec<&Line>> = BTreeMap::new();
    for line in &lines {
        if let Some(issue) = line.issue.as_deref() {
            by_key.entry(issue).or_default().push(line);
        }
    }
    let mut out = Stalls::new();
    for (key, mut lines) in by_key {
        lines.sort_by_key(|l| (l.at, l.seq));
        let Some(last) = lines.last() else {
            continue;
        };
        let run_id = last.run_id.clone().unwrap_or_default();
        let run: Vec<&&Line> = lines
            .iter()
            .filter(|l| l.run_id.as_deref() == Some(run_id.as_str()))
            .collect();
        let failed = |span: &str| {
            run.iter().any(|l| {
                l.event == SPAN_END
                    && l.span.as_deref() == Some(span)
                    && l.result().is_some_and(|r| r != "ok")
                    && l.ctx_str("error_kind") != Some("needs_human")
            })
        };
        let kind = |k: &str| {
            run.iter().any(|l| {
                l.ctx_str("error_kind") == Some(k) || (l.event == RUN_END && l.result() == Some(k))
            })
        };
        let cause = if failed("merge") {
            StallCause::MergeFailed
        } else if failed("checks.wait") {
            StallCause::ChecksFailing
        } else if kind("lease_refused") {
            StallCause::LeaseRefused
        } else if kind("stalled") || kind("hung") {
            prompt_in_run(log_dir, &run_id).unwrap_or(StallCause::Hung)
        } else {
            prompt_in_run(log_dir, &run_id).unwrap_or(StallCause::NoResult)
        };
        out.insert(key.to_owned(), Stall::new(cause, None, last.at / 1000));
    }
    out
}

/// Records why the issue `key` was stalled.
///
/// # Errors
/// The file cannot be written.
pub fn record(state_dir: &Path, key: &str, stall: Stall) -> std::io::Result<()> {
    let _guard = WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = stall.at;
    save(state_dir, &with(load(state_dir), key, stall, now))
}

static WRITE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Drops only issues confirmed closed beyond the hygiene grace period whose records
/// still match the snapshot taken before the forge queries.
///
/// # Errors
/// The state file cannot be written.
pub fn prune_closed(
    state_dir: &Path,
    closed: &std::collections::BTreeSet<String>,
    observed: &Stalls,
) -> std::io::Result<()> {
    let _guard = WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut records = load(state_dir);
    let before = records.len();
    records.retain(|key, value| !closed.contains(key) || observed.get(key) != Some(value));
    if records.len() != before {
        save(state_dir, &records)?;
    }
    Ok(())
}

/// Removes any recorded stall for `key` (no-op when absent).
///
/// # Errors
/// The file cannot be written.
pub fn clear(state_dir: &Path, key: &str) -> std::io::Result<()> {
    let _guard = WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut stalls = load(state_dir);
    if stalls.remove(key).is_some() {
        save(state_dir, &stalls)?;
    }
    Ok(())
}

/// Rows at the bottom of a screen read for a dialog [`esc_dialog`] can close.
const DIALOG_ROWS: usize = 15;

/// Whether the bottom of a screen's `rows` shows a dialog the agent closes with Esc: its hint
/// ("Esc to cancel", "Enter to select") or a numbered list of options (at least two rows
/// `1. …`, `2. …`, a selection mark in front allowed). Pressing Esc there declines the
/// permission or the question; the agent then goes on without it.
#[must_use]
pub fn esc_dialog(rows: &str) -> bool {
    let bottom: Vec<&str> = rows
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let bottom = &bottom[bottom.len().saturating_sub(DIALOG_ROWS)..];
    let hint = bottom.iter().any(|line| {
        let lower = line.to_lowercase();
        lower.contains("esc to cancel") || lower.contains("enter to select")
    });
    let numbered = |line: &str| {
        let line = line.trim_start_matches(['❯', '>', '›', '→', ' ', '│', '|']);
        let digits = line.chars().take_while(char::is_ascii_digit).count();
        digits > 0
            && digits < 3
            && line[digits..].starts_with(['.', ')'])
            && line[digits + 1..].starts_with(' ')
            && line[digits + 1..].trim().chars().next().is_some()
    };
    hint || bottom.iter().filter(|l| numbered(l)).count() >= 2
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dialogs the agents draw at the bottom of their screen: a permission with its numbered
    /// choices and hint, a question's options; ordinary output does not count.
    #[test]
    fn a_dialog_esc_closes_is_told_from_output() {
        let permission = "\
⏺ Bash(cargo build)
╭──────────────────────────────────────────╮
│ Bash command                             │
│   cargo build --release                  │
│ Do you want to proceed?                  │
│ ❯ 1. Yes                                 │
│   2. Yes, and don't ask again            │
│   3. No, and tell Claude what to do      │
╰──────────────────────────────────────────╯
";
        assert!(esc_dialog(permission));
        let question = "Which branch?\n\n❯ 1. main\n  2. dev\n\nEnter to select · ↑/↓ to navigate · Esc to cancel\n";
        assert!(esc_dialog(question));
        assert!(esc_dialog("Pick one\n  Esc to cancel"));
        // One numbered line, a numbered list far above the bottom, and prose do not.
        assert!(!esc_dialog("1. Fixed the parser\nAll tests pass.\n"));
        let scrolled = format!("1. a\n2. b\n{}", "line\n".repeat(20));
        assert!(!esc_dialog(&scrolled));
        assert!(!esc_dialog("Version 2.1.333\n12.5% done\n"));
    }

    /// The end of a screen as the dispatcher logs showed them: the agent's last message, its
    /// status line and the input box.
    fn screen(message: &str, status: &str) -> String {
        format!(
            "⏺ Bash(cargo test)\n  ⎿  ok\n{message}\n✻ Brewed for 11s · done 3:08{status}\n\
             ────────────────────────────\n❯ \n ⏵⏵ bypass permissions on · esc to interrupt\n"
        )
    }

    #[test]
    fn an_idle_end_says_whether_the_worker_still_waited_or_asked_in_its_text() {
        // Still waiting for its own monitor: ended while it waited, with what it said.
        // spellchecker:off (German and Spanish text)
        let waiting = screen(
            "⏺ Ich warte auf das Ende des Laufs auf dem Testrechner; der Monitor meldet es.",
            " · 1 shell, 1 monitor still running",
        );
        let (reason, said) = idle_reason(&waiting).unwrap();
        assert_eq!(reason, NoResultReason::WaitKilled);
        assert!(said.unwrap().starts_with("Ich warte auf das Ende"));
        // A question in its last message, no `gitoodo ask`: asked in its text.
        let asked = screen(
            "⏺ Der Build braucht mehr Speicher als frei ist.\n  Soll ich ihn mit -j 2 starten \
             oder warten, bis der andere Worker fertig ist?",
            "",
        );
        let (reason, question) = idle_reason(&asked).unwrap();
        assert_eq!(reason, NoResultReason::AskedInText);
        assert_eq!(
            question.as_deref(),
            Some(
                "Der Build braucht mehr Speicher als frei ist. Soll ich ihn mit -j 2 starten \
                 oder warten, bis der andere Worker fertig ist?"
            )
        );
        // A question mark inside a link or a word is no question; a plain summary says nothing.
        let link = screen("⏺ Done, see http://host/x?page=2 for the report.", "");
        assert_eq!(idle_reason(&link), None);
        let summary = screen("⏺ Alle Tests grün.", "");
        // spellchecker:on
        assert_eq!(idle_reason(&summary), None);
        // A question asked earlier in the run, answered by later work, does not count.
        let earlier = format!("⏺ Should I go on?\n{}", screen("⏺ Going on.", ""));
        assert_eq!(idle_reason(&earlier), None);
        assert_eq!(last_question(""), None);
    }

    #[test]
    fn start_dialogs_block_like_a_start_confirmation() {
        let dialogs = [
            "  ✨ Update available! 1.2.0 -> 1.3.0\n\n› 1. Update now\n  2. Skip\n  3. Skip until next version\n\n  Press enter to continue",
            "  Hooks need review\n  1 hook is new or changed.\n  Hooks can run outside the sandbox after you trust them.\n› 1. Review hooks\n  2. Trust all and continue\n  3. Continue without trusting (hooks won't run)",
            "  A newer model is available\n› 1. Try new model\n  2. Use existing model",
            "╭──────────────────────────────╮\n│ 2 new MCP servers found in this project │\n│ Select any you wish to enable. │\n│ ❯ ◉ alpha  ◉ beta │\n╰──────────────────────────────╯",
            "  New MCP server found in this project: alpha\n ❯ 1. Use this and all future MCP servers in this project\n   2. Use this MCP server\n   3. Continue without using this MCP server",
        ];
        for dialog in dialogs {
            assert_eq!(
                blocking_prompt(dialog),
                Some(StallCause::TrustPrompt),
                "{dialog}"
            );
        }
        // The key in the environment is about signing in.
        let key = "  Detected a custom API key in your environment\n  ANTHROPIC_API_KEY: sk-ant-...abcd\n  Do you want to use this API key?\n ❯ 1. Yes\n   2. No (recommended)";
        assert_eq!(blocking_prompt(key), Some(StallCause::LoginPrompt));
        // A notice of the same things in the history blocks nothing.
        for notice in [
            "  ⚠ 1 hook needs review before it can run.\n› ",
            "  Update available: 1.3.0 · restart to apply\n❯ ",
            "  Model migration finished.\n❯ ",
        ] {
            assert_eq!(blocking_prompt(notice), None, "{notice}");
        }
    }

    #[test]
    fn a_reason_and_its_line_belong_to_runs_without_a_result_only() {
        let long = format!("token ghp_{} {}", "a".repeat(36), "x ".repeat(400));
        let stall = Stall::new(StallCause::NoResult, Some(1), 5)
            .with_reason(Some(NoResultReason::DeliveryRefused), Some(&long));
        let detail = stall.detail.clone().unwrap();
        assert!(detail.chars().count() <= MAX_DETAIL_CHARS);
        assert!(
            !detail.contains(&"a".repeat(36)),
            "credentials scrubbed: {detail}"
        );
        assert!(!detail.contains('\n'));
        assert!(stall.gitoodo_side());
        // On the wire: snake case, and left out when absent, so older records read the same.
        let json = serde_json::to_value(&stall).unwrap();
        assert_eq!(json["reason"], "delivery_refused");
        let plain = serde_json::to_value(Stall::new(StallCause::NoResult, None, 5)).unwrap();
        assert!(plain.get("reason").is_none() && plain.get("detail").is_none());
        let old: Stall =
            serde_json::from_str(r#"{"cause":"no_result","at":5,"transient":false}"#).unwrap();
        assert_eq!((old.reason, old.detail), (None, None));
        // Without a reason no line is kept; another cause takes neither.
        let none = Stall::new(StallCause::NoResult, None, 5).with_reason(None, Some("x"));
        assert_eq!(none.detail, None);
        for reason in [NoResultReason::StartFailed, NoResultReason::DeliveryRefused] {
            assert!(reason.gitoodo_side());
        }
        for reason in [
            NoResultReason::WaitKilled,
            NoResultReason::AskedInText,
            NoResultReason::NoChange,
            NoResultReason::Undelivered,
            NoResultReason::WaitLimit,
        ] {
            assert!(!reason.gitoodo_side());
            assert_eq!(
                serde_json::to_value(reason).unwrap().as_str(),
                Some(reason.as_str())
            );
        }
    }

    #[test]
    fn an_unrecorded_stall_dates_from_the_last_change_on_the_forge() {
        let now = 100 * 24 * 3600;
        let at = |updated| Stall::unrecorded(updated, now).at;
        assert_eq!(at(Some(now - 3600)), now - 3600);
        assert_eq!(at(None), now);
        assert_eq!(at(Some(0)), now);
        // A clock ahead of ours is no stall in the future.
        assert_eq!(at(Some(now + 60)), now);
        // Long ago: kept within the records' age, so it is not dropped before the attempt.
        assert_eq!(at(Some(1)), now - KEEP_SECS / 2);
        let stall = Stall::unrecorded(None, now);
        assert_eq!((stall.cause, stall.transient), (StallCause::Unknown, false));
        assert_eq!(serde_json::to_value(stall.cause).unwrap(), "unknown");
    }

    #[test]
    fn only_fixed_start_dialogs_and_released_leases_resolve_by_themselves() {
        let before = START_DIALOGS_FIXED - 1;
        let after = START_DIALOGS_FIXED;
        for cause in [StallCause::TrustPrompt, StallCause::LoginPrompt] {
            assert!(resolved(&Stall::new(cause, None, before), true));
            assert!(!resolved(&Stall::new(cause, None, after), false));
        }
        let refused = Stall::new(StallCause::LeaseRefused, None, after);
        assert!(resolved(&refused, false));
        assert!(!resolved(&refused, true));
        for cause in [
            StallCause::Hung,
            StallCause::NoResult,
            StallCause::ChecksFailing,
            StallCause::MergeFailed,
            StallCause::Conflict,
            StallCause::UpdateFailed,
            StallCause::BaseMoving,
            StallCause::ChecksMissing,
        ] {
            assert!(
                !resolved(&Stall::new(cause, None, before), false),
                "{cause:?}"
            );
        }
    }

    #[test]
    fn the_app_offers_a_retry_from_the_same_fix_time() {
        let app = include_str!("../../../src/views/questions/needsModel.ts");
        let at = time::OffsetDateTime::from_unix_timestamp(START_DIALOGS_FIXED)
            .unwrap()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap();
        assert!(
            app.contains(&format!("TRUST_PROMPT_FIXED = Date.parse(\"{at}\")")),
            "{at}"
        );
    }

    #[test]
    fn background_work_is_read_off_the_status_line_with_its_count() {
        // Status lines of turns that ended to wait for their own background work.
        for screen in [
            "⏺ Waiting for the hpbox rerun and the local full gate.\n\
             ✻ Churned for 43s · done 6:36 PM · 2 shells, 1 monitor still running\n❯",
            "⏺ Waiting for the Windows rebuild.\n4 shells still running\n❯ ",
            "1 monitor still running",
            "› Implement {feature}\n  ? for shortcuts · 1 background terminal running · /ps to view",
            "Working (2m 03s • esc to interrupt) · 3 background terminals running · /ps to view",
            "3 BACKGROUND TASKS STILL RUNNING",
        ] {
            assert!(background_work(screen), "{screen}");
        }
        // Prose and other screens are no background work.
        for screen in [
            "⏺ The build is still running. I'll wait for its notification.",
            "the shell is still running",
            "Waiting for background terminal",
            "no background terminals",
            "",
        ] {
            assert!(!background_work(screen), "{screen}");
        }
    }

    /// The screen a worker was nudged on although its shells still ran: the turn-end line and
    /// the footer in Claude Code's current wording, each on its own and with one shell.
    #[test]
    fn background_work_is_read_off_the_current_turn_end_line_and_footer() {
        for screen in [
            "⏺ The compile and test are still running in the background.\n\
             ✻ Baked for 7m 34s · done 9:54 PM · 2 shells still running\n\
             ────────\n❯ \n────────\n  ⏵⏵ bypass permissions on · 2 shells",
            "✻ Baked for 7m 34s · done 9:54 PM · 2 shells still running",
            "✻ Baked for 13s · done 9:45 PM · 1 shell still running",
            // Busy again (the turn-end line is gone), only the footer still counts them.
            "✳ Thundering… (esc to interrupt)\n────────\n❯ \n────────\n  \
             ⏵⏵ bypass permissions on · 2 shells",
            "  ⏵⏵ bypass permissions on · 1 shell",
            "  ⏵⏵ bypass permissions on · 1 shell · ↓ to manage",
            "  ⏵⏵ bypass permissions on · 2 shells, 1 monitor",
            "  ⏵⏵ accept edits on · 1 background task",
        ] {
            assert!(background_work(screen), "{screen}");
        }
        for screen in [
            "  ⏵⏵ bypass permissions on (shift+tab to cycle)",
            "  ⏵⏵ bypass permissions on · 2 files changed",
            "⏺ Run 2 shells in parallel · then merge",
            "✻ Baked for 7m 34s · done 9:54 PM",
            "· shells",
        ] {
            assert!(!background_work(screen), "{screen}");
        }
    }

    #[test]
    fn antigravity_and_claude_background_work_patterns() {
        // Real Antigravity footer (`task(s)`) and running status lines, plus Claude Code footer
        // variants with `(↓ to ...)` hints, `∙` separators, or trailing `running`.
        for screen in [
            "? for shortcutsauto · Gemini 4 Neon · high · 1 task(s) · /tasks",
            "? for shortcutsauto · Gemini 4 Neon · high · 3 task(s) · /tasks",
            "  ⏵⏵ bypass permissions on · 2 shell(s)",
            "  ⏵⏵ bypass permissions on · 1 monitor(s)",
            "1 task(s) still running",
            "● [10:05:12] ci-gates.sh running",
            "  ● [17:27:03] cd /repo && cargo fmt --all -- --check && cargo clippy ... running",
            "  ● [09:54:01] npm run typecheck · running",
            "● [10:05:12] Bash (running)",
            "● [10:05:12] ci-gates.sh running…",
            "  ⏵⏵ bypass permissions on (shift+tab to cycle) · 1 background task (↓ to view)",
            "  ⏵⏵ bypass permissions on · 2 background tasks (↓ to manage)",
            "  1 background task (↓ to view)",
            "  ⏵⏵ bypass permissions on · 2 shells running",
            "  ⏵⏵ bypass permissions on ∙ 1 background task",
            "1 background task running",
        ] {
            assert!(background_work(screen), "{screen}");
        }
        // Prose, completed lines, and zero counts must not match.
        for screen in [
            "? for shortcutsauto · Gemini 4 Neon · high · /tasks",
            "? for shortcutsauto · Gemini 4 Neon · high · 0 task(s) · /tasks",
            "⏺ I will check 1 task(s) in the queue.",
            "Notes · run 1 task(s) first",
            "Notes · 1 task(s) completed",
            "● [10:05:12] ci-gates.sh completed",
            "● [10:05:12] server is not running",
            "● [99:27:03] ci-gates.sh running",
            "● [10:05:12] long-running job finished",
            "● The build is still running",
            "[10:05:12] ci-gates.sh running",
            "  ⏵⏵ bypass permissions on · 2 tasks (optional)",
            "0 shells still running",
        ] {
            assert!(!background_work(screen), "{screen}");
        }
    }

    #[test]
    fn a_record_round_trips_and_replaces_the_one_before() {
        let dir = tempfile::tempdir().unwrap();
        record(
            dir.path(),
            "a/o/r#1",
            Stall::new(StallCause::ChecksFailing, Some(4), 100),
        )
        .unwrap();
        record(
            dir.path(),
            "a/o/r#1",
            Stall::new(StallCause::Hung, None, 200),
        )
        .unwrap();
        let stalls = load(dir.path());
        assert_eq!(stalls.len(), 1);
        let stall = &stalls["a/o/r#1"];
        assert_eq!(stall.cause, StallCause::Hung);
        assert!(!stall.transient);
        assert_eq!(stall.at, 200);
        // GitLab issue #1 and merge request !1 stay separate in stall.json.
        record(
            dir.path(),
            "gl/org/r!1",
            Stall::new(StallCause::Conflict, None, 250),
        )
        .unwrap();
        record(
            dir.path(),
            "gl/org/r#1",
            Stall::new(StallCause::Hung, None, 260),
        )
        .unwrap();
        let stalls = load(dir.path());
        assert_eq!(stalls["gl/org/r!1"].cause, StallCause::Conflict);
        assert_eq!(stalls["gl/org/r#1"].cause, StallCause::Hung);
    }

    #[test]
    fn only_a_held_worktree_and_a_busy_base_look_passing() {
        assert!(!StallCause::Hung.transient());
        assert!(StallCause::LeaseRefused.transient());
        assert!(!StallCause::ChecksFailing.transient());
        assert!(!StallCause::NoResult.transient());
        assert!(!StallCause::MergeFailed.transient());
        assert!(!StallCause::TrustPrompt.transient());
        assert!(!StallCause::LoginPrompt.transient());
        assert!(!StallCause::Conflict.transient());
        assert!(!StallCause::UpdateFailed.transient());
        assert!(StallCause::BaseMoving.transient());
        assert!(!StallCause::ChecksMissing.transient());
    }

    /// #2064: a missing check's record names the checks; a record without them (every other
    /// cause, older versions) leaves the field out and still loads.
    #[test]
    fn a_record_names_its_missing_checks_and_old_records_still_load() {
        let named =
            Stall::new(StallCause::ChecksMissing, None, 100).with_checks(vec!["gate/nas".into()]);
        let text = serde_json::to_string(&named).unwrap();
        assert_eq!(
            text,
            r#"{"cause":"checks_missing","at":100,"transient":false,"checks":["gate/nas"]}"#
        );
        assert_eq!(serde_json::from_str::<Stall>(&text).unwrap(), named);
        let plain = Stall::new(StallCause::Conflict, None, 100);
        let text = serde_json::to_string(&plain).unwrap();
        assert!(!text.contains("checks"), "{text}");
        assert_eq!(serde_json::from_str::<Stall>(&text).unwrap(), plain);
        let old: Stall =
            serde_json::from_str(r#"{"cause":"base_moving","at":7,"transient":true}"#).unwrap();
        assert!(old.checks.is_empty());
        assert_eq!(old, Stall::new(StallCause::BaseMoving, None, 7));
    }

    #[test]
    fn branch_causes_keep_their_wire_names() {
        for (cause, name) in [
            (StallCause::Conflict, "conflict"),
            (StallCause::UpdateFailed, "update_failed"),
            (StallCause::BaseMoving, "base_moving"),
            (StallCause::ChecksMissing, "checks_missing"),
        ] {
            assert_eq!(cause.as_str(), name);
            assert_eq!(
                serde_json::to_string(&cause).unwrap(),
                format!("\"{name}\"")
            );
        }
    }

    #[test]
    fn old_records_go_and_the_file_stays_bounded() {
        let mut stalls = Stalls::new();
        stalls.insert("old".into(), Stall::new(StallCause::Hung, None, 0));
        let stalls = with(
            stalls,
            "new",
            Stall::new(StallCause::Hung, None, KEEP_SECS + 10),
            KEEP_SECS + 10,
        );
        assert_eq!(stalls.keys().collect::<Vec<_>>(), ["new"]);
        let mut many = Stalls::new();
        for i in 0..(MAX_ENTRIES + 20) {
            let at = i64::try_from(i).unwrap();
            many.insert(format!("k{i}"), Stall::new(StallCause::Hung, None, at));
        }
        let last = i64::try_from(MAX_ENTRIES + 20).unwrap();
        let kept = with(many, "x", Stall::new(StallCause::Hung, None, last), last);
        assert_eq!(kept.len(), MAX_ENTRIES);
        assert!(kept.contains_key("x"));
    }

    #[test]
    fn a_prompt_at_the_end_of_the_screen_names_the_stall() {
        // As a transcript keeps it: the cursor moves took the spaces.
        let trust = "Accessingworkspace:\n/Users/x/worktrees/app/9\nQuicksafetycheck:Isthisaprojectyoucreatedoroneyoutrust?\n❯No,exit\nYes,Itrustthisfolder\nEntertoconfirm·Esctocancel\n";
        assert_eq!(blocking_prompt(trust), Some(StallCause::TrustPrompt));
        assert_eq!(
            blocking_prompt("Invalid API key · Please run /login"),
            Some(StallCause::LoginPrompt)
        );
        // Answered long ago: only the end of the screen counts.
        let answered = format!("{trust}{}", "working on it\n".repeat(400));
        assert_eq!(blocking_prompt(&answered), None);
        assert_eq!(blocking_prompt(""), None);
        // Claude Code's one-time bypass confirmation and Codex's sign-in screen, as their
        // current versions draw them (Claude Code 2.1, Codex 0.169).
        let bypass = "WARNING: Claude Code running in Bypass Permissions mode\n\
            By proceeding, you accept all responsibility\n❯ No, exit\nYes, I accept\n\
            Enter to confirm · Esc to cancel\n";
        assert_eq!(blocking_prompt(bypass), Some(StallCause::TrustPrompt));
        let codex = "Welcome to Codex, OpenAI's command-line coding agent\n\
            Choose how you want to use Codex.\n> 1. Sign in with ChatGPT\n\
            2. Sign in with Device Code\n3. Sign in another way\nPress enter to continue\n";
        assert_eq!(blocking_prompt(codex), Some(StallCause::LoginPrompt));
        // Codex whose ChatGPT sign-in ended, after a partial redraw that left only its API key
        // choice on the screen.
        let redrawn =
            "  Provide your own API key\n  Pay for what you use\n\nPress enter to continue\n";
        assert_eq!(blocking_prompt(redrawn), Some(StallCause::LoginPrompt));
        // First-run screens of a fresh machine (#2251): Antigravity's colour scheme and folder
        // trust (1.5), Claude Code's theme choice (2.1).
        let agy_theme = "Welcome to Antigravity CLI!\nChoose your color scheme:\n> dark\n\
            solarized dark\ntokyo night\n[Next]\n\u{2191}/\u{2193} Navigate \u{b7} enter Confirm\n";
        assert_eq!(blocking_prompt(agy_theme), Some(StallCause::TrustPrompt));
        let agy_trust = "Accessing workspace:\n/Users/x/worktrees/app/9\n\
            Do you trust the contents of this project?\n> Yes, I trust this folder\nNo, exit\n";
        assert_eq!(blocking_prompt(agy_trust), Some(StallCause::TrustPrompt));
        let claude_theme = "Let's get started.\nChoose the text style that looks best with your \
            terminal\nTo change this later, run /theme\n> 1. Auto (match terminal)\n2. Dark mode\n";
        assert_eq!(blocking_prompt(claude_theme), Some(StallCause::TrustPrompt));
        let agy_login = "Welcome to the Antigravity CLI. You are currently not signed in.\n\
            Select login method:\n> 1. Google OAuth\n2. Use a Google Cloud project\n";
        assert_eq!(blocking_prompt(agy_login), Some(StallCause::LoginPrompt));
        let raw = b"\x1b[2J\x1b[1;1HDo you trust the files in this folder?\r\n";
        assert_eq!(
            blocking_prompt(&plain_text(raw)),
            Some(StallCause::TrustPrompt)
        );
    }

    #[test]
    fn an_old_stall_is_read_from_the_logs_of_its_last_run() {
        let dir = tempfile::tempdir().unwrap();
        let line = |ts: &str, run: &str, issue: &str, event: &str, span: &str, ctx: &str| {
            format!(
                r#"{{"v":2,"ts":"{ts}","seq":1,"level":"warn","proc":"dispatcher","pid":1,"event":"{event}","run_id":"{run}","issue":"{issue}","span":{span},"ctx":{ctx}}}"#
            )
        };
        let text = [
            line(
                "2026-11-17T07:00:00Z",
                "r-aaaaaaaaaa",
                "a/o/r#1",
                "span.end",
                r#""checks.wait""#,
                r#"{"result":"error","error_kind":"checks_failed"}"#,
            ),
            line(
                "2026-11-17T07:48:24Z",
                "r-bbbbbbbbbb",
                "a/o/r#1",
                "span.end",
                r#""worker.run""#,
                r#"{"result":"timeout","error_kind":"stalled"}"#,
            ),
            line(
                "2026-11-17T08:00:00Z",
                "r-cccccccccc",
                "a/o/r#2",
                "span.end",
                r#""checks.wait""#,
                r#"{"result":"cancelled","error_kind":"needs_human"}"#,
            ),
            line(
                "2026-11-17T08:01:00Z",
                "r-cccccccccc",
                "a/o/r#2",
                "span.end",
                r#""merge""#,
                r#"{"result":"error","error_kind":"merge_failed"}"#,
            ),
            line(
                "2026-11-17T08:02:00Z",
                "r-dddddddddd",
                "a/o/r#3",
                "span.end",
                r#""checks.wait""#,
                r#"{"result":"error","error_kind":"checks_failed"}"#,
            ),
            line(
                "2026-11-17T08:03:00Z",
                "r-eeeeeeeeee",
                "a/o/r#9",
                "span.end",
                r#""merge""#,
                r#"{"result":"error"}"#,
            ),
        ]
        .join("\n");
        std::fs::write(dir.path().join("dispatcher.jsonl"), text).unwrap();
        let runs = dir.path().join("runs");
        std::fs::create_dir_all(&runs).unwrap();
        std::fs::write(
            runs.join("r-bbbbbbbbbb.log"),
            "Isthisaprojectyoucreatedoroneyoutrust?\nYes,Itrustthisfolder\n",
        )
        .unwrap();
        let keys = ["a/o/r#1", "a/o/r#2", "a/o/r#3", "a/o/r#4"]
            .map(str::to_owned)
            .into_iter()
            .collect();
        let stalls = infer(dir.path(), &keys);
        assert_eq!(stalls["a/o/r#1"].cause, StallCause::TrustPrompt);
        assert_eq!(stalls["a/o/r#1"].at, 1_794_901_704);
        assert_eq!(stalls["a/o/r#2"].cause, StallCause::MergeFailed);
        assert_eq!(stalls["a/o/r#3"].cause, StallCause::ChecksFailing);
        assert!(!stalls.contains_key("a/o/r#4"));
        assert!(!stalls.contains_key("a/o/r#9"));
    }

    #[test]
    fn a_missing_or_broken_file_knows_no_cause() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(dir.path()).is_empty());
        std::fs::write(path_in(dir.path()), "{broken").unwrap();
        assert!(load(dir.path()).is_empty());
    }
}
