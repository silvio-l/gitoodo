//! The built-in automation `log-audit` (#2558): an agent reads what went wrong in the logs of this
//! machine and its satellites and names what is worth a change, as the memory and context
//! optimisations do for their part. Token-efficient by design:
//!
//! - **Free precheck.** The dispatcher groups the warn and error lines of the last
//!   [`WINDOW_HOURS`] by their signature (`proc`, `level`, `event`; [`scan`]) and starts a session
//!   only when a signature is new or grew clearly since the last verdict ([`due`]). A quiet day,
//!   or a day with only the known noise, costs no tokens.
//! - **Small input.** The session reads one digest of at most [`MAX_INPUT_BYTES`]
//!   (`gitoodo logs audit input`): the due signatures with count, machines and one short sample
//!   each, and a one-line overview of the rest. No raw log, no transcripts.
//! - **Small model, short answer.** The session runs one model tier smaller and answers one JSON
//!   object with a verdict per signature (`gitoodo logs audit submit`); at most
//!   [`MAX_FINDINGS`] become findings per run.
//!
//! The verdicts are remembered (`log-audit.json` in the state folder): a signature judged noise
//! comes back only when it grows tenfold, one watched or reported when it triples. Findings wait
//! in `log-audit-findings.json` (`gitoodo logs audit findings`); nothing is sent anywhere by
//! itself (`docs/self-improvement.md`, guardrails).

use crate::automations::prompt::{AutomationsConfig, JobConfig, Precheck};
use crate::automations::schedule::{CronExpr, Schedule};
use crate::logging::mirror;
use crate::logging::timeline::{self, Line};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

/// The job's id in the job file.
pub const JOB_ID: &str = "log-audit";
/// Daily at 05:15 local time, after the context optimisation.
pub const JOB_CRON: &str = "15 5 * * *";
/// Marker in the state folder: the job was added once; a person who removes it keeps it removed.
pub const JOB_MARKER: &str = "log-audit-job.json";
/// What the audit knows: the verdict and count per signature, in the state folder.
pub const STATE_FILE: &str = "log-audit.json";
/// The digest the running session reads, in the state folder.
pub const TARGET_FILE: &str = "log-audit-target.json";
/// The findings waiting for a person, in the state folder.
pub const FINDINGS_FILE: &str = "log-audit-findings.json";
/// The period the precheck reads.
pub const WINDOW_HOURS: i64 = 24;
/// Most bytes of the digest the session reads.
pub const MAX_INPUT_BYTES: usize = 8 * 1024;
/// Most signatures one session judges.
pub const MAX_DUE: usize = 20;
/// Most findings one session hands in.
pub const MAX_FINDINGS: usize = 3;
/// Most findings kept waiting; the oldest go.
pub const MAX_KEPT: usize = 30;
/// A new warning signature needs this many lines in the window to be due (one error is enough).
pub const NEW_MIN: u64 = 3;
/// A known signature is due again when it reaches this many lines and its factor
/// ([`Verdict::factor`]) times its last count.
pub const GROWN_MIN: u64 = 20;
/// Longest text of a field in the answer.
pub const MAX_TEXT: usize = 600;

/// The prompt of the session.
pub const PROMPT: &str = "Audit Gitoodo's logs for problems worth a change. Run `gitoodo logs \
     audit input`: it prints the warning and error signatures that are new or grew, with counts, \
     machines and one sample each, and the answer format. Judge each due signature: `issue` when \
     something is broken or wastes time, tokens or money and a change would fix it; `user` when \
     the user must fix their own setup (a machine off, a repository gone, a missing sign-in); \
     `noise` when it is expected and only logged too loudly or too often; `watch` when you cannot \
     tell yet. Give at most three `issue` or `user` findings, the most costly first, each with a \
     short title, the evidence, the likely cause and one change. Do not read other files or logs, \
     run no other command and change nothing. Write the answer as one JSON object, check it with \
     `gitoodo logs audit submit --check` and hand it in with `gitoodo logs audit submit` (both \
     read it on standard input). Then stop.";

