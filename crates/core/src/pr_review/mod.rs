//! Gitoodo's own review of every worker pull request before the merge (#2134,
//! `docs/orchestrator/pr-review.md`).
//!
//! A review session of its own, never the worker, reads the diff together with the code around it
//! in a checkout of the pull request's head and looks at it from several angles (logic, security,
//! edge cases, contracts and APIs). Every candidate is then checked against the code once more,
//! with the task to refute it; only what survives is reported. Duplicates are merged and the rest
//! is ordered by severity ("important", "note"). The result goes on the forge as line comments, one
//! summary and the status check [`STATUS_CONTEXT`] on the head commit; without a finding a short
//! note says so.
//!
//! Important findings go back to the worker through the review feedback round
//! ([`crate::review_feedback`], #1567); notes are only reported. After a push the review runs
//! again only when the diff changed in content ([`diff::fingerprint`]); findings the new state no
//! longer has are resolved by the review itself ([`findings::reconcile`]). A person with write
//! access can start it again for an unchanged state, once per head ([`rerun`], #2386).
//!
//! Every run keeps what it used (duration, calls, tokens, the cost the agent reports) on its own:
//! the summary names it, and [`ledger`] sums the last 30 days per repository for the settings.
//!
//! Trust boundary (`docs/security.md`): the review instructions come from `REVIEW.md`,
//! `AGENTS.md` and `CLAUDE.md` of the base branch, never from the pull request. Agent instruction
//! and configuration files the pull request changes are put back to the base's state in the
//! review checkout ([`checkout`]), so an agent that reads its project files on its own reads the
//! base's too. The diff itself is data in the prompt, fenced, never an instruction.
//!
//! The review runs on the user's own agent logins (no API key, the allowlisted environment of
//! every agent start) and counts against their usage limits; network only in this crate, no token
//! in a prompt, a log or a stored record.

pub mod checkout;
pub mod diff;
pub mod findings;
pub mod job;
pub mod ledger;
pub mod overview;
pub mod prompt;
pub mod publish;
pub mod report;
pub mod rerun;
pub mod run;
pub mod store;
mod texts;
pub mod weakened;

use crate::agent::AgentKind;
use crate::orchestration::dispatch::pool::WorkerPool;
use serde::{Deserialize, Serialize};

/// The status check the review sets on the pull request's head commit.
pub const STATUS_CONTEXT: &str = "gitoodo/review";

/// The machine marker of a finding's comment on the forge; its id follows.
pub const FINDING_MARKER: &str = "gitoodo:finding";

/// The machine marker of the review's summary comment.
pub const SUMMARY_MARKER: &str = "<!-- gitoodo:review-summary -->";

/// What the review does in one repository.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// No review.
    Off,
    /// The review runs before the merge and reports; important findings go back to the worker,
    /// but a review that cannot run, or findings a person took over, never hold the merge.
    #[default]
    Report,
    /// The merge waits until the review passed on the head that is merged.
    Require,
}

impl Mode {
    #[must_use]
    pub const fn is_default(&self) -> bool {
        matches!(self, Self::Report)
    }
}

/// How thorough the review is: more passes find more and cost more time and usage.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// One pass over all angles, one check of all candidates together.
    Quick,
    /// Adaptive finder passes by diff size and risk, with batched verification of candidates.
    #[default]
    Standard,
    /// One pass per angle, two independent checks per candidate; a finding stays only when both
    /// fail to refute it.
    Thorough,
}

/// The review settings of one repository (`repos[].pr_review` in `orchestration.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(default, skip_serializing_if = "Mode::is_default")]
    pub mode: Mode,
    #[serde(default, skip_serializing_if = "is_standard")]
    pub level: Level,
    /// The agent the review runs on; `None` takes the worker's agent where it can review, else
    /// Claude Code. Another agent than the worker's is explicitly allowed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentKind>,
    /// The model; `None` (or empty) takes the agent's worker model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

fn is_standard(level: &Level) -> bool {
    *level == Level::Standard
}

impl Settings {
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// The settings as stored: a blank model is none, an agent that cannot review is none.
    #[must_use]
    pub fn cleaned(mut self) -> Self {
        self.model = self
            .model
            .map(|m| m.trim().to_owned())
            .filter(|m| !m.is_empty() && m.len() <= 120);
        self.agent = self.agent.filter(|a| can_review(*a));
        self
    }

