//! Weighted worker starts, not token/cost promises. Running workers are never migrated.
use super::usage::{Problem, SAVED_TRUST_SECS, STALE_AFTER_SECS, UsageStatus, Window};
use crate::agent::AgentKind;
use crate::store::fsutil::write_atomic;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// A single host's provider login. Never aggregate percentages across unrelated accounts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderUsage {
    pub agent: AgentKind,
    pub ready: bool,
    pub usage: UsageStatus,
    pub blocked: bool,
    pub locked_until: Option<i64>,
    /// Why this agent takes no new worker now (#988); absent while it does and from older
    /// dispatchers. Filled for the status the app reads, not used for placement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<UsageWait>,
    /// The login's fingerprint (`agent::login`): machines with the same one share their limits.
    /// Absent from older satellites and where the agent keeps no account id. Only a satellite's
    /// report carries it; the dispatcher's status for the app never does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<String>,
    /// The agent's share of new workers in percent, 0 where it takes none (#963): every agent
    /// is listed, with or without a share. Only the dispatcher's status for the app carries it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share: Option<u8>,
    /// Gemini CLI is signed in with a Google account, which Google no longer serves: a
    /// subscription runs on Antigravity. Only the dispatcher's status for the app carries it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub subscription_ended: bool,
}

/// The usage window that holds an agent back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitWindow {
    FiveHour,
    /// The weekly window, also a per-model weekly one.
    Week,
}

/// Why an agent takes no new worker (#988): the one fact the work area names per agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UsageWait {
    /// Not installed or not signed in; `usage.problem` says which.
    NotReady,
    /// At the threshold or at the limit; `until` is the reset (unix seconds) when known.
    Limit {
        window: Option<LimitWindow>,
        until: Option<i64>,
    },
    /// No current values yet and unknown usage is not taken as free: the query is on its way.
    Checking,
    /// The month's runs cost the agent's API-key budget and the person chose to stop there
    /// (#2373); `until` is the next month's start (unix seconds), when starts resume.
    Budget { until: i64 },
}

impl ProviderUsage {
    #[must_use]
    pub fn eligible(&self, now: i64, threshold: u8, require_known: bool) -> bool {
        self.wait_at(now, threshold, require_known).is_none()
    }

    /// Why no new worker starts with this agent at `now`, `None` when one may (#988).
    #[must_use]
    pub fn wait_at(&self, now: i64, threshold: u8, require_known: bool) -> Option<UsageWait> {
        if !self.ready {
            return Some(UsageWait::NotReady);
        }
        // An agent without a usage source (Gemini CLI without current quota figures) is held
        // back only by its lock (its own quota notice, `agent::limit_notice`, or a spent model),
        // and "unknown usage" never applies to it: there is nothing to wait for.
        if self.usage.problem == Some(Problem::Unsupported) {
            return self
                .locked_until
                .filter(|t| *t > now)
                .map(|until| UsageWait::Limit {
                    window: None,
                    until: Some(until),
                });
        }
        // Claude Code's model windows are weekly; Gemini CLI's quota per model is not (#1516),
        // so its wait names no window.
        let model_window = (self.agent != AgentKind::Gemini).then_some(LimitWindow::Week);
        let windows: Vec<(Option<LimitWindow>, &Window)> = self
            .usage
            .five_hour
            .iter()
            .map(|w| (Some(LimitWindow::FiveHour), w))
            .chain(
                self.usage
                    .seven_day
                    .iter()
                    .map(|w| (Some(LimitWindow::Week), w)),
            )
            .chain(self.usage.models.values().map(|w| (model_window, w)))
            .collect();
        let locked = self.locked_until.filter(|t| *t > now);
        if self.blocked || locked.is_some() {
            // The full window names the limit; its reset stands in when no lock end is known.
            let full = windows
                .iter()
                .filter(|(_, w)| w.effective_percent(now) >= 100)
                .max_by_key(|(_, w)| w.resets_at);
            return Some(UsageWait::Limit {
                window: full.and_then(|(kind, _)| *kind),
                until: locked.or_else(|| full.and_then(|(_, w)| w.resets_at)),
            });
        }
        // A report of this run counts for `STALE_AFTER_SECS`; one kept from the previous run for
        // `SAVED_TRUST_SECS` until this run's first own report replaces it (#988).
        let trusted = if self.usage.seeded {
            SAVED_TRUST_SECS
        } else {
            STALE_AFTER_SECS
        };
        let current = self
            .usage
            .updated_at
            .is_some_and(|t| t <= now && now - t <= trusted)
            && !windows.is_empty()
            && windows
                .iter()
                .all(|(_, w)| w.resets_at.is_none_or(|t| t > now));
        if require_known && !current {
            return Some(UsageWait::Checking);
        }
        // The binding window: the one at the threshold that frees up last.
        windows
            .iter()
            .filter(|(_, w)| w.effective_percent(now) >= threshold)
            .max_by_key(|(_, w)| w.resets_at.unwrap_or(i64::MAX))
            .map(|(kind, w)| UsageWait::Limit {
                window: *kind,
                until: w.resets_at.filter(|t| *t > now),
            })
    }
}

