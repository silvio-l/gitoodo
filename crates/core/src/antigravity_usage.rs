//! Antigravity's usage limits: the 5-hour and weekly windows of its sign-in, as `agy` itself
//! shows them with `/usage` (`agy -p /usage --output-format json`, no model call, no network of
//! Gitoodo's own: the CLI asks its server with its own login).
//!
//! The answer names groups of models that share their limits ("Gemini Models", "Claude and GPT
//! models"); each has a bucket per window (`window`: `5h`, `weekly`) with the share left
//! (`remaining_fraction`) and its reset (`reset_time`; the epoch while the window is unused).
//! The windows of the group the workers' model belongs to are the login's five-hour and weekly
//! windows; the other group's go into [`Snapshot::models`] under its name, so the views show
//! them too. Nothing but a [`Snapshot`] leaves this module.

use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use crate::orchestration::dispatch::usage::{
    LimitState, Poller, Problem, Snapshot, Source, Tracker, UsageStatus, Window,
};

/// How long the query may take.
const TIMEOUT: Duration = Duration::from_secs(45);
/// Largest answer read; the real one is about 2 KiB.
const MAX_OUTPUT: usize = 256 * 1024;

/// The group of the Gemini models.
pub const GEMINI_GROUP: &str = "Gemini Models";

/// Why the query gave nothing. Texts never contain a token.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// Antigravity says nobody is signed in.
    #[error("Antigravity is not signed in")]
    SignedOut,
    #[error("usage query failed: {0}")]
    Failed(String),
}

/// Whether `model` belongs to the group of the other providers' models (Claude, GPT).
#[must_use]
pub fn third_party(model: Option<&str>) -> bool {
    model.is_some_and(|m| {
        let m = m.to_ascii_lowercase();
        m.starts_with("claude") || m.starts_with("gpt")
    })
}

/// The window of one bucket: percent used = 1 − the share left; an epoch reset is none.
fn window(bucket: &Value) -> Option<Window> {
    let left = bucket.get("remaining_fraction")?.as_f64()?;
    if !left.is_finite() || !(0.0..=1.0).contains(&left) {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "validated fraction"
    )]
    let percent = ((1.0 - left) * 100.0).round() as u8;
    let resets_at = bucket
        .get("reset_time")
        .and_then(Value::as_str)
        .and_then(|t| t.parse::<jiff::Timestamp>().ok())
        .map(jiff::Timestamp::as_second)
        .filter(|s| *s > 0);
    Some(Window { percent, resets_at })
}

/// The windows of one group: (five-hour, weekly).
fn group_windows(group: &Value) -> (Option<Window>, Option<Window>) {
    let mut five = None;
    let mut week = None;
    for bucket in group
        .get("buckets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let slot = match bucket.get("window").and_then(Value::as_str) {
            Some("5h") => &mut five,
            Some("weekly") => &mut week,
            _ => continue,
        };
        if let Some(w) = window(bucket) {
            *slot = Some(w);
        }
    }
    (five, week)
}

/// Parses the answer of `agy -p /usage --output-format json` (`value`): the windows of the Gemini
/// group, or of the other providers' group when `third_party`, as the login's; the other group's
/// in `models` under its name (its five-hour window as `<name> · 5h`). `None` without a group.
#[must_use]
pub fn parse(value: &Value, third_party: bool) -> Option<Snapshot> {
    let groups = value
        .get("command")?
        .get("data")?
        .get("groups")?
        .as_array()?;
    let mut snapshot = Snapshot::default();
    let mut found = false;
    for group in groups {
        let Some(name) = group.get("name").and_then(Value::as_str) else {
            continue;
        };
        let (five, week) = group_windows(group);
        if five.is_none() && week.is_none() {
            continue;
        }
        found = true;
        let gemini = name == GEMINI_GROUP;
        if gemini != third_party {
            snapshot.five_hour = five;
            snapshot.seven_day = week;
        } else {
            if let Some(week) = week {
                snapshot.models.insert(name.to_owned(), week);
            }
            if let Some(five) = five {
                snapshot.models.insert(format!("{name} · 5h"), five);
            }
        }
    }
    found.then_some(snapshot)
}

