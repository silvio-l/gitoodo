//! Read side of the run lines (#749): `gitoodo trace <issue|run_id>` prints the timeline of one
//! issue or run with its step durations, `gitoodo diagnose` summarises the last hours (steps with
//! p50/p95, wait reasons, errors by kind). Both only read the JSONL files of the log folder (and
//! lines a satellite sent), never write, and pass every printed text through
//! [`super::redact::clean_field`] once more.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::io::BufRead as _;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::redact::clean_field;
use super::run::{RUN_END, RUN_START, SPAN_END, SPAN_START, is_part, is_run_id, step_rank};

/// Event the dispatcher writes with a satellite's clock against its own.
pub const CLOCK_EVENT: &str = "satellite.clock";
/// Longest detail text printed per line.
const MAX_DETAIL: usize = 120;

/// One parsed log line, as far as the read side needs it.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Unix milliseconds of `ts` (after the clock correction of a satellite line).
    pub at: i64,
    pub seq: u64,
    pub pid: u64,
    pub proc: String,
    pub level: String,
    pub event: String,
    pub cid: Option<String>,
    pub run_id: Option<String>,
    pub issue: Option<String>,
    pub span: Option<String>,
    pub msg: Option<String>,
    pub ctx: Map<String, Value>,
    /// The satellite a line came from (`None` for this machine's files).
    pub remote: Option<String>,
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Unix milliseconds of an RFC 3339 time.
#[must_use]
pub fn parse_ts(ts: &str) -> Option<i64> {
    OffsetDateTime::parse(ts, &Rfc3339)
        .ok()
        .map(super::run::unix_ms)
}

impl Line {
    /// Parses one JSON line of schema 2 (`v` 1 lines of the app parse too); `None` for anything
    /// else.
    #[must_use]
    pub fn parse(raw: &str, remote: Option<&str>) -> Option<Self> {
        let value: Value = serde_json::from_str(raw.trim()).ok()?;
        let at = parse_ts(value.get("ts")?.as_str()?)?;
        Some(Self {
            at,
            seq: value.get("seq").and_then(Value::as_u64).unwrap_or(0),
            pid: value.get("pid").and_then(Value::as_u64).unwrap_or(0),
            proc: text(&value, "proc").unwrap_or_else(|| "app".to_owned()),
            level: text(&value, "level").unwrap_or_default(),
            event: text(&value, "event").unwrap_or_else(|| "log".to_owned()),
            cid: text(&value, "cid"),
            run_id: text(&value, "run_id"),
            issue: text(&value, "issue"),
            span: text(&value, "span"),
            msg: text(&value, "msg"),
            ctx: value
                .get("ctx")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default(),
            remote: remote.map(str::to_owned),
        })
    }

    #[must_use]
    pub fn ctx_str(&self, key: &str) -> Option<&str> {
        self.ctx.get(key).and_then(Value::as_str)
    }

    #[must_use]
    pub fn ctx_u64(&self, key: &str) -> Option<u64> {
        self.ctx.get(key).and_then(Value::as_u64)
    }

    /// `result` of a span end (`ok`, `error`, `cancelled`, `timeout`).
    #[must_use]
    pub fn result(&self) -> Option<&str> {
        self.ctx_str("result")
    }

    /// Who wrote the line: `dispatcher`, or `satellite@mac-mini` for a remote one.
    #[must_use]
    pub fn origin(&self) -> String {
        match &self.remote {
            Some(host) => format!("{}@{host}", self.proc),
            None => self.proc.clone(),
        }
    }

    fn is_wait(&self) -> bool {
        self.event.ends_with("wait") || self.event.contains("wait_") || self.event.contains(".wait")
    }
}

/// Log files of `dir`: the current and rotated JSONL files of every process (`<proc>.jsonl`,
/// `<proc>-<pid>.jsonl`, `.1` ... ) and the app's `gitoodo.log`; never `.lock` or stderr files.
#[must_use]
pub fn log_files(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_file()))
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let base = name
                .rsplit_once('.')
                .filter(|(_, tail)| !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()))
                .map_or(name.as_str(), |(base, _)| base);
            base.ends_with(".jsonl") || base == super::LOG_FILE_NAME
        })
        .collect();
    files.sort();
    files
}

/// Reads the lines of `files` that `keep` accepts. Unreadable files and lines are skipped.
pub fn read_files(files: &[PathBuf], mut keep: impl FnMut(&Line) -> bool) -> Vec<Line> {
    let mut out = Vec::new();
    for file in files {
        let Ok(handle) = std::fs::File::open(file) else {
            continue;
        };
        for raw in std::io::BufReader::new(handle).lines() {
            let Ok(raw) = raw else {
                break;
            };
            if let Some(line) = Line::parse(&raw, None)
                && keep(&line)
            {
                out.push(line);
            }
        }
    }
    out
}

/// The raw lines of `dir`'s logs that belong to `run_id` or the issue `issue` (a satellite
/// answering `gitoodo trace` of the main host), oldest first; at most `max_lines` lines and
/// `max_bytes` bytes, the newest kept. `true` when older lines were left out.
#[must_use]
pub fn matching_lines(
    dir: &Path,
    run_id: Option<&str>,
    issue: Option<&str>,
    max_lines: usize,
    max_bytes: usize,
) -> (Vec<String>, bool) {
    let issue = issue.map(|i| Query::Issue(i.to_owned()));
    let mut found: Vec<(i64, u64, String)> = Vec::new();
    for file in log_files(dir) {
        let Ok(handle) = std::fs::File::open(&file) else {
            continue;
        };
        for raw in std::io::BufReader::new(handle).lines() {
            let Ok(raw) = raw else {
                break;
            };
            let Some(line) = Line::parse(&raw, None) else {
                continue;
            };
            let wanted = (run_id.is_some() && line.run_id.as_deref() == run_id)
                || issue
                    .as_ref()
                    .zip(line.issue.as_deref())
                    .is_some_and(|(q, key)| q.matches_issue(key));
            if wanted {
                found.push((line.at, line.seq, raw));
            }
        }
    }
    found.sort_by_key(|(at, seq, _)| (*at, *seq));
    let mut kept = Vec::new();
    let mut bytes = 0usize;
    for (_, _, raw) in found.iter().rev() {
        if kept.len() >= max_lines || bytes + raw.len() > max_bytes {
            break;
        }
        bytes += raw.len();
        kept.push(raw.clone());
    }
    let truncated = kept.len() < found.len();
    kept.reverse();
    (kept, truncated)
}