/// The answer format, as the input tells the agent.
pub const FORMAT: &str = "Answer one JSON object: {\"verdicts\": [{\"signature\": \"...\", \
     \"verdict\": \"issue\"|\"user\"|\"noise\"|\"watch\", \"title\": \"...\", \"evidence\": \
     \"...\", \"cause\": \"...\", \"change\": \"...\"}]}. Every due signature gets one verdict; \
     title, evidence, cause and change only for issue and user (each at most 600 characters, the \
     title at most 100). At most three issue or user verdicts.";

/// The job as it is added to the job file.
#[must_use]
pub fn job() -> JobConfig {
    JobConfig {
        id: JOB_ID.to_owned(),
        enabled: true,
        schedule: CronExpr::try_from(JOB_CRON.to_owned()).map_or(
            Schedule::Interval {
                every_minutes: 24 * 60,
                window: None,
            },
            |expr| Schedule::Cron { expr },
        ),
        precheck: Precheck::LogAudit,
        prompt: PROMPT.to_owned(),
        directory: "~".to_owned(),
    }
}

/// Adds the job once per installation (see `memory::optimize::ensure_job`). Returns whether the
/// job was added.
///
/// # Errors
/// The job file is broken or cannot be written, or the marker cannot be written.
pub fn ensure_job(config_dir: &Path, state_dir: &Path) -> Result<bool, String> {
    let marker = state_dir.join(JOB_MARKER);
    if marker.exists() {
        return Ok(false);
    }
    let mut config = AutomationsConfig::load(config_dir).map_err(|e| e.to_string())?;
    let added = if config.find(JOB_ID).is_some() {
        false
    } else {
        config.jobs.push(job());
        config.save(config_dir).map_err(|e| e.to_string())?;
        true
    };
    std::fs::create_dir_all(state_dir)
        .and_then(|()| std::fs::write(&marker, br#"{"added":true}"#))
        .map_err(|e| format!("{JOB_MARKER}: {e}"))?;
    Ok(added)
}

/// One signature's lines in the window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signature {
    /// `proc level event`.
    pub key: String,
    pub count: u64,
    /// The machines that wrote it: `local` for this one, else the satellite's name.
    pub hosts: BTreeSet<String>,
    /// The newest line's message and its error or reason, shortened.
    pub sample: String,
}

impl Signature {
    fn is_error(&self) -> bool {
        self.key.split(' ').nth(1) == Some("error")
    }
}

fn shorten(text: &str, max: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= max {
        return text;
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn sample_of(line: &Line) -> String {
    let mut parts = Vec::new();
    if let Some(msg) = &line.msg {
        parts.push(msg.clone());
    }
    for key in ["error_kind", "reason", "error", "detail"] {
        if let Some(value) = line.ctx_str(key) {
            parts.push(format!("{key}={value}"));
        }
    }
    shorten(&parts.join("; "), 160)
}

/// Groups the warn and error lines of `lines` by signature, the most frequent first.
#[must_use]
pub fn group(lines: &[Line]) -> Vec<Signature> {
    let mut by_key: BTreeMap<String, (Signature, i64)> = BTreeMap::new();
    for line in lines.iter().filter(|l| mirror::is_wanted(&l.level)) {
        let key = format!("{} {} {}", line.proc, line.level, line.event);
        let host = line.remote.clone().unwrap_or_else(|| "local".to_owned());
        let entry = by_key.entry(key.clone()).or_insert_with(|| {
            (
                Signature {
                    key,
                    count: 0,
                    hosts: BTreeSet::new(),
                    sample: String::new(),
                },
                i64::MIN,
            )
        });
        entry.0.count += 1;
        entry.0.hosts.insert(host);
        if line.at >= entry.1 {
            entry.1 = line.at;
            entry.0.sample = sample_of(line);
        }
    }
    let mut out: Vec<Signature> = by_key.into_values().map(|(s, _)| s).collect();
    out.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.key.cmp(&b.key)));
    out
}

/// The signatures of this machine's logs and the satellites' mirrors since `since_ms`.
#[must_use]
pub fn scan(log_dir: &Path, since_ms: i64) -> Vec<Signature> {
    let wanted = |l: &Line| l.at >= since_ms && mirror::is_wanted(&l.level);
    let mut lines = timeline::read_files(&timeline::log_files(log_dir), wanted);
    lines.extend(mirror::read(log_dir, wanted));
    group(&lines)
}

/// A verdict on a signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Issue,
    User,
    Noise,
    Watch,
}

