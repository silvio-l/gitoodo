//! What Gitoodo's own agent runs used, for the API-key budget (#1713). An agent signed in with an
//! API key is billed per token, and none of them tells Gitoodo a remaining balance. So the
//! dispatcher reads the tokens of each run it started from the agent's own session log
//! ([`logs`]: Claude Code's transcripts, Codex's session logs, Gemini CLI's chat records) and
//! keeps them per run and model in `agent-spend.json` of its state folder, together with the cost
//! Claude Code itself reports in its status line. The app prices the tokens with its price list
//! (`src/core/priceList.ts`) and projects the month against the budget the person set; nothing
//! here knows a price. Whether an agent is billed by key or by subscription is read from the
//! agent's own login files ([`billing`]); the settings can override it.
//!
//! Worker machines (satellites, #1859) read their runs with the same readers ([`read_tokens`])
//! and hand them to the main host with their report (`dispatcher_rpc::Reply::Report`), together
//! with the billing of their own logins. The main host keeps them in the same ledger, each run
//! with the machine's name and its billing there ([`RunSpend::machine`], [`RunSpend::billing`]),
//! and the machines' billing in [`Ledger::machines`].
//!
//! The file holds model names and token counts only: no prompt, no text, no key.

pub mod billing;
pub mod budget;
pub mod logs;

use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::agent::AgentKind;
use crate::agent::cleanup::Homes;
use billing::{AgentBillingInfo, Billing};

/// File in the dispatcher's state folder.
pub const FILE_NAME: &str = "agent-spend.json";
/// How long runs are kept: the running month and the whole one before it, with a margin.
pub const KEEP_MS: i64 = 70 * 86_400_000;
/// Most runs kept, the newest first.
pub const MAX_RUNS: usize = 5_000;

/// The prompt sizes from which a provider charges more per token (Claude Haiku 5.5 above 100 000
/// tokens, Gemini Pro above 200 000, OpenAI above 272 000). Tokens are kept per band, so the
/// price list can apply each model's own threshold.
pub const BANDS: [u32; 3] = [100_000, 200_000, 272_000];

/// The band of a request whose prompt (all input tokens, cached ones included) has `prompt`
/// tokens: the highest of [`BANDS`] it exceeds, else 0.
#[must_use]
pub fn band(prompt: u64) -> u32 {
    BANDS
        .iter()
        .rev()
        .find(|edge| prompt > u64::from(**edge))
        .copied()
        .unwrap_or(0)
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_zero(n: &u64) -> bool {
    *n == 0
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_zero_band(n: &u32) -> bool {
    *n == 0
}

/// Tokens of one model within one prompt-size band.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    /// The model as the agent recorded it (`claude-opus-5-5`, `gpt-6-astra`).
    pub model: String,
    /// The band ([`band`]) of the requests counted here; 0 for ordinary prompts.
    #[serde(default, skip_serializing_if = "is_zero_band")]
    pub over: u32,
    /// Input tokens read without a cache hit.
    #[serde(default)]
    pub input: u64,
    /// Output tokens, thinking and reasoning included.
    #[serde(default)]
    pub output: u64,
    /// Input tokens read from the prompt cache.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cache_read: u64,
    /// Input tokens written to a short-lived cache (Claude: 5 minutes; OpenAI: 30 minutes).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cache_write: u64,
    /// Input tokens written to Claude's one-hour cache, which costs more.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub cache_write_long: u64,
}

impl Tokens {
    fn add(&mut self, other: &Self) {
        self.input += other.input;
        self.output += other.output;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
        self.cache_write_long += other.cache_write_long;
    }

    /// No token at all.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.input == 0
            && self.output == 0
            && self.cache_read == 0
            && self.cache_write == 0
            && self.cache_write_long == 0
    }
}

/// Adds `tokens` to `list`, merged with the entry of the same model and band.
pub fn merge(list: &mut Vec<Tokens>, tokens: &Tokens) {
    if tokens.is_empty() || tokens.model.is_empty() {
        return;
    }
    match list
        .iter_mut()
        .find(|t| t.model == tokens.model && t.over == tokens.over)
    {
        Some(entry) => entry.add(tokens),
        None => list.push(tokens.clone()),
    }
}

/// What one run used so far. Also travels in the satellite protocol (`dispatcher_rpc`): a new
/// field must be optional there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunSpend {
    /// The run id of the issue attempt (#749), else the worker's key (automation sessions).
    pub run: String,
    pub agent: AgentKind,
    /// Unix milliseconds the run started.
    pub from: i64,
    /// Unix milliseconds of the last reading: the run's end once it ended.
    pub at: i64,
    #[serde(default)]
    pub tokens: Vec<Tokens>,
    /// What the agent itself reports the run cost, in millionths of a US dollar (Claude Code's
    /// status line, `cost.total_cost_usd`); it wins over any estimate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_micros: Option<u64>,
    /// The worker machine the run ran on, by its name in the main host's settings (#1859);
    /// absent for a run on the main host itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// How the agent's login there was billed when the run was read (#1859): set for runs on a
    /// worker machine, whose login may differ from the main host's; absent for the main host's
    /// own runs, which follow its billing setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing: Option<Billing>,
}