/// What `gitoodo trace` looks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Query {
    /// One run: `r-` and 10 base32 characters.
    Run(String),
    /// One issue: `<account>/<owner>/<repo>#<n>`, or a shorter tail of it (`owner/repo#n`,
    /// `repo#n`).
    Issue(String),
}

impl Query {
    /// # Errors
    /// Neither a run ID nor an issue reference.
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if is_run_id(text) {
            return Ok(Self::Run(text.to_owned()));
        }
        match text.rsplit_once('#') {
            Some((repo, number))
                if !repo.is_empty()
                    && !number.is_empty()
                    && number.bytes().all(|b| b.is_ascii_digit()) =>
            {
                Ok(Self::Issue(text.to_owned()))
            }
            _ => Err(format!(
                "{text} is neither a run ID (r-...) nor an issue (owner/repo#n)"
            )),
        }
    }

    /// Whether the issue key `key` is the issue asked for (a whole-segment tail match).
    #[must_use]
    pub fn matches_issue(&self, key: &str) -> bool {
        match self {
            Self::Run(_) => false,
            Self::Issue(wanted) => {
                key == wanted
                    || key
                        .strip_suffix(wanted.as_str())
                        .is_some_and(|head| head.ends_with('/'))
            }
        }
    }
}

/// The lines of `files` a trace of `query` needs, in two passes so a long log is never held
/// whole: the first finds the runs (and the classifier `cid`s of their `run.start`), the second
/// keeps their lines, the issue's own lines, the linked classifier lines and the clock lines.
#[must_use]
pub fn gather(files: &[PathBuf], query: &Query) -> Vec<Line> {
    let mut runs: BTreeSet<String> = BTreeSet::new();
    if let Query::Run(id) = query {
        runs.insert(id.clone());
    }
    let mut cids: BTreeSet<String> = BTreeSet::new();
    let _ = read_files(files, |l| {
        let mine = l.issue.as_deref().is_some_and(|k| query.matches_issue(k))
            || l.run_id.as_ref().is_some_and(|r| runs.contains(r));
        if mine {
            if let Some(run) = &l.run_id {
                runs.insert(run.clone());
            }
            if l.event == RUN_START
                && let Some(cid) = &l.cid
            {
                cids.insert(cid.clone());
            }
        }
        false
    });
    read_files(files, |l| {
        l.event == CLOCK_EVENT
            || l.run_id.as_ref().is_some_and(|r| runs.contains(r))
            || l.issue.as_deref().is_some_and(|k| query.matches_issue(k))
            || l.cid.as_ref().is_some_and(|c| cids.contains(c))
    })
}

/// Satellite clock offsets the dispatcher measured (`satellite.clock`): host -> milliseconds the
/// satellite is ahead. The latest measurement per host wins.
#[must_use]
pub fn clock_skews(lines: &[Line]) -> HashMap<String, i64> {
    let mut latest: HashMap<String, (i64, i64)> = HashMap::new();
    for line in lines.iter().filter(|l| l.event == CLOCK_EVENT) {
        let (Some(host), Some(skew)) = (
            line.ctx_str("host"),
            line.ctx.get("skew_ms").and_then(Value::as_i64),
        ) else {
            continue;
        };
        let entry = latest.entry(host.to_owned()).or_insert((i64::MIN, 0));
        if line.at >= entry.0 {
            *entry = (line.at, skew);
        }
    }
    latest
        .into_iter()
        .map(|(host, (_, skew))| (host, skew))
        .collect()
}

/// Moves the remote lines onto this machine's clock.
pub fn correct_clocks(lines: &mut [Line], skews: &HashMap<String, i64>) {
    for line in lines {
        if let Some(skew) = line.remote.as_ref().and_then(|h| skews.get(h)) {
            line.at -= skew;
        }
    }
}

/// The lines of `query` among `lines`: every line of the run (or issue), and the classifier's
/// decision linked through the `cid` of a `run.start`. Ordered by time, then process, then `seq`.
#[must_use]
pub fn select(lines: Vec<Line>, query: &Query) -> Vec<Line> {
    let runs: BTreeSet<String> = match query {
        Query::Run(id) => BTreeSet::from([id.clone()]),
        Query::Issue(_) => lines
            .iter()
            .filter(|l| l.issue.as_deref().is_some_and(|k| query.matches_issue(k)))
            .filter_map(|l| l.run_id.clone())
            .collect(),
    };
    let cids: BTreeSet<String> = lines
        .iter()
        .filter(|l| l.event == RUN_START && l.run_id.as_ref().is_some_and(|r| runs.contains(r)))
        .filter_map(|l| l.cid.clone())
        .collect();
    let mut picked: Vec<Line> = lines
        .into_iter()
        .filter(|l| {
            l.run_id.as_ref().is_some_and(|r| runs.contains(r))
                || l.issue.as_deref().is_some_and(|k| query.matches_issue(k))
                || l.cid.as_ref().is_some_and(|c| cids.contains(c))
        })
        .collect();
    picked.sort_by(|a, b| (a.at, &a.proc, a.pid, a.seq).cmp(&(b.at, &b.proc, b.pid, b.seq)));
    picked
}

/// `1.2 s`, `350 ms`, `4m05s`, `2h03m`.
#[must_use]
pub fn human_ms(ms: u64) -> String {
    match ms {
        0..1_000 => format!("{ms} ms"),
        1_000..60_000 => format!("{:.1} s", ms as f64 / 1000.0),
        60_000..3_600_000 => format!("{}m{:02}s", ms / 60_000, (ms % 60_000) / 1000),
        _ => format!("{}h{:02}m", ms / 3_600_000, (ms % 3_600_000) / 60_000),
    }
}

fn clock(at: i64) -> String {
    let full = super::run::rfc3339_ms(at);
    full.get(11..23).map_or(full.clone(), str::to_owned)
}