/// Reads the answer of the query (`stdout`): a sign-in screen is [`Error::SignedOut`].
///
/// # Errors
/// Signed out, or an answer without figures.
pub fn read_answer(stdout: &str, stderr: &str, third_party: bool) -> Result<Snapshot, Error> {
    if crate::agent::login::antigravity_sign_in_screen(stdout)
        || crate::agent::login::antigravity_sign_in_screen(stderr)
    {
        return Err(Error::SignedOut);
    }
    let value: Value = stdout
        .lines()
        .rev()
        .find_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        .or_else(|| serde_json::from_str(stdout.trim()).ok())
        .ok_or_else(|| Error::Failed("no answer".into()))?;
    if value.get("status").and_then(Value::as_str) == Some("ERROR") {
        let error = value
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if crate::agent::login::antigravity_sign_in_screen(error) {
            return Err(Error::SignedOut);
        }
        return Err(Error::Failed("the query was refused".into()));
    }
    parse(&value, third_party).ok_or_else(|| Error::Failed("no figures".into()))
}

/// Asks this machine's Antigravity (`program`) for its usage.
///
/// # Errors
/// Signed out, the program failed, or no figures.
pub async fn fetch(program: &Path, third_party: bool) -> Result<Snapshot, Error> {
    let mut command = tokio::process::Command::new(program);
    command
        .args(["--output-format", "json", "-p", "/usage"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    crate::agent::login::antigravity_quiet_env(&mut command);
    let out = tokio::time::timeout(TIMEOUT, command.output())
        .await
        .map_err(|_| Error::Failed("timed out".into()))?
        .map_err(|_| Error::Failed("cannot start".into()))?;
    let take =
        |bytes: &[u8]| String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_OUTPUT)]).into_owned();
    read_answer(&take(&out.stdout), &take(&out.stderr), third_party)
}

/// The query's schedule on one machine: every 5 minutes, more often near a known reset, backing
/// off to an hour while it fails.
pub struct Poll {
    poller: Poller,
}

impl Default for Poll {
    fn default() -> Self {
        Self {
            poller: Poller::new(300, 3600),
        }
    }
}

impl Poll {
    /// Asks `program` when due at `now`, at the pace `state` sets (`force`: at once, at most
    /// every 30 seconds); `None` when it is not due.
    pub async fn ask(
        &mut self,
        program: &Path,
        third_party: bool,
        state: LimitState,
        force: bool,
        now: i64,
    ) -> Option<Result<Snapshot, Error>> {
        self.poller.pace(state);
        let forced = force && self.poller.force(now);
        if !forced && !self.poller.due(now) {
            return None;
        }
        let result = fetch(program, third_party).await;
        match &result {
            Ok(_) => self.poller.on_success(now),
            Err(_) => self.poller.on_failure(now, None),
        }
        Some(result)
    }
}

/// Takes an answer into Antigravity's tracker: the figures, a window with nothing left locks
/// the login until its reset; signed out drops the figures and says so (a lock with a known end
/// stays).
pub fn take(tracker: &mut Tracker, result: Result<Snapshot, Error>, now: i64) {
    match result {
        Ok(snapshot) => {
            let spent = [snapshot.five_hour, snapshot.seven_day]
                .into_iter()
                .flatten()
                .any(|w| w.effective_percent(now) >= 100);
            if tracker.problem() == Some(Problem::NotSignedIn) {
                tracker.set_problem(None);
            }
            tracker.record(snapshot, Source::AntigravityUsage, now);
            if spent {
                tracker.limit_reached(now);
            }
        }
        Err(Error::SignedOut) => {
            let lock = tracker.saved_lock().filter(|l| l.known);
            *tracker = Tracker::default();
            tracker.keep_lock(lock, now);
            tracker.set_problem(Some(Problem::NotSignedIn));
        }
        Err(Error::Failed(_)) => {}
    }
}