impl Verdict {
    /// How many times its last count a signature must reach to be judged again.
    #[must_use]
    pub const fn factor(self) -> u64 {
        match self {
            Self::Noise => 10,
            Self::Issue | Self::User | Self::Watch => 3,
        }
    }
}

/// What the audit knows about one signature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    pub verdict: Verdict,
    /// Its count in the window when it was judged.
    pub count: u64,
    /// Unix seconds of the verdict.
    pub at: i64,
}

/// The state file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub known: BTreeMap<String, Known>,
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)
        .and_then(|()| std::fs::rename(&tmp, path))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The audit's state; empty before the first run.
///
/// # Errors
/// The file cannot be read or is broken.
pub fn state(state_dir: &Path) -> Result<State, String> {
    Ok(read_json(&state_dir.join(STATE_FILE))?.unwrap_or_default())
}

/// Of `signatures`, those a session should judge: new ones with [`NEW_MIN`] lines (or one error),
/// known ones that grew past their verdict's factor and [`GROWN_MIN`]; errors first, then by
/// count, at most [`MAX_DUE`].
#[must_use]
pub fn due(state: &State, signatures: &[Signature]) -> Vec<Signature> {
    let mut out: Vec<Signature> = signatures
        .iter()
        .filter(|s| match state.known.get(&s.key) {
            None => s.count >= NEW_MIN || s.is_error(),
            Some(known) => {
                s.count >= GROWN_MIN && s.count >= known.count.max(1) * known.verdict.factor()
            }
        })
        .cloned()
        .collect();
    out.sort_by(|a, b| {
        b.is_error()
            .cmp(&a.is_error())
            .then_with(|| b.count.cmp(&a.count))
    });
    out.truncate(MAX_DUE);
    out
}

/// What the running session judges.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    /// Unix seconds of the precheck.
    pub at: i64,
    pub due: Vec<Signature>,
    /// The other signatures of the window, for context.
    pub rest: Vec<Signature>,
}

/// The precheck: scans the window and writes the target when something is due. Returns whether a
/// session should start.
///
/// # Errors
/// The state or the target cannot be read or written.
pub fn precheck(log_dir: &Path, state_dir: &Path, now_secs: i64) -> Result<bool, String> {
    let signatures = scan(log_dir, (now_secs - WINDOW_HOURS * 3600) * 1000);
    let state = state(state_dir)?;
    let due = due(&state, &signatures);
    if due.is_empty() {
        return Ok(false);
    }
    let keys: BTreeSet<&str> = due.iter().map(|s| s.key.as_str()).collect();
    let rest = signatures
        .iter()
        .filter(|s| !keys.contains(s.key.as_str()))
        .cloned()
        .collect();
    write_json(
        &state_dir.join(TARGET_FILE),
        &Target {
            at: now_secs,
            due,
            rest,
        },
    )?;
    Ok(true)
}

fn no_target() -> String {
    format!(
        "no log audit is running ({TARGET_FILE} is missing); the automation {JOB_ID} starts one"
    )
}

/// What `gitoodo logs audit input` prints: at most [`MAX_INPUT_BYTES`].
///
/// # Errors
/// No session is running, or the target cannot be read.
pub fn input(state_dir: &Path) -> Result<String, String> {
    let target: Target = read_json(&state_dir.join(TARGET_FILE))?.ok_or_else(no_target)?;
    Ok(render_input(&target))
}