fn short(text: &str) -> String {
    let clean = clean_field(text);
    if clean.chars().count() <= MAX_DETAIL {
        clean
    } else {
        let mut cut: String = clean.chars().take(MAX_DETAIL - 1).collect();
        cut.push('…');
        cut
    }
}

/// The detail column of a line: reason, failure kind, error or message.
fn detail(line: &Line) -> String {
    let mut parts = Vec::new();
    if let Some(cid) = &line.cid {
        parts.push(format!("cid={}", short(cid)));
    }
    for key in [
        "host",
        "reason",
        "error_kind",
        "outcome",
        "code",
        "result",
        "since",
    ] {
        if (line.event == SPAN_END || line.event == RUN_END) && key == "result" {
            continue;
        }
        match line.ctx.get(key) {
            Some(Value::String(s)) if !s.is_empty() => parts.push(format!("{key}={}", short(s))),
            Some(Value::Number(n)) => parts.push(format!("{key}={n}")),
            _ => {}
        }
    }
    if let Some(ms) = line.ctx_u64("waited_ms") {
        parts.push(format!("waited {}", human_ms(ms)));
    }
    if let Some(error) = line.ctx_str("error") {
        parts.push(short(error));
    } else if parts.is_empty()
        && let Some(msg) = &line.msg
    {
        parts.push(short(msg));
    }
    parts.join("  ")
}

/// The timeline of `lines` (already [`select`]ed) as text: one row per line with the time, the
/// offset from the first line, the process, the step and its result and duration, and a summary
/// per run with the steps in their usual order.
#[must_use]
pub fn render_trace(query: &Query, lines: &[Line]) -> String {
    let mut out = String::new();
    let wanted = match query {
        Query::Run(id) => id.clone(),
        Query::Issue(issue) => issue.clone(),
    };
    if lines.is_empty() {
        let _ = writeln!(out, "no log lines for {wanted}");
        return out;
    }
    let first = lines[0].at;
    let runs: Vec<String> = {
        let mut seen = Vec::new();
        for id in lines.iter().filter_map(|l| l.run_id.clone()) {
            if !seen.contains(&id) {
                seen.push(id);
            }
        }
        seen
    };
    let issue = lines
        .iter()
        .find_map(|l| l.issue.clone())
        .unwrap_or_default();
    let _ = writeln!(
        out,
        "trace {}  issue {}  runs {}  from {}",
        clean_field(&wanted),
        clean_field(&issue),
        if runs.is_empty() {
            "-".to_owned()
        } else {
            runs.join(", ")
        },
        super::run::rfc3339_ms(first)
    );
    let _ = writeln!(
        out,
        "{:<12}  {:>7}  {:<16}  {:<12}  {:<22}  {:<9}  {:>7}  detail",
        "time", "+", "process", "run", "event / step", "result", "took"
    );
    for line in lines {
        let what = match (&line.span, line.event.as_str()) {
            (Some(span), SPAN_END) => span.clone(),
            (Some(span), SPAN_START) => format!("{span} …"),
            _ => line.event.clone(),
        };
        let (result, took) = if line.event == SPAN_END || line.event == RUN_END {
            (
                line.result().unwrap_or_default().to_owned(),
                line.ctx_u64("duration_ms")
                    .map(human_ms)
                    .unwrap_or_default(),
            )
        } else {
            (String::new(), String::new())
        };
        let offset = line.at.saturating_sub(first);
        let row = format!(
            "{:<12}  {:>7}  {:<16}  {:<12}  {:<22}  {:<9}  {:>7}  {}",
            clock(line.at),
            format!("+{}", human_ms(u64::try_from(offset).unwrap_or(0))),
            short(&line.origin()),
            line.run_id.as_deref().map_or_else(|| "-".to_owned(), short),
            short(&what),
            short(&result),
            took,
            detail(line)
        );
        let _ = writeln!(out, "{}", row.trim_end());
    }
    for run in &runs {
        out.push_str(&run_summary(run, lines));
    }
    out
}

fn run_summary(run: &str, lines: &[Line]) -> String {
    let mut out = String::new();
    let ends: Vec<&Line> = lines
        .iter()
        .filter(|l| l.run_id.as_deref() == Some(run) && l.event == SPAN_END)
        .collect();
    let started = lines
        .iter()
        .find(|l| l.run_id.as_deref() == Some(run) && l.event == RUN_START);
    let finished = lines
        .iter()
        .rev()
        .find(|l| l.run_id.as_deref() == Some(run) && l.event == RUN_END);
    let _ = writeln!(out, "\nrun {run}");
    // One row per step and place: a satellite's own part of a step (`worker.spawn @mini`) is
    // shown apart, it is contained in the dispatcher's span of the same name.
    let mut keys: Vec<(&str, Option<&str>)> = Vec::new();
    for line in &ends {
        if let Some(span) = line.span.as_deref() {
            let key = (span, line.remote.as_deref());
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    keys.sort_by_key(|(span, remote)| (step_rank(span), remote.is_some()));
    let mut longest: Option<(String, u64)> = None;
    for (span, remote) in keys {
        let name = match remote {
            Some(host) => format!("{span} @{host}"),
            None => span.to_owned(),
        };
        let mine: Vec<&&Line> = ends
            .iter()
            .filter(|l| l.span.as_deref() == Some(span) && l.remote.as_deref() == remote)
            .collect();
        let total: u64 = mine.iter().filter_map(|l| l.ctx_u64("duration_ms")).sum();
        let results: Vec<&str> = mine.iter().filter_map(|l| l.result()).collect();
        let last = results.last().copied().unwrap_or("-");
        let times = if mine.len() > 1 {
            format!(" ({}x)", mine.len())
        } else {
            String::new()
        };
        let kinds: BTreeSet<&str> = mine
            .iter()
            .filter_map(|l| l.ctx_str("error_kind"))
            .collect();
        let kinds = if kinds.is_empty() {
            String::new()
        } else {
            format!("  {}", kinds.into_iter().collect::<Vec<_>>().join(", "))
        };
        let _ = writeln!(
            out,
            "  {:<22} {:>7}  {last}{times}{kinds}",
            short(&name),
            human_ms(total)
        );
        // A part lies inside its step: the step is the longer one.
        if remote.is_none() && !is_part(span) && longest.as_ref().is_none_or(|(_, ms)| total > *ms)
        {
            longest = Some((name, total));
        }
    }
    let open: BTreeSet<&str> = lines
        .iter()
        .filter(|l| l.run_id.as_deref() == Some(run) && l.event == SPAN_START)
        .filter_map(|l| l.span.as_deref())
        .filter(|span| !ends.iter().any(|e| e.span.as_deref() == Some(*span)))
        .collect();
    for span in open {
        let _ = writeln!(out, "  {:<22} {:>7}  still open", short(span), "…");
    }
    match (started, finished) {
        (_, Some(end)) => {
            let _ = writeln!(
                out,
                "  total {}  result {}",
                end.ctx_u64("duration_ms").map(human_ms).unwrap_or_default(),
                clean_field(end.result().unwrap_or("-"))
            );
        }
        (Some(start), None) => {
            let _ = writeln!(out, "  running since {}", super::run::rfc3339_ms(start.at));
        }
        (None, None) => {}
    }
    if let Some((name, ms)) = longest.filter(|(_, ms)| *ms > 0) {
        let _ = writeln!(out, "  longest step: {name} ({})", human_ms(ms));
    }
    out
}

/// Nearest-rank percentile of sorted `values` (`p` in 0..=100).
#[must_use]
pub fn percentile(sorted: &[u64], p: u32) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let rank = (u64::from(p) * sorted.len() as u64).div_ceil(100).max(1);
    sorted[usize::try_from(rank - 1).unwrap_or(0).min(sorted.len() - 1)]
}

/// Numbers of one step in the diagnosis.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StepStats {
    pub count: u64,
    pub ok: u64,
    pub error: u64,
    pub cancelled: u64,
    pub timeout: u64,
    pub p50_ms: u64,
    pub p95_ms: u64,
    pub max_ms: u64,
}

