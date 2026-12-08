//! Triage (`docs/orchestrator/triage.md`): a cheap one-shot assessment of each new, reopened or
//! substantially changed issue with the smallest model of an agent that has capacity. It sets
//! type, priority, size and `area:ui` labels where no person set one, records dependencies,
//! asks when information or a decision is missing or the issue looks like a duplicate, and
//! leaves one collapsed note. The dispatcher uses those labels when they are there and never
//! depends on them: priority orders the queue, `size:s` takes a smaller worker model, an open
//! question holds the issue back.
//!
//! The pure parts live in [`output`] (the schema), [`prompt`], [`fingerprint`] (the hash cache),
//! [`store`] (records and budget) and [`plan`] (skip rules, labels, model tiers); [`agent`] makes
//! the call and [`pass`] writes the effects to the forge.

pub mod agent;
pub mod fingerprint;
pub mod machines;
pub mod output;
pub mod pass;
pub mod plan;
pub mod prompt;
pub mod rules;
pub mod store;
pub mod texts;

use crate::agent::AgentKind;
use crate::agent::model::WorkerModels;
use serde::{Deserialize, Serialize};

/// The stored daily limit that means none: triage runs until the user's usage threshold, as the
/// workers do. The default; a cap is the user's choice ([`LIMIT_CHOICES`]).
pub const UNLIMITED: u32 = 0;
/// The fixed defaults of before (25, then 200 for a day in #1471). Stored without
/// `daily_limit_set` they were never chosen and read as [`UNLIMITED`].
pub const RETIRED_DEFAULT_LIMITS: [u32; 2] = [25, 200];
/// The highest cap a setting may ask for; a larger one is cut to it.
pub const MAX_DAILY_LIMIT: u32 = 2_000;
/// The choices of the settings page, [`UNLIMITED`] first; another stored value stays as it is.
pub const LIMIT_CHOICES: [u32; 5] = [UNLIMITED, 50, 200, 500, 1_000];
/// The repeat guard: at most this many calls per issue and day (each triage takes one, two
/// with the retry after an invalid answer), so an issue that changes again and again, or a
/// fault that makes it look new, cannot loop. Never shown; the issue comes again the next day.
pub const ISSUE_CALLS_PER_DAY: u32 = 6;
/// The runaway guard: more calls than this within one hour (UTC) across all repositories means
/// something loops; triage pauses until the next hour.
pub const RUNAWAY_CALLS_PER_HOUR: u32 = 500;
/// A runaway that holds this long (every hour in a row reached the bound) shows on the status
/// page; a single hour only logs.
pub const RUNAWAY_VISIBLE_SECS: i64 = 2 * 3_600;
/// The account's daily calls are this many times the repository limit.
pub const ACCOUNT_FACTOR: u32 = 3;
/// At most this many issues are triaged per repository and poll, so a burst of new issues
/// spreads over a few polls instead of holding up the classifier.
pub const MAX_PER_PASS: usize = 4;
/// Of those, at most this many come from the older issues ([`pass`], "Older issues").
pub const BACKLOG_PER_PASS: usize = 2;
/// The older issues take at most this share (percent) of a day's calls; the rest stays for the
/// issues that come during the day.
pub const BACKLOG_SHARE_PERCENT: u32 = 75;