/// A worker machine the main host uses, with the billing of its agents' logins (#1859).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachineBilling {
    /// Its name in the main host's settings.
    pub name: String,
    /// What its logins tell, per agent; `None` while it reports none: an older build that
    /// reports no spend either, so its runs are missing from the budget until it is updated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing: Option<Vec<AgentBillingInfo>>,
}

/// The runs the dispatcher recorded, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ledger {
    #[serde(default)]
    pub runs: Vec<RunSpend>,
    /// The worker machines as last seen (#1859), by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub machines: Vec<MachineBilling>,
}

impl Ledger {
    /// Records `spend`, replacing an earlier reading of the same run, so a reading a worker
    /// machine reports twice counts once; a reading older than the one kept changes nothing. A
    /// run without any token and without a cost is left out (it never reached a model, or its
    /// log is gone).
    pub fn record(&mut self, spend: RunSpend) {
        let empty = spend.tokens.is_empty() && spend.cost_micros.is_none();
        match self
            .runs
            .iter()
            .position(|r| r.run == spend.run && r.agent == spend.agent)
        {
            // A later reading never loses what an earlier one saw (a log removed in between).
            Some(at) if empty => self.runs[at].at = self.runs[at].at.max(spend.at),
            Some(at) if self.runs[at].at > spend.at => {}
            Some(at) => self.runs[at] = spend,
            None if empty => {}
            None => self.runs.push(spend),
        }
    }

    /// Drops runs older than [`KEEP_MS`] before `now` and caps the list, the newest kept.
    pub fn prune(&mut self, now: i64) {
        let cutoff = now - KEEP_MS;
        self.runs.retain(|r| r.at >= cutoff);
        self.runs.sort_by_key(|r| r.at);
        let extra = self.runs.len().saturating_sub(MAX_RUNS);
        self.runs.drain(..extra);
    }
}

/// The tokens `agent`'s session logs in `worktree` hold since `from` (unix milliseconds), read
/// with the agent's own reader ([`logs`]); none without the agent's home folder.
#[must_use]
pub fn read_tokens(agent: AgentKind, homes: &Homes, worktree: &Path, from: i64) -> Vec<Tokens> {
    homes.of(agent).map_or_else(Vec::new, |home| match agent {
        AgentKind::ClaudeCode => logs::claude(home, worktree, from),
        AgentKind::Codex => logs::codex(home, worktree, from),
        AgentKind::Gemini => logs::gemini(home, worktree, from),
        AgentKind::Antigravity => logs::antigravity(home, worktree, from),
        AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp => Vec::new(),
    })
}

/// The ledger in `state_dir`; a missing or broken file is empty.
#[must_use]
pub fn load(state_dir: &Path) -> Ledger {
    std::fs::read(state_dir.join(FILE_NAME))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Writes `ledger` to `state_dir`.
///
/// # Errors
/// The file cannot be written.
pub fn save(state_dir: &Path, ledger: &Ledger) -> std::io::Result<()> {
    crate::hygiene::status::write(&state_dir.join(FILE_NAME), ledger)
}

/// Claude Code's own cost of a session from its status line JSON (`cost.total_cost_usd`), in
/// millionths of a US dollar; `None` when it is missing, negative or not a number.
#[must_use]
pub fn status_line_cost(json: &str) -> Option<u64> {
    let root: serde_json::Value = serde_json::from_str(json).ok()?;
    let usd = root.get("cost")?.get("total_cost_usd")?.as_f64()?;
    if !usd.is_finite() || usd < 0.0 {
        return None;
    }
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "finite, not negative, and far below u64::MAX for any real cost"
    )]
    Some((usd * 1_000_000.0).round() as u64)
}

/// The cost of one worker's Claude Code sessions: each process reports its own running total,
/// which starts again at a restart, so the totals of earlier processes are kept.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CostTrack {
    /// The finished processes.
    done: u64,
    /// The running process's last total.
    current: u64,
}

impl CostTrack {
    /// A new status line total `micros`; a smaller one than before is a new process.
    pub const fn report(&mut self, micros: u64) {
        if micros < self.current {
            self.done += self.current;
        }
        self.current = micros;
    }

    #[must_use]
    pub const fn total(&self) -> u64 {
        self.done + self.current
    }
}

/// Settings of one agent's billing (#1713): how it is billed and the budget for its API key.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentBilling {
    pub mode: BillingMode,
    /// The monthly budget in US cents; `None` (or 0) = no budget.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget_cents: Option<u64>,
    /// Start no new run once the month's runs cost the budget (#2373, [`budget`]).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stop_at_budget: bool,
    /// When the person resumed the agent past its budget (unix milliseconds): the stop is off
    /// for the rest of that calendar month.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resumed_at: Option<i64>,
}