/// Antigravity's usage as the gate and the views see it.
#[must_use]
pub fn usage_status(tracker: &Tracker, now: i64) -> UsageStatus {
    tracker.status(now)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = r#"{"conversation_id":"","status":"SUCCESS","response":"","command":{"name":"usage","data":{"groups":[
        {"name":"Gemini Models","buckets":[
            {"id":"gemini-weekly","window":"weekly","remaining_fraction":0.98,"reset_time":"2026-12-02T08:54:11Z"},
            {"id":"gemini-5h","window":"5h","remaining_fraction":0.95,"reset_time":"2026-11-25T13:54:11Z"}]},
        {"name":"Claude and GPT models","buckets":[
            {"id":"3p-weekly","window":"weekly","remaining_fraction":1,"reset_time":"1970-01-01T00:00:00Z"},
            {"id":"3p-5h","window":"5h","remaining_fraction":0.4,"reset_time":"2026-11-25T12:00:00Z"}]}]}}}"#;

    #[test]
    fn the_workers_model_group_gives_the_login_its_windows() {
        let value: Value = serde_json::from_str(ANSWER).unwrap();
        let gemini = parse(&value, false).unwrap();
        assert_eq!(gemini.five_hour.unwrap().percent, 5);
        assert_eq!(gemini.seven_day.unwrap().percent, 2);
        assert_eq!(
            gemini.five_hour.unwrap().resets_at,
            Some(
                "2026-11-25T13:54:11Z"
                    .parse::<jiff::Timestamp>()
                    .unwrap()
                    .as_second()
            )
        );
        // The other group beside it; an unused window has no reset.
        assert_eq!(gemini.models["Claude and GPT models"].percent, 0);
        assert_eq!(gemini.models["Claude and GPT models"].resets_at, None);
        assert_eq!(gemini.models["Claude and GPT models · 5h"].percent, 60);
        let other = parse(&value, true).unwrap();
        assert_eq!(other.five_hour.unwrap().percent, 60);
        assert_eq!(other.models["Gemini Models"].percent, 2);
    }

    #[test]
    fn a_sign_in_screen_or_an_empty_answer_has_no_figures() {
        assert_eq!(
            read_answer("", "Error: Please sign in to view available models.", false),
            Err(Error::SignedOut)
        );
        assert!(matches!(
            read_answer("{}", "", false),
            Err(Error::Failed(_))
        ));
        assert!(read_answer(ANSWER, "", false).is_ok());
        assert!(third_party(Some("claude-opus-5-5-thinking")));
        assert!(third_party(Some("gpt-oss-120b-medium")));
        assert!(!third_party(Some("gemini-4-neon-high")));
        assert!(!third_party(None));
    }

    #[test]
    fn a_spent_window_locks_the_login_and_signed_out_says_so() {
        let now = 1_795_000_000;
        let mut tracker = Tracker::default();
        let spent = Snapshot {
            five_hour: Some(Window {
                percent: 100,
                resets_at: Some(now + 600),
            }),
            seven_day: Some(Window {
                percent: 40,
                resets_at: Some(now + 86_400),
            }),
            models: std::collections::BTreeMap::new(),
        };
        take(&mut tracker, Ok(spent), now);
        assert!(tracker.locked(now));
        take(&mut tracker, Err(Error::SignedOut), now);
        assert_eq!(tracker.problem(), Some(Problem::NotSignedIn));
    }

    /// A fake `agy`: answers `/usage` only for the exact query; signed out it shows the sign-in
    /// line. Neither starts a model call.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_query_runs_the_cli_with_its_own_arguments() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let make = |name: &str, body: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let answer = dir.path().join("answer.json");
        std::fs::write(&answer, ANSWER.replace('\n', "")).unwrap();
        let agy = make(
            "agy",
            &format!(
                "[ \"$*\" = \"--output-format json -p /usage\" ] || exit 3\ncat '{}'",
                answer.display()
            ),
        );
        let snapshot = fetch(&agy, false).await.unwrap();
        assert_eq!(snapshot.five_hour.unwrap().percent, 5);
        let out = make(
            "out",
            "echo 'Error: Authentication required. Please visit the URL to log in' >&2\nexit 1",
        );
        assert_eq!(fetch(&out, false).await, Err(Error::SignedOut));
        assert!(matches!(
            fetch(Path::new("/nonexistent/agy"), false).await,
            Err(Error::Failed(_))
        ));
        let signed_out = crate::agent::login::antigravity_check(&out).await;
        assert_eq!(signed_out, crate::agent::login::AntigravityLogin::SignedOut);
    }
}