/// Log event names (`docs/logging.md`, "Triage"). Lines carry the issue key, the agent, the
/// model and token counts, never the issue text or the model's answer.
pub mod event {
    /// One call to the agent (`agent`, `model`, `attempt`, `input_tokens`, `cached_tokens`,
    /// `output_tokens`, `cost_usd`, `ms`).
    pub const CALL: &str = "triage.call";
    /// An issue was triaged (`type`, `priority`, `size`, `ui`, `readiness`, `labels`,
    /// `dependencies`, `duplicate`, `question_id`).
    pub const DONE: &str = "triage.done";
    /// The answer broke the schema (`attempt`, `reason`); one retry follows.
    pub const INVALID: &str = "triage.invalid";
    /// Triage gave up on this text (`reason`): two invalid answers.
    pub const FAILED: &str = "triage.failed";
    /// The agent could not be called (`agent`, `reason`); the pass stops, the issue is tried
    /// again in a later poll.
    pub const CALL_FAILED: &str = "triage.call_failed";
    /// An issue was passed over (`reason`: `closed`, `pull`, `ours`, `labelled`, `busy`,
    /// `backlog`); debug level.
    pub const SKIPPED: &str = "triage.skipped";
    /// Today's calls of the repository or account are used up (`limit`).
    pub const BUDGET_EXHAUSTED: &str = "triage.budget_exhausted";
    /// No agent is installed or every one is at its usage limit.
    pub const NO_AGENT: &str = "triage.no_agent";
    /// Triage started on a repository: its open issues were read as the baseline (`issues`).
    pub const BASELINE: &str = "triage.baseline";
    /// A person answered a duplicate question (`verdict`: `duplicate`, `not_duplicate`,
    /// `merge`; `of`).
    pub const DUPLICATE_ANSWERED: &str = "triage.duplicate_answered";
    /// A forge write of triage failed (`step`, `error`); the rest goes on. With `step` = `store`
    /// the state file could not be written: no call starts until it can.
    pub const WRITE_FAILED: &str = "triage.write_failed";
    /// The first call of a new day (UTC) in a repository, with the day's limits (`repo_limit`,
    /// `account_limit`, `backlog_limit`).
    pub const DAY: &str = "triage.day";
    /// A pass over the older issues (`checked`, `triaged`, `left`, `held`: why it stopped,
    /// `budget`, `usage`, `no_agent`, `new_issues` or empty).
    pub const BACKLOG: &str = "triage.backlog";
    /// The calls of the last hour reached [`super::RUNAWAY_CALLS_PER_HOUR`]: triage pauses
    /// until the next hour; once per hour.
    pub const RUNAWAY: &str = "triage.runaway";
    /// An issue reached [`super::ISSUE_CALLS_PER_DAY`]: passed over until the next day; once
    /// per issue and day.
    pub const REPEAT: &str = "triage.repeat";
    /// The person changed the issue's text while its call ran: the answer is dropped, the new
    /// text is triaged on the next pass.
    pub const EDITED: &str = "triage.edited";

    /// An agent's call failed for a cause that holds for every issue (`agent`, `model`,
    /// `reason`: `login`, `limit`, `model`, `unsupported`; `until`): triage passes it over until
    /// then and asks the next agent (#1407).
    pub const PASSED_OVER: &str = "triage.passed_over";

    pub const ALL: [&str; 17] = [
        CALL,
        DONE,
        INVALID,
        FAILED,
        CALL_FAILED,
        SKIPPED,
        BUDGET_EXHAUSTED,
        NO_AGENT,
        BASELINE,
        DUPLICATE_ANSWERED,
        WRITE_FAILED,
        DAY,
        BACKLOG,
        EDITED,
        RUNAWAY,
        REPEAT,
        PASSED_OVER,
    ];
}

/// The triage settings (`settings.json` → `ai.triage`). Whether a repository is triaged at all
/// is its own switch (`orchestration.json` → `repos[].triage`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TriageSettings {
    /// The triage model per agent; an empty or unknown entry runs the agent's smallest model
    /// ([`plan::current_recommended_model`]; empty for Codex by default, so it follows new
    /// models).
    pub models: WorkerModels,
    /// A task triaged as small (`size:s`) runs on the worker model one tier below the chosen one
    /// ([`plan::smaller_worker_model`]). On by default.
    pub small_task_model: bool,
    /// The optional cap on calls per repository and day ([`UNLIMITED`] by default); the account
    /// gets [`ACCOUNT_FACTOR`] times as many. Read with [`Self::cap`].
    pub daily_limit: u32,
    /// The user chose `daily_limit` in the settings. Without it a retired default
    /// ([`RETIRED_DEFAULT_LIMITS`]) reads as [`UNLIMITED`].
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub daily_limit_set: bool,
    /// The user's own rules for every repository ([`rules`]): free text, at most
    /// [`rules::MAX_RULES_CHARS`] characters, in every call after the built-in rules and winning
    /// over them where they conflict. A repository's own rules (`repos[].triage_rules`) add to
    /// them and win over them. Empty: the built-in rules alone.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rules: String,
}