/// What `gitoodo diagnose` reports.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Diagnosis {
    pub since: i64,
    pub until: i64,
    pub lines: u64,
    pub runs_started: u64,
    /// Ended runs by result.
    pub runs_ended: BTreeMap<String, u64>,
    pub steps: BTreeMap<String, StepStats>,
    /// `(event, reason)` -> count, most frequent first.
    pub waits: Vec<((String, String), u64)>,
    /// `(where, kind)` -> count, most frequent first: span failures by `error_kind`, other
    /// warnings and errors by event.
    pub errors: Vec<((String, String), u64)>,
    /// What each process (`proc`) last did: start, stop, error.
    pub services: BTreeMap<String, ServiceSeen>,
    /// Durations of the classifier's polls (`classifier.cycle`).
    pub cycles: StepStats,
    /// Forge requests of the classifier and the dispatcher together.
    pub forge: ForgeTotals,
    /// Question flow (`question.*`, #749): count per event without the prefix.
    pub questions: BTreeMap<String, u64>,
    /// Issues whose last question line in the period is not "applied": the issue, its last
    /// step, the detail (reason, category) and when.
    pub questions_open: Vec<(String, String, String, i64)>,
    /// Per machine, its last `dispatch.host_rejected` in the period: why it had free slots but
    /// took no worker while work was ready.
    pub hosts_rejected: BTreeMap<String, HostRejected>,
}

/// The last time a machine had free slots but took no worker (`dispatch.host_rejected`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostRejected {
    /// When it began or last changed.
    pub at: i64,
    pub reason: String,
    /// What held back each agent that may start there.
    pub detail: String,
    /// When it ended (`dispatch.host_rejected_end`); `None` while it still holds.
    pub ended: Option<i64>,
    /// How often it began or changed in the period.
    pub times: u64,
}

/// The last start, stop and error of one process in the diagnosed period.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServiceSeen {
    /// Time and version of the last `service.started`.
    pub started: Option<(i64, String)>,
    /// Time and event of the last `service.stopped` / `service.fatal`.
    pub stopped: Option<(i64, String)>,
    /// Time, event and redacted text of the last warning or error.
    pub last_error: Option<(i64, String, String)>,
    pub errors: u64,
    pub panics: u64,
}

/// Sums of the `forge_*` fields of `classifier.cycle` and `dispatch.forge_summary`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ForgeTotals {
    pub requests: u64,
    pub failures: u64,
    pub rate_limited: u64,
    pub retry_wait_ms: u64,
    /// Highest p95 latency of one cycle or summary.
    pub worst_p95_ms: u64,
}

/// Classifier poll line.
pub const CYCLE_EVENT: &str = "classifier.cycle";
/// The dispatcher's periodic forge numbers.
pub const FORGE_SUMMARY_EVENT: &str = "dispatch.forge_summary";

fn note_service(d: &mut Diagnosis, line: &Line) {
    let seen = d.services.entry(clean_field(&line.proc)).or_default();
    match line.event.as_str() {
        "service.started" => {
            let version = line.ctx_str("version").unwrap_or("?");
            seen.started = Some((line.at, clean_field(version)));
        }
        "service.stopped" | "service.fatal" => {
            seen.stopped = Some((line.at, clean_field(&line.event)));
        }
        "panic" => seen.panics += 1,
        _ => {}
    }
    if line.level == "warn" || line.level == "error" {
        seen.errors += 1;
        let text = line
            .ctx_str("error")
            .or(line.msg.as_deref())
            .unwrap_or_default();
        seen.last_error = Some((line.at, clean_field(&line.event), clean_field(text)));
    }
}

fn note_forge(d: &mut Diagnosis, line: &Line, cycles: &mut Vec<u64>) {
    if line.event == CYCLE_EVENT
        && let Some(ms) = line.ctx_u64("duration_ms")
    {
        cycles.push(ms);
    }
    if line.event == CYCLE_EVENT || line.event == FORGE_SUMMARY_EVENT {
        let n = |key| line.ctx_u64(key).unwrap_or(0);
        let f = &mut d.forge;
        f.requests += n("forge_requests");
        f.failures += n("forge_failures");
        f.rate_limited += n("forge_rate_limited");
        f.retry_wait_ms += n("forge_retry_wait_ms");
        f.worst_p95_ms = f.worst_p95_ms.max(n("forge_p95_ms"));
    }
}