/// How many agents the distribution knows ([`AgentKind::ALL`]).
pub const AGENTS: usize = AgentKind::ALL.len();

/// The worker distribution over the coding agents (#963): every agent but Claude Code takes its
/// share, Claude Code the rest. Files from before an agent took part give it 0 (Gemini CLI,
/// OpenCode, Pi and the ACP agent of #1821).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorkerPool {
    pub codex_percent: u8,
    pub gemini_percent: u8,
    #[serde(skip_serializing_if = "is_zero")]
    pub antigravity_percent: u8,
    #[serde(skip_serializing_if = "is_zero")]
    pub opencode_percent: u8,
    #[serde(skip_serializing_if = "is_zero")]
    pub pi_percent: u8,
    #[serde(skip_serializing_if = "is_zero")]
    pub acp_percent: u8,
    /// Temporarily renormalize among eligible providers. Otherwise wait for the next share.
    pub redistribute: bool,
    /// Missing, stale or reset-but-not-refreshed usage is not spare capacity.
    pub pause_unknown_usage: bool,
}

impl WorkerPool {
    /// The distribution that does what a configuration without one did: every start on `agent`,
    /// and only on known usage for Codex (the old strict mode). Files from before the worker
    /// distribution became the one setting show and keep their behaviour through it.
    #[must_use]
    pub fn single(agent: AgentKind) -> Self {
        let mut pool = Self {
            codex_percent: 0,
            gemini_percent: 0,
            antigravity_percent: 0,
            opencode_percent: 0,
            pi_percent: 0,
            acp_percent: 0,
            redistribute: true,
            pause_unknown_usage: agent == AgentKind::Codex,
        };
        if let Some(slot) = pool.slot(agent) {
            *slot = 100;
        }
        pool
    }

    /// The stored share of `kind`; Claude Code has none (it takes the rest).
    fn slot(&mut self, kind: AgentKind) -> Option<&mut u8> {
        match kind {
            AgentKind::ClaudeCode => None,
            AgentKind::Codex => Some(&mut self.codex_percent),
            AgentKind::Gemini => Some(&mut self.gemini_percent),
            AgentKind::Antigravity => Some(&mut self.antigravity_percent),
            AgentKind::OpenCode => Some(&mut self.opencode_percent),
            AgentKind::Pi => Some(&mut self.pi_percent),
            AgentKind::Acp => Some(&mut self.acp_percent),
        }
    }

    /// The stored share of `kind`; `None` for Claude Code, which takes the rest.
    #[must_use]
    pub const fn percent(self, kind: AgentKind) -> Option<u8> {
        match kind {
            AgentKind::ClaudeCode => None,
            AgentKind::Codex => Some(self.codex_percent),
            AgentKind::Gemini => Some(self.gemini_percent),
            AgentKind::Antigravity => Some(self.antigravity_percent),
            AgentKind::OpenCode => Some(self.opencode_percent),
            AgentKind::Pi => Some(self.pi_percent),
            AgentKind::Acp => Some(self.acp_percent),
        }
    }

    /// Sets the share of `kind` (Claude Code: nothing to set).
    pub fn set_percent(&mut self, kind: AgentKind, percent: u8) {
        if let Some(slot) = self.slot(kind) {
            *slot = percent;
        }
    }