/// A stored limit as it applies: `None` for no cap, else the cap (at most [`MAX_DAILY_LIMIT`]).
#[must_use]
pub fn cap_of(stored: u32, set: bool) -> Option<u32> {
    if stored == UNLIMITED || (!set && RETIRED_DEFAULT_LIMITS.contains(&stored)) {
        None
    } else {
        Some(stored.min(MAX_DAILY_LIMIT))
    }
}

impl TriageSettings {
    /// The cap on calls per repository and day; `None`: none, triage stops only at the usage
    /// threshold.
    #[must_use]
    pub fn cap(&self) -> Option<u32> {
        cap_of(self.daily_limit, self.daily_limit_set)
    }

    /// The calls the older issues may take per repository and day under a cap:
    /// [`BACKLOG_SHARE_PERCENT`] of it; `None` without one.
    #[must_use]
    pub fn backlog_cap(&self) -> Option<u32> {
        self.cap()
            .map(|cap| cap.saturating_mul(BACKLOG_SHARE_PERCENT) / 100)
    }
}

impl Default for TriageSettings {
    fn default() -> Self {
        Self {
            models: WorkerModels {
                claude_code: plan::recommended_model(AgentKind::ClaudeCode).to_owned(),
                codex: String::new(),
                gemini: plan::recommended_model(AgentKind::Gemini).to_owned(),
                ..WorkerModels::default()
            },
            small_task_model: true,
            daily_limit: UNLIMITED,
            daily_limit_set: false,
            rules: String::new(),
        }
    }
}

/// Triage's budget and its pass over the older issues, for the system line in the sessions, the
/// status bar and the status page (#1471).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detail {
    /// Unix seconds when the next day's budget starts (midnight UTC).
    pub resets_at: i64,
    /// The repositories where triage runs, in the order of the config.
    pub repos: Vec<RepoDetail>,
}

/// Triage in one repository today.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoDetail {
    /// `account/owner/repo`.
    pub repo: String,
    /// Calls today.
    pub used: u32,
    /// The cap on calls per day; absent without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Today's calls of the repository or of its account are used up: what waits goes on at
    /// `resets_at`.
    pub exhausted: bool,
    /// New or changed issues waiting.
    pub waiting: u32,
    /// Unix seconds since the first of them is first in line; 0 while none waits.
    #[serde(default)]
    pub waiting_since: i64,
    /// Why they wait (`usage`: the user's threshold, `budget`: the chosen cap, …); empty when
    /// they are next.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub held: String,
    /// The pass over the older issues; absent where it is switched off or never ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backlog: Option<store::BacklogProgress>,
}

/// Triage's line on the status page: its pulse from the store in `state_dir`, for the
/// repositories of `config` where it is switched on and the autopilot runs, with the issue a
/// call runs on now and the day's budget and older issues per repository.
#[must_use]
pub fn status(
    state_dir: &std::path::Path,
    config: &crate::orchestration::config::Config,
    settings: &TriageSettings,
    now: time::OffsetDateTime,
) -> crate::step_status::StepStatus {
    status_from_store(
        state_dir,
        config,
        settings,
        now,
        &store::Store::load(state_dir),
    )
}