/// Counts a `question.*` line and keeps the issue's latest step.
fn note_question(
    d: &mut Diagnosis,
    last: &mut BTreeMap<String, (String, String, i64)>,
    line: &Line,
) {
    let Some(step) = line.event.strip_prefix("question.") else {
        return;
    };
    let step = clean_field(step);
    *d.questions.entry(step.clone()).or_default() += 1;
    if let Some(issue) = &line.issue {
        let detail = ["reason", "category", "outcome", "verdict", "via"]
            .iter()
            .find_map(|key| line.ctx_str(key))
            .map(clean_field)
            .unwrap_or_default();
        last.insert(clean_field(issue), (step, detail, line.at));
    }
}

/// Keeps each machine's latest `dispatch.host_rejected` and whether it ended since.
fn note_host_rejected(d: &mut Diagnosis, line: &Line) {
    let Some(host) = line.ctx_str("host").map(clean_field) else {
        return;
    };
    match line.event.as_str() {
        "dispatch.host_rejected" => {
            let entry = d.hosts_rejected.entry(host).or_default();
            entry.at = line.at;
            entry.reason = clean_field(line.ctx_str("reason").unwrap_or("unknown"));
            entry.detail = line.ctx_str("detail").map(clean_field).unwrap_or_default();
            entry.ended = None;
            entry.times += 1;
        }
        "dispatch.host_rejected_end" => {
            if let Some(entry) = d.hosts_rejected.get_mut(&host) {
                entry.ended = Some(line.at);
            }
        }
        _ => {}
    }
}

/// Summary of `lines` between `since` and `until` (unix milliseconds).
#[must_use]
pub fn diagnose(lines: &[Line], since: i64, until: i64) -> Diagnosis {
    let mut d = Diagnosis {
        since,
        until,
        ..Diagnosis::default()
    };
    let mut durations: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    let mut waits: BTreeMap<(String, String), u64> = BTreeMap::new();
    let mut errors: BTreeMap<(String, String), u64> = BTreeMap::new();
    let mut cycles = Vec::new();
    let mut question_last: BTreeMap<String, (String, String, i64)> = BTreeMap::new();
    for line in lines.iter().filter(|l| l.at >= since && l.at <= until) {
        d.lines += 1;
        if line.remote.is_none() {
            note_service(&mut d, line);
        }
        note_forge(&mut d, line, &mut cycles);
        note_question(&mut d, &mut question_last, line);
        note_host_rejected(&mut d, line);
        match line.event.as_str() {
            RUN_START => d.runs_started += 1,
            RUN_END => {
                *d.runs_ended
                    .entry(clean_field(line.result().unwrap_or("unknown")))
                    .or_default() += 1;
            }
            SPAN_END => {
                let span = clean_field(line.span.as_deref().unwrap_or("?"));
                let stats = d.steps.entry(span.clone()).or_default();
                stats.count += 1;
                match line.result() {
                    Some("ok") => stats.ok += 1,
                    Some("cancelled") => stats.cancelled += 1,
                    Some("timeout") => stats.timeout += 1,
                    _ => stats.error += 1,
                }
                if let Some(ms) = line.ctx_u64("duration_ms") {
                    durations.entry(span.clone()).or_default().push(ms);
                }
                if line.result() != Some("ok") {
                    let kind = line.ctx_str("error_kind").unwrap_or("unknown");
                    *errors.entry((span, clean_field(kind))).or_default() += 1;
                }
                // A span that is a wait counts its reason too (`queue.wait`, `checks.wait`).
                if let (Some(span), Some(reason)) = (&line.span, line.ctx_str("reason"))
                    && span.ends_with("wait")
                {
                    *waits
                        .entry((clean_field(span), clean_field(reason)))
                        .or_default() += 1;
                }
                continue;
            }
            _ => {}
        }
        if line.is_wait()
            && line.event != SPAN_START
            && let Some(reason) = line.ctx_str("reason")
        {
            *waits
                .entry((clean_field(&line.event), clean_field(reason)))
                .or_default() += 1;
        }
        if line.level == "warn" || line.level == "error" {
            let kind = line
                .ctx_str("error_kind")
                .or_else(|| line.ctx_str("category"))
                .unwrap_or(&line.level);
            *errors
                .entry((clean_field(&line.event), clean_field(kind)))
                .or_default() += 1;
        }
    }
    for (span, mut values) in durations {
        values.sort_unstable();
        if let Some(stats) = d.steps.get_mut(&span) {
            stats.p50_ms = percentile(&values, 50);
            stats.p95_ms = percentile(&values, 95);
            stats.max_ms = values.last().copied().unwrap_or(0);
        }
    }
    let ranked = |map: BTreeMap<(String, String), u64>| {
        let mut list: Vec<_> = map.into_iter().collect();
        list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        list
    };
    d.waits = ranked(waits);
    d.errors = ranked(errors);
    let mut open: Vec<(String, String, String, i64)> = question_last
        .into_iter()
        .filter(|(_, (step, _, _))| step != "answer_applied")
        .map(|(issue, (step, detail, at))| (issue, step, detail, at))
        .collect();
    open.sort_by(|a, b| b.3.cmp(&a.3).then_with(|| a.0.cmp(&b.0)));
    d.questions_open = open;
    cycles.sort_unstable();
    d.cycles = StepStats {
        count: cycles.len() as u64,
        ok: cycles.len() as u64,
        p50_ms: percentile(&cycles, 50),
        p95_ms: percentile(&cycles, 95),
        max_ms: cycles.last().copied().unwrap_or(0),
        ..StepStats::default()
    };
    d
}

/// Most rows per ranked list.
const TOP: usize = 10;