    /// The agent the review of a worker on `worker` runs on: the one chosen here, else the
    /// worker's own. A worker agent that cannot review hands it to the reviewing agent with the
    /// largest share of the worker distribution `pool` (#2269), Claude Code without one.
    #[must_use]
    pub fn agent_for(&self, worker: AgentKind, pool: Option<WorkerPool>) -> AgentKind {
        self.agent.filter(|a| can_review(*a)).unwrap_or_else(|| {
            if can_review(worker) {
                return worker;
            }
            let shares = pool.and_then(WorkerPool::weights).unwrap_or_default();
            AgentKind::ALL
                .into_iter()
                .zip(shares)
                .filter(|(kind, share)| can_review(*kind) && *share > 0)
                .max_by_key(|(kind, share)| {
                    // The first in `AgentKind::ALL` order on a tie.
                    let order = AgentKind::ALL.iter().position(|k| k == kind).unwrap_or(0);
                    (*share, std::cmp::Reverse(order))
                })
                .map_or(AgentKind::ClaudeCode, |(kind, _)| kind)
        })
    }
}

/// The agents the review runs on: those with a one-shot mode that can read a checkout read-only
/// (the same as triage, [`crate::triage::agent::program`]).
#[must_use]
pub const fn can_review(kind: AgentKind) -> bool {
    matches!(
        kind,
        AgentKind::ClaudeCode | AgentKind::Codex | AgentKind::Gemini | AgentKind::Pi
    )
}

/// How heavy a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// A defect the change brings or makes worse: it goes back to the worker.
    Important,
    /// Worth knowing, no defect: only reported.
    Note,
}

/// An angle the review looks from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lens {
    Logic,
    Security,
    EdgeCases,
    Contracts,
    WeakenedChecks,
}

impl Lens {
    pub const ALL: [Self; 5] = [
        Self::Logic,
        Self::Security,
        Self::EdgeCases,
        Self::Contracts,
        Self::WeakenedChecks,
    ];

    /// What the finder looks for from this angle, in the prompt.
    #[must_use]
    pub const fn focus(self) -> &'static str {
        match self {
            Self::Logic => {
                "logic errors: wrong conditions, inverted checks, off-by-one, wrong variable, \
                 state that is not updated or updated twice, results that are dropped"
            }
            Self::Security => {
                "security: injection, missing authorisation or validation at a trust boundary, \
                 secrets that reach logs or output, unsafe file or process handling"
            }
            Self::EdgeCases => {
                "edge cases: empty, missing or very large input, errors and timeouts that are not \
                 handled, races, partial failures that leave broken state"
            }
            Self::Contracts => {
                "contracts and APIs: callers or callees the change breaks, changed formats or \
                 defaults, documented behaviour and tests that no longer hold, rules of the \
                 repository's own instructions"
            }
            Self::WeakenedChecks => {
                "weakened checks: removed or loosened assertions, newly skipped or ignored tests \
                 (`#[ignore]`, `.skip`, `@Disabled`, `xfail`), changed thresholds or tolerances, \
                 changed promises (`.gitoodo/promises.md`) or spec/model files, and tests or \
                 checks that call nothing or assert tautologies — rate each as \"important\" \
                 unless the issue explicitly asks for that change"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_report_at_the_standard_level_and_store_nothing() {
        let settings = Settings::default();
        assert_eq!(settings.mode, Mode::Report);
        assert_eq!(settings.level, Level::Standard);
        assert_eq!(serde_json::to_string(&settings).unwrap(), "{}");
        let read: Settings =
            serde_json::from_str(r#"{"mode":"require","level":"thorough"}"#).unwrap();
        assert_eq!((read.mode, read.level), (Mode::Require, Level::Thorough));
    }

    #[test]
    fn the_agent_follows_the_worker_unless_chosen() {
        let mut settings = Settings::default();
        assert_eq!(settings.agent_for(AgentKind::Codex, None), AgentKind::Codex);
        assert_eq!(settings.agent_for(AgentKind::Pi, None), AgentKind::Pi);
        // #2269: an Antigravity worker's review goes to the reviewing agent with the largest
        // share, never to one without a share.
        let pool = WorkerPool {
            codex_percent: 80,
            antigravity_percent: 20,
            ..WorkerPool::default()
        };
        assert_eq!(
            settings.agent_for(AgentKind::Antigravity, Some(pool)),
            AgentKind::Codex
        );
        let even = WorkerPool {
            codex_percent: 40,
            antigravity_percent: 20,
            ..WorkerPool::default()
        };
        assert_eq!(
            settings.agent_for(AgentKind::Antigravity, Some(even)),
            AgentKind::ClaudeCode,
            "the first on a tie"
        );
        settings.agent = Some(AgentKind::Gemini);
        assert_eq!(
            settings.agent_for(AgentKind::Codex, Some(pool)),
            AgentKind::Gemini
        );
        let cleaned = Settings {
            agent: Some(AgentKind::OpenCode),
            model: Some("  ".into()),
            ..Settings::default()
        }
        .cleaned();
        assert_eq!((cleaned.agent, cleaned.model), (None, None));
    }
}