/// The first status shown by the app waits for a live check of a saved Codex login fault.
pub async fn checked_status(
    state_dir: &std::path::Path,
    config: &crate::orchestration::config::Config,
    settings: &TriageSettings,
    now: time::OffsetDateTime,
) -> crate::step_status::StepStatus {
    let mut store = store::Store::load(state_dir);
    if store
        .pulse
        .fault
        .as_ref()
        .is_some_and(|f| f.detail == "login:codex")
        && config
            .repos
            .iter()
            .any(|r| r.triage && r.state.dispatches())
    {
        store.recheck_codex_login(&agent::CliAgent::new()).await;
    }
    status_from_store(state_dir, config, settings, now, &store)
}

fn status_from_store(
    state_dir: &std::path::Path,
    config: &crate::orchestration::config::Config,
    settings: &TriageSettings,
    now: time::OffsetDateTime,
    store: &store::Store,
) -> crate::step_status::StepStatus {
    let on: Vec<&crate::orchestration::config::RepoConfig> = config
        .repos
        .iter()
        .filter(|r| r.triage && r.state.dispatches())
        .collect();
    let keys: Vec<String> = on
        .iter()
        .map(|r| format!("{}/{}", r.account_id, r.full_name))
        .collect();
    let mut status = store.pulse.status(&keys);
    if on.is_empty() {
        return status;
    }
    let secs = now.unix_timestamp();
    status.current = crate::system_slots::triage_current(state_dir, secs);
    // A runaway that holds shows; a single hour only logs.
    if status.fault.is_none()
        && let Some(since) = store.pace.runaway_since(secs)
        && secs - since >= RUNAWAY_VISIBLE_SECS
    {
        status.fault = Some(crate::step_status::StepFault {
            kind: crate::step_status::FaultKind::Failing,
            detail: "runaway".into(),
            since,
        });
    }
    let day = store::day_of(now);
    let limit = settings.cap();
    let repos = on
        .iter()
        .zip(keys)
        .map(|(rule, key)| {
            let (used, in_account) = store.spent(&day, &rule.account_id, &key);
            // The one-time backfill runs without the cap (`store::Store::backfill`).
            let limit = limit.filter(|_| !store.backfill.contains(&key));
            RepoDetail {
                used,
                limit,
                exhausted: limit.is_some_and(|limit| {
                    used >= limit || in_account >= limit.saturating_mul(ACCOUNT_FACTOR)
                }),
                waiting: store.pulse.waiting.get(&key).copied().unwrap_or(0),
                waiting_since: store.pending.get(&key).map_or(0, |p| p.since),
                held: store
                    .pending
                    .get(&key)
                    .map(|p| p.held.clone())
                    .unwrap_or_default(),
                backlog: if rule.triage_backlog {
                    store.backlog.get(&key).cloned()
                } else {
                    None
                },
                repo: key,
            }
        })
        .collect();
    status.triage = Some(Detail {
        resets_at: next_day(now),
        repos,
    });
    status
}

/// Unix seconds of the next midnight UTC after `now`: when the budget starts again.
#[must_use]
pub fn next_day(now: time::OffsetDateTime) -> i64 {
    let date = now.to_offset(time::UtcOffset::UTC).date();
    date.next_day()
        .map_or(i64::MAX, |d| d.midnight().assume_utc().unix_timestamp())
}