/// The diagnosis as text; `usage` is the log folder against its budget, when known.
#[must_use]
pub fn render_diagnosis(d: &Diagnosis, usage: Option<super::budget::Usage>) -> String {
    let mut out = String::new();
    let hours = (d.until - d.since) / 3_600_000;
    let _ = writeln!(
        out,
        "diagnose: last {hours} h ({} to {}), {} lines",
        super::run::rfc3339_ms(d.since),
        super::run::rfc3339_ms(d.until),
        d.lines
    );
    if let Some(usage) = usage {
        let mib = |bytes: u64| bytes as f64 / (1024.0 * 1024.0);
        let _ = writeln!(
            out,
            "log folder: {:.1} MiB of {:.0} MiB in {} files",
            mib(usage.total_bytes),
            mib(usage.budget_bytes),
            usage.files
        );
    }
    let ended: Vec<String> = d
        .runs_ended
        .iter()
        .map(|(result, n)| format!("{result} {n}"))
        .collect();
    let _ = writeln!(
        out,
        "runs: {} started, ended: {}",
        d.runs_started,
        if ended.is_empty() {
            "none".to_owned()
        } else {
            ended.join(", ")
        }
    );
    let _ = writeln!(out, "\nsteps");
    if d.steps.is_empty() {
        let _ = writeln!(out, "  no timed steps in this period");
    } else {
        let _ = writeln!(
            out,
            "  {:<16} {:>6} {:>6} {:>6} {:>6} {:>6}  {:>9} {:>9} {:>9}",
            "step", "count", "ok", "error", "cancel", "tmout", "p50", "p95", "max"
        );
        let mut names: Vec<&String> = d.steps.keys().collect();
        names.sort_by_key(|n| step_rank(n));
        for name in names {
            let s = &d.steps[name];
            let _ = writeln!(
                out,
                "  {name:<16} {:>6} {:>6} {:>6} {:>6} {:>6}  {:>9} {:>9} {:>9}",
                s.count,
                s.ok,
                s.error,
                s.cancelled,
                s.timeout,
                human_ms(s.p50_ms),
                human_ms(s.p95_ms),
                human_ms(s.max_ms)
            );
        }
        if let Some((name, s)) = d
            .steps
            .iter()
            .filter(|(name, _)| name.as_str() != "worker.run")
            .max_by_key(|(_, s)| s.p95_ms)
            .filter(|(_, s)| s.p95_ms > 0)
        {
            let _ = writeln!(
                out,
                "  slowest step besides the worker: {name} (p95 {})",
                human_ms(s.p95_ms)
            );
        }
    }
    let _ = writeln!(out, "\ntop wait reasons");
    if d.waits.is_empty() {
        let _ = writeln!(out, "  none");
    }
    for ((event, reason), n) in d.waits.iter().take(TOP) {
        let _ = writeln!(out, "  {n:>6}  {event:<26} {reason}");
    }
    let _ = writeln!(out, "\nerrors by kind");
    if d.errors.is_empty() {
        let _ = writeln!(out, "  none");
    }
    for ((place, kind), n) in d.errors.iter().take(TOP) {
        let _ = writeln!(out, "  {n:>6}  {place:<26} {kind}");
    }
    render_hosts_rejected(&mut out, d);
    render_polls(&mut out, d);
    render_questions(&mut out, d);
    out
}

/// Per machine: why it had free slots but took no worker while work was ready (the latest
/// reason in the period, logged once per change), and whether that still holds.
fn render_hosts_rejected(out: &mut String, d: &Diagnosis) {
    let _ = writeln!(out, "\nmachines with free slots that took no worker");
    if d.hosts_rejected.is_empty() {
        let _ = writeln!(out, "  none");
    }
    for (host, r) in &d.hosts_rejected {
        let state = match r.ended {
            Some(ended) => format!("until {}", super::run::rfc3339_ms(ended)),
            None => "still".to_owned(),
        };
        let _ = writeln!(
            out,
            "  {host:<16} {:<14} since {} ({state}, {}x)",
            r.reason,
            super::run::rfc3339_ms(r.at),
            r.times
        );
        if !r.detail.is_empty() {
            let _ = writeln!(out, "    {}", r.detail);
        }
    }
}

/// Steps of the question flow in their order, for the counts line.
const QUESTION_STEPS: [&str; 8] = [
    "posted",
    "post_failed",
    "answer_posted",
    "answer_failed",
    "comment_posted",
    "answer_seen",
    "answer_applied",
    "answer_pending",
];

fn render_questions(out: &mut String, d: &Diagnosis) {
    let _ = writeln!(
        out,
        "
questions"
    );
    if d.questions.is_empty() {
        let _ = writeln!(out, "  no question lines in this period");
        return;
    }
    let mut names: Vec<&String> = d.questions.keys().collect();
    names.sort_by_key(|n| {
        QUESTION_STEPS
            .iter()
            .position(|s| s == n)
            .unwrap_or(QUESTION_STEPS.len())
    });
    let counts: Vec<String> = names
        .iter()
        .map(|n| format!("{n} {}", d.questions[*n]))
        .collect();
    let _ = writeln!(out, "  {}", counts.join(", "));
    if d.questions_open.is_empty() {
        return;
    }
    let _ = writeln!(
        out,
        "  not acted on yet (last step per issue, newest first)"
    );
    for (issue, step, detail, at) in d.questions_open.iter().take(TOP) {
        let _ = writeln!(
            out,
            "  {}  {issue:<32} {step:<15} {detail}",
            super::run::rfc3339_ms(*at)
        );
    }
}

fn render_polls(out: &mut String, d: &Diagnosis) {
    let _ = writeln!(out, "\nclassifier polls and forge requests");
    if d.cycles.count == 0 {
        let _ = writeln!(out, "  no timed polls in this period");
    } else {
        let _ = writeln!(
            out,
            "  polls {}: p50 {}, p95 {}, max {}",
            d.cycles.count,
            human_ms(d.cycles.p50_ms),
            human_ms(d.cycles.p95_ms),
            human_ms(d.cycles.max_ms)
        );
    }
    let f = &d.forge;
    let _ = writeln!(
        out,
        "  forge requests {}: {} failed, {} rate-limited, {} waited before repeats, worst p95 {}",
        f.requests,
        f.failures,
        f.rate_limited,
        human_ms(f.retry_wait_ms),
        human_ms(f.worst_p95_ms)
    );
}