fn render_input(target: &Target) -> String {
    let mut out = format!(
        "Warning and error signatures (proc level event) of the last {WINDOW_HOURS} hours on \
         this machine (local) and its satellites that are new or grew. Count, machines, newest \
         sample:\n"
    );
    let mut cut = 0;
    for sig in &target.due {
        let line = format!(
            "- {} | {} | {} | {}\n",
            sig.key,
            sig.count,
            sig.hosts.iter().cloned().collect::<Vec<_>>().join(","),
            sig.sample
        );
        if out.len() + line.len() > MAX_INPUT_BYTES / 4 * 3 {
            cut += 1;
            continue;
        }
        out.push_str(&line);
    }
    if cut > 0 {
        let _ = writeln!(out, "({cut} more left out for size; judge them as watch)");
    }
    out.push_str("\nAlready known, for context only (signature: count):\n");
    let budget = MAX_INPUT_BYTES - FORMAT.len() - 16;
    for sig in &target.rest {
        let line = format!("{}: {}; ", sig.key, sig.count);
        if out.len() + line.len() > budget {
            break;
        }
        out.push_str(&line);
    }
    out.push_str("\n\n");
    out.push_str(FORMAT);
    out.push('\n');
    out
}

/// One verdict of the answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Judged {
    pub signature: String,
    pub verdict: Verdict,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub evidence: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cause: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub change: String,
}

/// The session's answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Response {
    pub verdicts: Vec<Judged>,
}

/// A finding waiting for a person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// Unix seconds of the run.
    pub at: i64,
    pub signature: String,
    /// `issue` (a change to Gitoodo) or `user` (the user's own setup).
    pub verdict: Verdict,
    pub count: u64,
    pub hosts: BTreeSet<String>,
    pub title: String,
    pub evidence: String,
    pub cause: String,
    pub change: String,
}

/// Checks `response` against `target`: every verdict names a due signature, at most
/// [`MAX_FINDINGS`] findings, each with a title and within the lengths.
///
/// # Errors
/// What is wrong, for the session to fix.
pub fn check(target: &Target, response: &Response) -> Result<(), String> {
    let due: BTreeSet<&str> = target.due.iter().map(|s| s.key.as_str()).collect();
    let mut seen = BTreeSet::new();
    let mut findings = 0;
    for v in &response.verdicts {
        if !due.contains(v.signature.as_str()) {
            return Err(format!("{:?} is not a due signature", v.signature));
        }
        if !seen.insert(v.signature.as_str()) {
            return Err(format!("{:?} has two verdicts", v.signature));
        }
        if matches!(v.verdict, Verdict::Issue | Verdict::User) {
            findings += 1;
            if v.title.trim().is_empty() {
                return Err(format!("the finding for {:?} needs a title", v.signature));
            }
            if v.title.chars().count() > 100 {
                return Err(format!("the title for {:?} is too long", v.signature));
            }
            for (name, text) in [
                ("evidence", &v.evidence),
                ("cause", &v.cause),
                ("change", &v.change),
            ] {
                if text.chars().count() > MAX_TEXT {
                    return Err(format!("{name} of {:?} is too long", v.signature));
                }
            }
        }
    }
    if findings > MAX_FINDINGS {
        return Err(format!("{findings} findings; at most {MAX_FINDINGS}"));
    }
    Ok(())
}

/// Checks the session's answer; with `write` it is taken: every due signature gets its verdict
/// (`watch` where the answer left it out), the findings wait for a person, and the target goes.
/// Returns the findings of this answer.
///
/// # Errors
/// No session is running, the answer is wrong, or a file cannot be written.
pub fn submit(state_dir: &Path, response: &Response, write: bool) -> Result<Vec<Finding>, String> {
    let target: Target = read_json(&state_dir.join(TARGET_FILE))?.ok_or_else(no_target)?;
    check(&target, response)?;
    let by_key: BTreeMap<&str, &Judged> = response
        .verdicts
        .iter()
        .map(|v| (v.signature.as_str(), v))
        .collect();
    let mut found = Vec::new();
    let mut known = state(state_dir)?;
    for sig in &target.due {
        let judged = by_key.get(sig.key.as_str());
        let verdict = judged.map_or(Verdict::Watch, |j| j.verdict);
        known.known.insert(
            sig.key.clone(),
            Known {
                verdict,
                count: sig.count,
                at: target.at,
            },
        );
        if let Some(j) = judged.filter(|j| matches!(j.verdict, Verdict::Issue | Verdict::User)) {
            found.push(Finding {
                at: target.at,
                signature: sig.key.clone(),
                verdict,
                count: sig.count,
                hosts: sig.hosts.clone(),
                title: shorten(&j.title, 100),
                evidence: shorten(&j.evidence, MAX_TEXT),
                cause: shorten(&j.cause, MAX_TEXT),
                change: shorten(&j.change, MAX_TEXT),
            });
        }
    }
    if write {
        let mut all = findings(state_dir)?;
        all.retain(|f| !found.iter().any(|n| n.signature == f.signature));
        all.extend(found.iter().cloned());
        if all.len() > MAX_KEPT {
            all.drain(..all.len() - MAX_KEPT);
        }
        write_json(&state_dir.join(FINDINGS_FILE), &all)?;
        write_json(&state_dir.join(STATE_FILE), &known)?;
        let _ = std::fs::remove_file(state_dir.join(TARGET_FILE));
    }
    Ok(found)
}