/// The worker model for a task: `model` as chosen, or one tier smaller when the issue is small
/// (`size:s`) and the setting is on. `Some(smaller)` only when it changes.
#[must_use]
pub fn worker_model_for(
    kind: AgentKind,
    model: &str,
    labels: &[String],
    settings: &TriageSettings,
) -> Option<String> {
    if !settings.small_task_model || !plan::is_small(labels) {
        return None;
    }
    plan::smaller_worker_model(kind, model)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_default_to_the_smallest_models_and_read_old_files() {
        let s = TriageSettings::default();
        assert_eq!(s.models.claude_code, "haiku");
        assert_eq!(s.models.gemini, "flash-lite");
        assert_eq!(s.models.codex, "");
        assert!(s.small_task_model);
        let old: TriageSettings = serde_json::from_str("{}").unwrap();
        assert_eq!(old, s);
        let off: TriageSettings = serde_json::from_str(r#"{"small_task_model":false}"#).unwrap();
        assert!(!off.small_task_model);
    }

    /// No cap by default; the former defaults (25, 200) that the user never chose read as
    /// none; a chosen cap stays, cut to the highest one; "unlimited" is a choice too.
    #[test]
    fn triage_has_no_daily_cap_unless_the_user_chose_one() {
        let read = |text: &str| -> TriageSettings { serde_json::from_str(text).unwrap() };
        assert_eq!(TriageSettings::default().cap(), None);
        assert_eq!(read("{}").cap(), None);
        for retired in [25, 200, 0] {
            assert_eq!(read(&format!(r#"{{"daily_limit":{retired}}}"#)).cap(), None);
        }
        assert_eq!(read(r#"{"daily_limit":50}"#).cap(), Some(50));
        assert_eq!(read(r#"{"daily_limit":1000}"#).cap(), Some(1_000));
        assert_eq!(
            read(r#"{"daily_limit":99999}"#).cap(),
            Some(MAX_DAILY_LIMIT)
        );
        let chosen = read(r#"{"daily_limit":200,"daily_limit_set":true}"#);
        assert_eq!((chosen.cap(), chosen.backlog_cap()), (Some(200), Some(150)));
        let unlimited = read(r#"{"daily_limit":0,"daily_limit_set":true}"#);
        assert_eq!((unlimited.cap(), unlimited.backlog_cap()), (None, None));
        assert_eq!(LIMIT_CHOICES[0], UNLIMITED);
        let text = serde_json::to_string(&chosen).unwrap();
        assert!(text.contains(r#""daily_limit_set":true"#), "{text}");
        let text = serde_json::to_string(&TriageSettings::default()).unwrap();
        assert!(!text.contains("daily_limit_set"), "{text}");
    }

    /// Own rules round-trip through `settings.json`; none are not written, and normalising a
    /// hand-edited file cuts them to their limit.
    #[test]
    fn own_rules_round_trip_and_are_cut_on_normalize() {
        let none = serde_json::to_string(&TriageSettings::default()).unwrap();
        assert!(!none.contains("rules"), "{none}");
        let own = TriageSettings {
            rules: "Security findings are at least p1.".to_owned(),
            ..TriageSettings::default()
        };
        let text = serde_json::to_string(&own).unwrap();
        assert!(
            text.contains(r#""rules":"Security findings are at least p1.""#),
            "{text}"
        );
        assert_eq!(serde_json::from_str::<TriageSettings>(&text).unwrap(), own);
        let mut settings = crate::store::settings::Settings::default();
        settings.ai.triage.rules = format!("  {}\r\n", "x".repeat(rules::MAX_RULES_CHARS + 10));
        settings.normalize();
        assert_eq!(settings.ai.triage.rules, "x".repeat(rules::MAX_RULES_CHARS));
    }

    #[test]
    fn the_next_day_starts_at_midnight_utc() {
        let now = time::macros::datetime!(2026-11-19 23:30 -02:00);
        assert_eq!(
            next_day(now),
            time::macros::datetime!(2026-11-21 0:00 UTC).unix_timestamp()
        );
    }

    #[test]
    fn a_small_task_takes_the_smaller_worker_model_unless_switched_off() {
        let small = vec!["size:s".to_owned()];
        let large = vec!["size:l".to_owned()];
        let mut s = TriageSettings::default();
        assert_eq!(
            worker_model_for(AgentKind::ClaudeCode, "opus", &small, &s).as_deref(),
            Some("sonnet")
        );
        assert_eq!(
            worker_model_for(AgentKind::ClaudeCode, "opus", &large, &s),
            None
        );
        assert_eq!(
            worker_model_for(AgentKind::ClaudeCode, "opus", &[], &s),
            None
        );
        s.small_task_model = false;
        assert_eq!(
            worker_model_for(AgentKind::ClaudeCode, "opus", &small, &s),
            None
        );
    }
}