/// The services section of `gitoodo diagnose`: per process whether it runs now (`running`
/// tells it, from the log writer lock), its last start, stop and error in the period.
#[must_use]
pub fn render_services(d: &Diagnosis, running: &dyn Fn(&str) -> bool) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "\nservices");
    let mut procs: BTreeSet<&str> = ["classifier", "dispatcher", "satellite"].into();
    procs.extend(d.services.keys().map(String::as_str));
    for proc in procs {
        let seen = d.services.get(proc).cloned().unwrap_or_default();
        let state = if running(proc) {
            "running"
        } else {
            "not running"
        };
        let started = seen.started.as_ref().map_or_else(
            || "no start in this period".to_owned(),
            |(at, version)| {
                format!(
                    "started {} (version {version})",
                    super::run::rfc3339_ms(*at)
                )
            },
        );
        let _ = writeln!(out, "  {proc:<11} {state}; {started}");
        if let Some((at, event)) = &seen.stopped {
            let _ = writeln!(
                out,
                "  {:<11} last end {event} at {}",
                "",
                super::run::rfc3339_ms(*at)
            );
        }
        if seen.panics > 0 {
            let _ = writeln!(out, "  {:<11} panics: {}", "", seen.panics);
        }
        if let Some((at, event, text)) = &seen.last_error {
            let text: String = text.chars().take(MAX_DETAIL).collect();
            let _ = writeln!(
                out,
                "  {:<11} {} warnings/errors, last {} {event}: {text}",
                "",
                seen.errors,
                super::run::rfc3339_ms(*at)
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("timeline_fixture.jsonl");

    /// The fixture's `satellite` lines come from the satellite `mini`, like lines fetched there.
    fn fixture() -> Vec<Line> {
        FIXTURE
            .lines()
            .filter_map(|l| {
                let remote = l.contains(r#""proc":"satellite""#).then_some("mini");
                Line::parse(l, remote)
            })
            .collect()
    }

    #[test]
    fn queries_tell_runs_from_issues() {
        assert_eq!(
            Query::parse("r-7k2m9q4xzt"),
            Ok(Query::Run("r-7k2m9q4xzt".into()))
        );
        let issue = Query::parse("o/r#42").unwrap();
        assert!(issue.matches_issue("acc-1/o/r#42"));
        assert!(issue.matches_issue("o/r#42"));
        assert!(!issue.matches_issue("acc-1/xo/r#42"));
        assert!(!issue.matches_issue("acc-1/o/r#421"));
        assert!(Query::parse("hello").is_err());
        assert!(Query::parse("o/r#x").is_err());
    }

    #[test]
    fn log_files_are_the_jsonl_generations_and_the_app_log() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "dispatcher.jsonl",
            "dispatcher.jsonl.1",
            "classifier-77.jsonl",
            "gitoodo.log",
            "gitoodo.log.2",
            "dispatcher.jsonl.lock",
            "dispatcher.stderr.log",
            "notes.txt",
        ] {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        let names: Vec<String> = log_files(dir.path())
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            [
                "classifier-77.jsonl",
                "dispatcher.jsonl",
                "dispatcher.jsonl.1",
                "gitoodo.log",
                "gitoodo.log.2"
            ]
        );
    }

    #[test]
    fn trace_of_a_run_orders_lines_links_the_classifier_and_sums_steps() {
        let mut lines = fixture();
        let skews = clock_skews(&lines);
        assert_eq!(skews.get("mini"), Some(&2000));
        correct_clocks(&mut lines, &skews);
        let picked = select(lines, &Query::Run("r-7k2m9q4xzt".into()));
        let events: Vec<String> = picked
            .iter()
            .map(|l| l.span.clone().unwrap_or_else(|| l.event.clone()))
            .collect();
        assert_eq!(events.first().map(String::as_str), Some("classifier.ready"));
        assert!(events.iter().any(|e| e == "merge"));
        assert!(
            !picked
                .iter()
                .any(|l| l.run_id.as_deref() == Some("r-0000000001"))
        );
        let text = render_trace(&Query::Run("r-7k2m9q4xzt".into()), &picked);
        assert!(text.contains("run r-7k2m9q4xzt"), "{text}");
        assert!(text.contains("total 6m40s  result merged"), "{text}");
        assert!(text.contains("longest step: worker.run (5m00s)"), "{text}");
        assert!(text.contains("satellite@mini"), "{text}");
        assert!(!text.contains("ghp_"), "{text}");
        insta_like(&text);
    }

    /// The trace text is stable: compare with the expected rendering.
    fn insta_like(text: &str) {
        let expected = include_str!("timeline_trace.txt");
        assert_eq!(text, expected, "\n--- got ---\n{text}");
    }

    #[test]
    fn trace_of_an_issue_shows_its_waits_and_every_run() {
        let picked = select(fixture(), &Query::Issue("o/r#42".into()));
        let text = render_trace(&Query::Issue("o/r#42".into()), &picked);
        assert!(text.contains("dispatch.host_wait"), "{text}");
        assert!(text.contains("reason=host_offline"), "{text}");
        assert!(text.contains("run r-0000000001"), "{text}");
        assert!(text.contains("run r-7k2m9q4xzt"), "{text}");
    }

    /// `diagnose` names per machine why it had free slots but took no worker, the latest
    /// reason, and whether that still holds.
    #[test]
    fn diagnose_lists_why_a_machine_with_free_slots_took_no_worker() {
        let line = |at: &str, event: &str, ctx: &str| {
            Line::parse(
                &format!(
                    r#"{{"ts":"{at}","level":"info","proc":"dispatcher","event":"{event}","ctx":{ctx}}}"#
                ),
                None,
            )
            .unwrap()
        };
        let lines = vec![
            line(
                "2026-11-18T08:00:00Z",
                "dispatch.host_rejected",
                r#"{"host":"winpc","reason":"usage_gate","detail":"claude_code usage_gate: usage unknown"}"#,
            ),
            line(
                "2026-11-18T09:00:00Z",
                "dispatch.host_rejected",
                r#"{"host":"winpc","reason":"agent_missing","detail":"codex agent_missing: not installed or not signed in there"}"#,
            ),
            line(
                "2026-11-18T08:30:00Z",
                "dispatch.host_rejected",
                r#"{"host":"macbook-setup","reason":"usage_gate","detail":""}"#,
            ),
            line(
                "2026-11-18T08:40:00Z",
                "dispatch.host_rejected_end",
                r#"{"host":"macbook-setup","waited_for":"usage_gate"}"#,
            ),
        ];
        let since = parse_ts("2026-11-18T00:00:00Z").unwrap();
        let until = parse_ts("2026-11-19T00:00:00Z").unwrap();
        let d = diagnose(&lines, since, until);
        let hp = &d.hosts_rejected["winpc"];
        assert_eq!(
            (hp.reason.as_str(), hp.ended, hp.times),
            ("agent_missing", None, 2)
        );
        assert!(d.hosts_rejected["macbook-setup"].ended.is_some());
        let text = render_diagnosis(&d, None);
        assert!(
            text.contains("machines with free slots that took no worker"),
            "{text}"
        );
        assert!(
            text.contains(
                "winpc            agent_missing  since 2026-11-18T09:00:00.000Z (still, 2x)"
            ),
            "{text}"
        );
        assert!(
            text.contains("    codex agent_missing: not installed"),
            "{text}"
        );
        assert!(
            text.contains("macbook-setup    usage_gate     since 2026-11-18T08:30:00.000Z (until 2026-11-18T08:40:00.000Z, 1x)"),
            "{text}"
        );
    }

    #[test]
    fn diagnose_counts_steps_percentiles_waits_and_errors() {
        let lines = fixture();
        let since = parse_ts("2026-11-16T00:00:00Z").unwrap();
        let until = parse_ts("2026-11-17T00:00:00Z").unwrap();
        let d = diagnose(&lines, since, until);
        assert_eq!(d.runs_started, 2);
        assert_eq!(d.runs_ended.get("merged"), Some(&1));
        assert_eq!(d.runs_ended.get("stalled"), Some(&1));
        let wt = &d.steps["worktree.create"];
        assert_eq!((wt.count, wt.ok, wt.error), (2, 1, 1));
        let checks = &d.steps["checks.wait"];
        assert_eq!(checks.p50_ms, 60_000);
        assert_eq!(
            d.waits[0],
            (("dispatch.host_wait".into(), "host_offline".into()), 1)
        );
        assert!(
            d.errors
                .iter()
                .any(|((place, kind), n)| place == "worktree.create"
                    && kind == "worktree_failed"
                    && *n == 1)
        );
        assert_eq!(d.cycles.count, 2);
        assert_eq!((d.cycles.p50_ms, d.cycles.max_ms), (1_500, 4_000));
        assert_eq!(d.forge.requests, 30);
        assert_eq!(d.forge.rate_limited, 1);
        assert_eq!(d.forge.worst_p95_ms, 900);
        let dispatcher = &d.services["dispatcher"];
        assert_eq!(
            dispatcher.started.as_ref().map(|s| s.1.as_str()),
            Some("0.1.0")
        );
        assert!(dispatcher.errors >= 1);
        assert!(
            !d.services.contains_key("satellite"),
            "remote lines are not this machine's"
        );
        let services = render_services(&d, &|proc| proc == "dispatcher");
        assert!(
            services.contains("dispatcher  running; started"),
            "{services}"
        );
        assert!(services.contains("classifier  not running"), "{services}");
        assert!(services.contains("satellite   not running"), "{services}");
        assert!(!services.contains("ghp_"), "{services}");
        let text = render_diagnosis(&d, None);
        assert!(text.contains("polls 2: p50 1.5 s"), "{text}");
        assert!(
            text.contains("forge requests 30: 2 failed, 1 rate-limited"),
            "{text}"
        );
        assert!(text.contains("worktree.create"), "{text}");
        assert!(text.contains("top wait reasons"), "{text}");
        assert!(text.contains("slowest step besides the worker"), "{text}");
        assert!(!text.contains("ghp_"), "{text}");
    }

    /// #749: the question flow is counted and an issue whose reply did not count is listed with
    /// its reason; an applied answer is not.
    #[test]
    fn diagnose_lists_the_question_flow() {
        let raw = [
            r#"{"ts":"2026-11-16T10:00:00Z","seq":1,"proc":"dispatcher","event":"question.posted","issue":"a/o/r#5","ctx":{"question_id":"q1","via":"worker"}}"#,
            r#"{"ts":"2026-11-16T10:01:00Z","seq":1,"proc":"app","event":"question.answer_posted","issue":"a/o/r#5","ctx":{"question_id":"q1","comment_id":9}}"#,
            r#"{"ts":"2026-11-16T10:02:00Z","seq":1,"proc":"classifier","event":"question.answer_pending","issue":"a/o/r#5","ctx":{"reason":"declined","comment_id":9}}"#,
            r#"{"ts":"2026-11-16T10:03:00Z","seq":2,"proc":"classifier","event":"question.answer_seen","issue":"a/o/r#6","ctx":{"verdict":"yes"}}"#,
            r#"{"ts":"2026-11-16T10:03:01Z","seq":3,"proc":"classifier","event":"question.answer_applied","issue":"a/o/r#6","ctx":{"outcome":"ready"}}"#,
        ];
        let lines: Vec<Line> = raw.iter().filter_map(|l| Line::parse(l, None)).collect();
        let d = diagnose(&lines, 0, i64::MAX);
        assert_eq!(d.questions["posted"], 1);
        assert_eq!(d.questions["answer_pending"], 1);
        assert_eq!(d.questions_open.len(), 1);
        assert_eq!(d.questions_open[0].0, "a/o/r#5");
        assert_eq!(d.questions_open[0].1, "answer_pending");
        assert_eq!(d.questions_open[0].2, "declined");
        let text = render_diagnosis(&d, None);
        assert!(
            text.contains(
                "posted 1, answer_posted 1, answer_seen 1, answer_applied 1, answer_pending 1"
            ),
            "{text}"
        );
        assert!(text.contains("declined"), "{text}");
        let quiet = render_diagnosis(&diagnose(&[], 0, 1), None);
        assert!(
            quiet.contains("no question lines in this period"),
            "{quiet}"
        );
    }

    #[test]
    fn percentiles_use_the_nearest_rank() {
        let values: Vec<u64> = (1..=20).collect();
        assert_eq!(percentile(&values, 50), 10);
        assert_eq!(percentile(&values, 95), 19);
        assert_eq!(percentile(&[7], 95), 7);
        assert_eq!(percentile(&[], 50), 0);
    }

    #[test]
    fn durations_read_well() {
        assert_eq!(human_ms(350), "350 ms");
        assert_eq!(human_ms(1250), "1.2 s");
        assert_eq!(human_ms(245_000), "4m05s");
        assert_eq!(human_ms(7_380_000), "2h03m");
    }
}