    /// The shares of the agents before `kind` in [`AgentKind::ALL`] order, without Claude Code:
    /// the room `kind`'s share must fit into is 100 minus this.
    #[must_use]
    pub fn taken_before(self, kind: AgentKind) -> u64 {
        AgentKind::ALL
            .iter()
            .take_while(|k| **k != kind)
            .filter_map(|k| self.percent(*k))
            .map(u64::from)
            .sum()
    }

    /// The agent with the largest share, the first in [`AgentKind::ALL`] order on a tie: the
    /// one the AI settings name as the workers' agent for readers that know only one.
    #[must_use]
    pub fn lead(self) -> AgentKind {
        let mut fallback = [0; AGENTS];
        fallback[0] = 100;
        let weights = self.weights().unwrap_or(fallback);
        let mut lead = 0;
        for (i, weight) in weights.iter().enumerate() {
            if *weight > weights[lead] {
                lead = i;
            }
        }
        AgentKind::ALL[lead]
    }

    /// The share of each agent in [`AgentKind::ALL`] order, or `None` when they exceed 100.
    #[must_use]
    pub fn weights(self) -> Option<[u8; AGENTS]> {
        let mut rest = 100u8;
        for kind in AgentKind::ALL {
            rest = rest.checked_sub(self.percent(kind).unwrap_or(0))?;
        }
        Some(AgentKind::ALL.map(|kind| self.percent(kind).unwrap_or(rest)))
    }
}

impl Default for WorkerPool {
    fn default() -> Self {
        Self {
            codex_percent: 50,
            antigravity_percent: 0,
            gemini_percent: 0,
            opencode_percent: 0,
            pi_percent: 0,
            acp_percent: 0,
            redistribute: true,
            pause_unknown_usage: true,
        }
    }
}

/// Smooth weighted round robin over [`AgentKind::ALL`]. Commit the returned state only after
/// accepting a start.
///
/// Only a change of the shares starts the turns afresh. An agent that cannot take a start (at its
/// limit, not ready, no machine for it) keeps its place while the others take turns among
/// themselves: its score stays where it was, so it takes its turn as soon as it can again, without
/// a catch-up burst (the scores always add up to 0 and stay within the total weight). A reset on
/// every change of who can start gave the agent with the largest share, and on a tie the first in
/// [`AgentKind::ALL`] order, the first turn every time, so a small share never came up while the
/// others' availability flickered. The state is kept across restarts ([`Self::load`],
/// [`Self::save`]) for the same reason.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rotation {
    /// The shares the scores belong to.
    weights: Option<[u8; AGENTS]>,
    scores: [i32; AGENTS],
}

/// The file in the state folder that keeps the rotation across restarts of the dispatcher.
pub const ROTATION_FILE: &str = "worker-rotation.json";

/// A score beyond this in a kept file is no state the rotation can reach (a hand edit, another
/// agent list): the file is ignored.
const SCORE_BOUND: i32 = 1000;

impl Rotation {
    /// The agent of the next start; `available` is per agent in [`AgentKind::ALL`] order.
    #[must_use]
    pub fn next(&mut self, pool: WorkerPool, available: [bool; AGENTS]) -> Option<AgentKind> {
        let weights = pool.weights()?;
        let eligible = if pool.redistribute {
            available
        } else {
            [true; AGENTS]
        };
        if self.weights != Some(weights) {
            self.scores = [0; AGENTS];
            self.weights = Some(weights);
        }
        let mut total = 0;
        let mut picked = None;
        for i in 0..AgentKind::ALL.len() {
            if !eligible[i] || weights[i] == 0 {
                continue;
            }
            self.scores[i] += i32::from(weights[i]);
            total += i32::from(weights[i]);
            if picked.is_none_or(|p| self.scores[i] > self.scores[p]) {
                picked = Some(i);
            }
        }
        let i = picked?;
        if !available[i] {
            return None;
        }
        self.scores[i] -= total;
        Some(AgentKind::ALL[i])
    }