/// How an agent's login is billed, as the person set it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BillingMode {
    /// As read from the agent's login ([`billing::detect`]).
    #[default]
    Auto,
    Subscription,
    ApiKey,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(id: &str, at: i64, input: u64) -> RunSpend {
        RunSpend {
            run: id.into(),
            agent: AgentKind::Codex,
            from: at - 10,
            at,
            tokens: vec![Tokens {
                model: "gpt-6-astra".into(),
                input,
                ..Tokens::default()
            }],
            cost_micros: None,
            machine: None,
            billing: None,
        }
    }

    #[test]
    fn bands_follow_the_prompt_size() {
        assert_eq!(band(0), 0);
        assert_eq!(band(100_000), 0);
        assert_eq!(band(100_001), 100_000);
        assert_eq!(band(250_000), 200_000);
        assert_eq!(band(300_000), 272_000);
    }

    #[test]
    fn a_later_reading_replaces_the_run_and_an_empty_one_keeps_it() {
        let mut ledger = Ledger::default();
        ledger.record(run("r1", 100, 5));
        ledger.record(run("r1", 200, 9));
        assert_eq!(ledger.runs.len(), 1);
        assert_eq!(ledger.runs[0].tokens[0].input, 9);
        let mut empty = run("r1", 300, 0);
        empty.tokens.clear();
        ledger.record(empty.clone());
        assert_eq!(ledger.runs[0].tokens[0].input, 9);
        assert_eq!(ledger.runs[0].at, 300);
        empty.run = "r2".into();
        ledger.record(empty);
        assert_eq!(ledger.runs.len(), 1, "a run without tokens is not kept");
    }

    #[test]
    fn a_worker_machine_reporting_a_run_twice_counts_it_once() {
        let mut ledger = Ledger::default();
        let mut spend = run("r1", 100, 5);
        spend.machine = Some("hpbox".into());
        spend.billing = Some(Billing::ApiKey);
        ledger.record(spend.clone());
        ledger.record(spend.clone());
        assert_eq!(ledger.runs, vec![spend.clone()]);
        // A later reading of the same run replaces it.
        let mut later = run("r1", 200, 9);
        later.machine = Some("hpbox".into());
        later.billing = Some(Billing::ApiKey);
        ledger.record(later.clone());
        ledger.record(spend);
        assert_eq!(ledger.runs, vec![later], "an older report changes nothing");
    }

    #[test]
    fn a_ledger_of_an_older_build_reads_without_machines() {
        let ledger: Ledger = serde_json::from_str(
            r#"{"runs":[{"run":"r","agent":"codex","from":1,"at":2,"tokens":[]}]}"#,
        )
        .unwrap();
        assert_eq!(ledger.runs[0].machine, None);
        assert_eq!(ledger.runs[0].billing, None);
        assert!(ledger.machines.is_empty());
        let text = serde_json::to_string(&ledger).unwrap();
        assert!(!text.contains("machine") && !text.contains("billing"));
    }

    #[test]
    fn old_runs_go_and_the_newest_stay() {
        let mut ledger = Ledger::default();
        ledger.record(run("old", 0, 1));
        ledger.record(run("new", KEEP_MS + 10, 1));
        ledger.prune(KEEP_MS + 20);
        assert_eq!(ledger.runs.len(), 1);
        assert_eq!(ledger.runs[0].run, "new");
    }

    #[test]
    fn tokens_merge_per_model_and_band() {
        let mut list = Vec::new();
        let t = |model: &str, over: u32, input: u64| Tokens {
            model: model.into(),
            over,
            input,
            ..Tokens::default()
        };
        merge(&mut list, &t("a", 0, 1));
        merge(&mut list, &t("a", 0, 2));
        merge(&mut list, &t("a", 200_000, 4));
        merge(&mut list, &t("b", 0, 8));
        merge(&mut list, &t("b", 0, 0));
        merge(&mut list, &t("", 0, 3));
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].input, 3);
    }

    #[test]
    fn the_status_line_cost_counts_every_process() {
        assert_eq!(
            status_line_cost(r#"{"cost":{"total_cost_usd":1.2345678}}"#),
            Some(1_234_568)
        );
        assert_eq!(status_line_cost(r#"{"cost":{"total_cost_usd":-1}}"#), None);
        assert_eq!(status_line_cost(r#"{"rate_limits":{}}"#), None);
        let mut track = CostTrack::default();
        track.report(100);
        track.report(300);
        track.report(50);
        assert_eq!(track.total(), 350);
    }

    #[test]
    fn the_file_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()), Ledger::default());
        let mut ledger = Ledger::default();
        let mut spend = run("r", 5, 7);
        spend.cost_micros = Some(42);
        ledger.record(spend);
        save(dir.path(), &ledger).unwrap();
        assert_eq!(load(dir.path()), ledger);
    }
}