/// The findings waiting for a person, oldest first.
///
/// # Errors
/// The file cannot be read or is broken.
pub fn findings(state_dir: &Path) -> Result<Vec<Finding>, String> {
    Ok(read_json(&state_dir.join(FINDINGS_FILE))?.unwrap_or_default())
}

/// Removes the finding of `signature` (a person handled it). Returns whether one was there.
///
/// # Errors
/// The file cannot be read or written.
pub fn dismiss(state_dir: &Path, signature: &str) -> Result<bool, String> {
    let mut all = findings(state_dir)?;
    let before = all.len();
    all.retain(|f| f.signature != signature);
    if all.len() == before {
        return Ok(false);
    }
    write_json(&state_dir.join(FINDINGS_FILE), &all)?;
    Ok(true)
}

/// The findings as `gitoodo logs audit findings` prints them.
#[must_use]
pub fn render_findings(all: &[Finding]) -> String {
    if all.is_empty() {
        return "No log audit findings.".to_owned();
    }
    let mut out = String::new();
    for f in all {
        let who = match f.verdict {
            Verdict::User => "your setup",
            _ => "Gitoodo",
        };
        let _ = writeln!(
            out,
            "{} [{who}] {}\n  signature: {} ({}×, {})\n  evidence: {}\n  cause: {}\n  change: {}\n",
            f.title,
            time::OffsetDateTime::from_unix_timestamp(f.at)
                .map(|t| t.date().to_string())
                .unwrap_or_default(),
            f.signature,
            f.count,
            f.hosts.iter().cloned().collect::<Vec<_>>().join(", "),
            f.evidence,
            f.cause,
            f.change,
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(at: i64, level: &str, event: &str, remote: Option<&str>) -> Line {
        let raw = format!(
            r#"{{"v":2,"ts":"{}","level":"{level}","proc":"dispatcher","event":"{event}","msg":"went  wrong","ctx":{{"error":"boom"}}}}"#,
            time::OffsetDateTime::from_unix_timestamp(at)
                .unwrap()
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap()
        );
        Line::parse(&raw, remote).unwrap()
    }

    fn sig(key: &str, count: u64) -> Signature {
        Signature {
            key: key.into(),
            count,
            hosts: BTreeSet::from(["local".to_owned()]),
            sample: String::new(),
        }
    }

    #[test]
    fn warnings_group_by_signature_with_their_machines() {
        let lines = vec![
            line(1, "warn", "a", None),
            line(2, "warn", "a", Some("mini")),
            line(3, "info", "a", None),
            line(4, "error", "b", None),
        ];
        let got = group(&lines);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].key, "dispatcher warn a");
        assert_eq!(got[0].count, 2);
        assert_eq!(
            got[0].hosts,
            BTreeSet::from(["local".into(), "mini".into()])
        );
        assert_eq!(got[0].sample, "went wrong; error=boom");
    }

    #[test]
    fn only_new_or_clearly_grown_signatures_are_due() {
        let mut state = State::default();
        state.known.insert(
            "p warn noisy".into(),
            Known {
                verdict: Verdict::Noise,
                count: 10,
                at: 0,
            },
        );
        state.known.insert(
            "p warn watched".into(),
            Known {
                verdict: Verdict::Watch,
                count: 10,
                at: 0,
            },
        );
        let sigs = [
            sig("p warn rare", 2),
            sig("p error once", 1),
            sig("p warn fresh", 3),
            sig("p warn noisy", 99),
            sig("p warn watched", 30),
        ];
        let keys: Vec<String> = due(&state, &sigs).into_iter().map(|s| s.key).collect();
        assert_eq!(keys, ["p error once", "p warn watched", "p warn fresh"]);
        let quiet = [sig("p warn noisy", 100), sig("p warn watched", 29)];
        assert_eq!(due(&state, &quiet).len(), 1, "noise comes back at tenfold");
    }

    #[test]
    fn the_input_stays_small() {
        let target = Target {
            at: 0,
            due: (0..MAX_DUE)
                .map(|i| Signature {
                    sample: "x".repeat(160),
                    ..sig(&format!("dispatcher warn event.{i}"), 5)
                })
                .collect(),
            rest: (0..500)
                .map(|i| sig(&format!("app warn other.{i}"), 1))
                .collect(),
        };
        let text = render_input(&target);
        assert!(text.len() <= MAX_INPUT_BYTES, "{}", text.len());
        assert!(text.ends_with(&format!("{FORMAT}\n")));
    }

    #[test]
    fn an_answer_is_checked_remembered_and_its_findings_kept() {
        let dir = tempfile::tempdir().unwrap();
        let target = Target {
            at: 1_000,
            due: vec![sig("p warn a", 5), sig("p warn b", 7)],
            rest: Vec::new(),
        };
        write_json(&dir.path().join(TARGET_FILE), &target).unwrap();
        let finding = |signature: &str, title: &str| Judged {
            signature: signature.into(),
            verdict: Verdict::Issue,
            title: title.into(),
            evidence: "e".into(),
            cause: "c".into(),
            change: "x".into(),
        };
        let wrong = Response {
            verdicts: vec![finding("p warn z", "t")],
        };
        assert!(submit(dir.path(), &wrong, true).is_err());
        let untitled = Response {
            verdicts: vec![finding("p warn a", " ")],
        };
        assert!(submit(dir.path(), &untitled, true).is_err());

        let answer = Response {
            verdicts: vec![finding("p warn a", "Fix a")],
        };
        let found = submit(dir.path(), &answer, true).unwrap();
        assert_eq!(found.len(), 1);
        let state = state(dir.path()).unwrap();
        assert_eq!(state.known["p warn a"].verdict, Verdict::Issue);
        assert_eq!(
            state.known["p warn b"].verdict,
            Verdict::Watch,
            "left out: watched"
        );
        assert_eq!(findings(dir.path()).unwrap().len(), 1);
        assert!(!dir.path().join(TARGET_FILE).exists());
        assert!(render_findings(&findings(dir.path()).unwrap()).contains("Fix a [Gitoodo]"));
        assert!(dismiss(dir.path(), "p warn a").unwrap());
        assert!(findings(dir.path()).unwrap().is_empty());
    }

    #[test]
    fn a_quiet_log_starts_no_session() {
        let logs = tempfile::tempdir().unwrap();
        let state_dir = tempfile::tempdir().unwrap();
        assert!(!precheck(logs.path(), state_dir.path(), 100_000).unwrap());
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let ts = time::OffsetDateTime::from_unix_timestamp(now - 60)
            .unwrap()
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap();
        let raw = format!(
            r#"{{"v":2,"ts":"{ts}","level":"error","proc":"satellite","event":"satellite.broke","msg":"m","ctx":{{}}}}"#
        );
        std::fs::create_dir_all(logs.path().join(mirror::DIR)).unwrap();
        std::fs::write(logs.path().join("satellites/mini.jsonl"), raw).unwrap();
        assert!(precheck(logs.path(), state_dir.path(), now).unwrap());
        let text = input(state_dir.path()).unwrap();
        assert!(
            text.contains("satellite error satellite.broke | 1 | mini"),
            "{text}"
        );
    }
}