    /// The rotation kept in `state_dir` ([`ROTATION_FILE`]); a fresh one when there is none or it
    /// cannot be read.
    #[must_use]
    pub fn load(state_dir: &Path) -> Self {
        std::fs::read(state_dir.join(ROTATION_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
            .filter(|r| r.scores.iter().all(|s| s.abs() <= SCORE_BOUND))
            .unwrap_or_default()
    }

    /// Keeps the rotation in `state_dir` for the next dispatcher.
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn save(&self, state_dir: &Path) -> std::io::Result<()> {
        let bytes = serde_json::to_vec(self).map_err(std::io::Error::other)?;
        write_atomic(&state_dir.join(ROTATION_FILE), &bytes).map_err(std::io::Error::other)
    }
}

/// `available` per agent in [`AgentKind::ALL`] order, from `f`.
#[must_use]
pub fn per_agent(f: impl FnMut(AgentKind) -> bool) -> [bool; AGENTS] {
    AgentKind::ALL.map(f)
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if signature"
)]
const fn is_zero(v: &u8) -> bool {
    *v == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_weights_over_starts_and_live_change() {
        let mut rotation = Rotation::default();
        for percent in [0, 20, 40, 60, 100] {
            let pool = WorkerPool {
                codex_percent: percent,
                ..WorkerPool::default()
            };
            let codex = (0..100)
                .filter(|_| rotation.next(pool, [true; AGENTS]) == Some(AgentKind::Codex))
                .count();
            assert_eq!(codex, usize::from(percent));
        }
    }

    /// The production distribution, Claude Code 40 %, Codex 40 %, Antigravity 20 %.
    fn forty_forty_twenty() -> WorkerPool {
        WorkerPool {
            codex_percent: 40,
            antigravity_percent: 20,
            ..WorkerPool::default()
        }
    }

    fn count(starts: &[AgentKind], kind: AgentKind) -> usize {
        starts.iter().filter(|k| **k == kind).count()
    }

    /// Small counts keep the ratio: every five starts hold two of Claude Code, two of Codex and
    /// one of Antigravity, and an agent at 0 % never starts.
    #[test]
    fn every_five_starts_follow_forty_forty_twenty() {
        let pool = forty_forty_twenty();
        let mut rotation = Rotation::default();
        for _ in 0..20 {
            let starts: Vec<_> = (0..5)
                .map(|_| rotation.next(pool, [true; AGENTS]).unwrap())
                .collect();
            assert_eq!(count(&starts, AgentKind::ClaudeCode), 2, "{starts:?}");
            assert_eq!(count(&starts, AgentKind::Codex), 2, "{starts:?}");
            assert_eq!(count(&starts, AgentKind::Antigravity), 1, "{starts:?}");
        }
    }

    /// Who can start changes between starts (another agent's usage turns unknown and known
    /// again, a machine fills up): the small share still gets its turns. Resetting the turns on
    /// every such change gave Claude Code every start and Antigravity none.
    #[test]
    fn a_flickering_agent_does_not_starve_a_small_share() {
        let pool = forty_forty_twenty();
        let mut rotation = Rotation::default();
        let without_codex = per_agent(|k| k != AgentKind::Codex);
        let starts: Vec<_> = (0..100)
            .map(|i| {
                let available = if i % 2 == 0 {
                    [true; AGENTS]
                } else {
                    without_codex
                };
                rotation.next(pool, available).unwrap()
            })
            .collect();
        // What Codex cannot take goes to the others in their ratio (2:1), so Antigravity gets
        // at least its own share; Codex takes its turns while it can, without catching up.
        assert!(count(&starts, AgentKind::Antigravity) >= 20, "{starts:?}");
        assert!(count(&starts, AgentKind::Codex) >= 15, "{starts:?}");
        assert!(count(&starts, AgentKind::ClaudeCode) >= 40, "{starts:?}");
        for kind in [AgentKind::Gemini, AgentKind::OpenCode, AgentKind::Pi] {
            assert_eq!(count(&starts, kind), 0);
        }
    }

    /// An agent that was not ready takes its turn as soon as it is ready again, without making up
    /// the starts it missed in a burst.
    #[test]
    fn an_agent_ready_again_takes_its_turn_without_a_burst() {
        let pool = forty_forty_twenty();
        let mut rotation = Rotation::default();
        let without = per_agent(|k| k != AgentKind::Antigravity);
        for _ in 0..50 {
            assert_ne!(rotation.next(pool, without), Some(AgentKind::Antigravity));
        }
        let starts: Vec<_> = (0..100)
            .map(|_| rotation.next(pool, [true; AGENTS]).unwrap())
            .collect();
        let first = starts
            .iter()
            .position(|k| *k == AgentKind::Antigravity)
            .unwrap();
        assert!(first < 5, "{starts:?}");
        assert!(
            count(&starts[..10], AgentKind::Antigravity) <= 3,
            "{starts:?}"
        );
        assert!(
            (19..=21).contains(&count(&starts, AgentKind::Antigravity)),
            "{starts:?}"
        );
    }

    /// The dispatcher restarts every two starts: the kept rotation goes on where it was, so the
    /// shares hold over the restarts. A fresh rotation after each restart gave the first two
    /// agents every start.
    #[test]
    fn the_rotation_survives_restarts() {
        let dir = tempfile::tempdir().unwrap();
        let pool = forty_forty_twenty();
        let mut starts = Vec::new();
        for _ in 0..50 {
            let mut rotation = Rotation::load(dir.path());
            for _ in 0..2 {
                starts.push(rotation.next(pool, [true; AGENTS]).unwrap());
            }
            rotation.save(dir.path()).unwrap();
        }
        assert_eq!(count(&starts, AgentKind::ClaudeCode), 40);
        assert_eq!(count(&starts, AgentKind::Codex), 40);
        assert_eq!(count(&starts, AgentKind::Antigravity), 20);
        // A file that is no state of the rotation starts it afresh.
        std::fs::write(
            dir.path().join(ROTATION_FILE),
            r#"{"weights":null,"scores":[5000,0,0,0,0,0,0]}"#,
        )
        .unwrap();
        assert_eq!(Rotation::load(dir.path()), Rotation::default());
        std::fs::write(dir.path().join(ROTATION_FILE), "not json").unwrap();
        assert_eq!(Rotation::load(dir.path()), Rotation::default());
    }

    /// A share changed mid-run (50/50 to 40/40/20): from the change on the new shares hold.
    #[test]
    fn a_share_change_mid_run_takes_effect_at_once() {
        let mut rotation = Rotation::default();
        let half = WorkerPool::default();
        for _ in 0..7 {
            assert_ne!(
                rotation.next(half, [true; AGENTS]),
                Some(AgentKind::Antigravity)
            );
        }
        let pool = forty_forty_twenty();
        let starts: Vec<_> = (0..100)
            .map(|_| rotation.next(pool, [true; AGENTS]).unwrap())
            .collect();
        assert_eq!(count(&starts, AgentKind::ClaudeCode), 40);
        assert_eq!(count(&starts, AgentKind::Codex), 40);
        assert_eq!(count(&starts, AgentKind::Antigravity), 20);
    }

    /// Every agent kind takes part the same way, Claude Code included: each one alone at a share
    /// next to one other gets exactly that share, and none at 0 % ever starts.
    #[test]
    fn every_agent_kind_follows_its_share_the_same_way() {
        for kind in AgentKind::ALL {
            for other in AgentKind::ALL.into_iter().filter(|o| *o != kind) {
                let mut pool = WorkerPool {
                    codex_percent: 0,
                    ..WorkerPool::default()
                };
                // Claude Code has no share to set: it takes the rest, 30 or 70 as well.
                pool.set_percent(kind, 30);
                pool.set_percent(other, 70);
                let weights = pool.weights().unwrap();
                let mut rotation = Rotation::default();
                let starts: Vec<_> = (0..100)
                    .map(|_| rotation.next(pool, [true; AGENTS]).unwrap())
                    .collect();
                for (i, agent) in AgentKind::ALL.into_iter().enumerate() {
                    assert_eq!(
                        count(&starts, agent),
                        usize::from(weights[i]),
                        "{kind:?} 30 % next to {other:?} 70 %"
                    );
                }
                assert_eq!(count(&starts, kind), 30);
            }
        }
    }

    /// Three agents side by side (#963): each gets its share, Claude Code the rest.
    #[test]
    fn every_agent_gets_its_share() {
        let pool = WorkerPool {
            codex_percent: 30,
            gemini_percent: 20,
            ..WorkerPool::default()
        };
        assert_eq!(pool.weights(), Some([50, 30, 0, 20, 0, 0, 0]));
        let mut rotation = Rotation::default();
        let starts: Vec<_> = (0..100)
            .map(|_| rotation.next(pool, [true; AGENTS]).unwrap())
            .collect();
        let count = |kind| starts.iter().filter(|k| **k == kind).count();
        assert_eq!(count(AgentKind::ClaudeCode), 50);
        assert_eq!(count(AgentKind::Codex), 30);
        assert_eq!(count(AgentKind::Gemini), 20);
        // Gemini CLI unavailable: the others share its starts.
        let only = per_agent(|k| k != AgentKind::Gemini);
        assert!((0..20).all(|_| rotation.next(pool, only) != Some(AgentKind::Gemini)));
        // Shares above 100 start nothing.
        let over = WorkerPool {
            codex_percent: 60,
            gemini_percent: 50,
            ..pool
        };
        assert_eq!(over.weights(), None);
        assert_eq!(Rotation::default().next(over, [true; AGENTS]), None);
    }

    /// A configuration without a distribution behaves like `single(agent)` (the migration of
    /// the old single choice): every start on that agent, nothing on the others, and only Codex
    /// waits for known usage.
    #[test]
    fn the_old_single_choice_is_a_pool_of_one() {
        for agent in AgentKind::ALL {
            let pool = WorkerPool::single(agent);
            assert_eq!(pool.lead(), agent);
            assert_eq!(pool.pause_unknown_usage, agent == AgentKind::Codex);
            let mut rotation = Rotation::default();
            assert!((0..10).all(|_| rotation.next(pool, [true; AGENTS]) == Some(agent)));
            // Its agent unavailable: nothing starts, as before.
            let others = per_agent(|k| k != agent);
            assert_eq!(rotation.next(pool, others), None);
        }
        let tie = WorkerPool {
            codex_percent: 50,
            gemini_percent: 0,
            ..WorkerPool::default()
        };
        assert_eq!(tie.lead(), AgentKind::ClaudeCode);
        let gemini = WorkerPool {
            codex_percent: 30,
            gemini_percent: 40,
            ..WorkerPool::default()
        };
        assert_eq!(gemini.lead(), AgentKind::Gemini);
    }

    /// Gemini CLI reports no usage: neither the threshold nor "unknown usage" holds it back.
    #[test]
    fn an_agent_without_limits_is_never_held_back_by_them() {
        use super::super::usage::Tracker;
        let mut none = Tracker::default();
        none.set_problem(Some(Problem::Unsupported));
        let mut gemini = ProviderUsage {
            subscription_ended: false,
            share: None,
            agent: AgentKind::Gemini,
            ready: true,
            usage: none.status(1000),
            blocked: false,
            locked_until: None,
            wait: None,
            login: None,
        };
        assert_eq!(gemini.wait_at(1000, 1, true), None);
        // Its own quota notice holds it until the reset it named (or the cooldown).
        gemini.locked_until = Some(5000);
        assert_eq!(
            gemini.wait_at(1000, 90, true),
            Some(UsageWait::Limit {
                window: None,
                until: Some(5000)
            })
        );
        assert_eq!(gemini.wait_at(5000, 90, true), None);
        gemini.ready = false;
        assert_eq!(gemini.wait_at(1000, 90, true), Some(UsageWait::NotReady));
    }
    #[test]
    fn outages_never_start_disabled_or_unavailable_providers() {
        let pool = WorkerPool {
            codex_percent: 60,
            ..WorkerPool::default()
        };
        let claude_only = per_agent(|k| k == AgentKind::ClaudeCode);
        let mut rotation = Rotation::default();
        for _ in 0..10 {
            assert_eq!(
                rotation.next(pool, claude_only),
                Some(AgentKind::ClaudeCode)
            );
        }
        assert_eq!(rotation.next(pool, [false; AGENTS]), None);
        assert_eq!(
            rotation.next(
                WorkerPool {
                    codex_percent: 100,
                    ..pool
                },
                claude_only
            ),
            None
        );
        assert_eq!(
            Rotation::default().next(
                WorkerPool {
                    redistribute: false,
                    ..pool
                },
                claude_only
            ),
            None
        );
    }

    #[test]
    fn missing_stale_reset_and_full_usage_are_not_free_capacity() {
        use super::super::usage::{Snapshot, Source, Tracker, Window};
        let mut tracker = Tracker::default();
        let mut provider = ProviderUsage {
            subscription_ended: false,
            share: None,
            agent: AgentKind::Codex,
            ready: true,
            usage: tracker.status(1000),
            blocked: false,
            locked_until: None,
            wait: None,
            login: None,
        };
        assert!(!provider.eligible(1000, 90, true));
        assert_eq!(provider.wait_at(1000, 90, true), Some(UsageWait::Checking));
        tracker.record(
            Snapshot {
                five_hour: Some(Window {
                    percent: 20,
                    resets_at: Some(5000),
                }),
                ..Snapshot::default()
            },
            Source::CodexAppServer,
            1000,
        );
        provider.usage = tracker.status(1000);
        assert!(provider.eligible(1000, 90, true));
        let stale = 1000 + super::super::usage::STALE_AFTER_SECS + 1;
        assert!(stale < 5000);
        assert!(!provider.eligible(stale, 90, true));
        assert!(!provider.eligible(5000, 90, true));
        provider.blocked = true;
        assert!(!provider.eligible(1000, 90, false));
        provider.blocked = false;
        assert!(!provider.eligible(1000, 20, false));
        assert_eq!(
            provider.wait_at(1000, 20, false),
            Some(UsageWait::Limit {
                window: Some(LimitWindow::FiveHour),
                until: Some(5000)
            })
        );
    }

    /// A restart (#988): the previous run's last report counts as current for a bounded time
    /// until this run's first own report, so an agent that was open starts workers at once.
    #[test]
    fn a_kept_report_counts_for_a_bounded_time_until_the_first_own_one() {
        use super::super::usage::{SAVED_TRUST_SECS, Saved, Snapshot, Source, Tracker, Window};
        let reported = 10_000;
        let week = |percent| Snapshot {
            seven_day: Some(Window {
                percent,
                resets_at: Some(reported + 5 * 86_400),
            }),
            ..Snapshot::default()
        };
        let provider = |tracker: &Tracker, now| ProviderUsage {
            subscription_ended: false,
            share: None,
            agent: AgentKind::Codex,
            ready: true,
            usage: tracker.status(now),
            blocked: false,
            locked_until: None,
            wait: None,
            login: None,
        };
        let mut open = Tracker::default();
        open.seed(Saved {
            snapshot: week(30),
            updated_at: reported,
            source: Source::CodexAppServer,
        });
        // Past the stale age of the last report: stale for the display, open for the start.
        let now = reported + super::super::usage::STALE_AFTER_SECS + 1;
        assert!(provider(&open, now).usage.stale);
        assert!(provider(&open, now).eligible(now, 90, true));
        // Beyond the bound the old file no longer stands in for real values.
        let late = reported + SAVED_TRUST_SECS + 1;
        assert_eq!(
            provider(&open, late).wait_at(late, 90, true),
            Some(UsageWait::Checking)
        );
        // The first own report replaces it, also when it says the window is full.
        open.record(week(95), Source::CodexAppServer, now);
        assert_eq!(
            provider(&open, now + 1).wait_at(now + 1, 90, true),
            Some(UsageWait::Limit {
                window: Some(LimitWindow::Week),
                until: Some(reported + 5 * 86_400)
            })
        );
        // A kept report at the limit stays a limit.
        let mut full = Tracker::default();
        full.seed(Saved {
            snapshot: week(100),
            updated_at: reported,
            source: Source::Oauth,
        });
        assert!(!provider(&full, now).eligible(now, 90, true));
        // Not installed or blocked by the agent: named as such.
        let mut missing = provider(&open, now);
        missing.ready = false;
        assert_eq!(missing.wait_at(now, 90, true), Some(UsageWait::NotReady));
        let mut blocked = provider(&full, now);
        blocked.blocked = true;
        assert_eq!(
            blocked.wait_at(now, 90, true),
            Some(UsageWait::Limit {
                window: Some(LimitWindow::Week),
                until: Some(reported + 5 * 86_400)
            })
        );
    }
}
