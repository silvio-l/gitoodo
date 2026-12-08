//! The roles of the coding agents (#2206): the orchestrator chat and the answer drafts each run on
//! the agent the settings name for them, and when that agent cannot take the chat now (not
//! installed, not signed in, or at its usage limit) on the next agent of the role's fallback
//! order. The workers have their own fallback, the worker pool's redistribution; triage follows
//! the workers. Pure: the app asks the agents and the dispatcher, this module only orders them.

use super::AgentKind;
use super::model::AgentStep;
use super::worker::StepAgents;
use crate::orchestration::dispatch::pool::{ProviderUsage, UsageWait};
use serde::{Deserialize, Serialize};

/// The fallback order per chat role, stored in `ai.fallbacks`; Pi stands in by default. An explicit empty list disables fallback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleFallbacks {
    /// After the orchestrator chat's agent; also the agent of task titles and idea interviews.
    pub chat: Vec<AgentKind>,
    /// After the agent of the answer drafts on question cards and of reply drafts.
    pub drafting: Vec<AgentKind>,
}

impl Default for RoleFallbacks {
    fn default() -> Self {
        Self {
            chat: vec![AgentKind::Pi],
            drafting: vec![AgentKind::Pi],
        }
    }
}

impl RoleFallbacks {
    /// The stored fallbacks of `step`; the workers have none here.
    #[must_use]
    pub fn get(&self, step: AgentStep) -> &[AgentKind] {
        match step {
            AgentStep::Chat => &self.chat,
            AgentStep::Drafting => &self.drafting,
            AgentStep::Orchestrator => &[],
        }
    }

    /// Every agent `step` may run on, in order: its own agent first, then its fallbacks without
    /// repeats. With `tools` only agents that call Gitoodo's MCP tools (the orchestrator chat),
    /// though the role's own agent always stays first, so its own error names it.
    #[must_use]
    pub fn order(&self, agents: &StepAgents, step: AgentStep, tools: bool) -> Vec<AgentKind> {
        let first = agents.get(step);
        let mut order = vec![first];
        for &kind in self.get(step) {
            if !order.contains(&kind) && (!tools || kind.takes_mcp()) {
                order.push(kind);
            }
        }
        order
    }

    /// Every agent `step` may run on when any ready agent should stand in as a black box (#2471):
    /// [`Self::order`] first (the role's own agent, then its configured fallbacks), then every
    /// other supported agent in [`AgentKind::ALL`] without repeats. With `tools`, only agents that
    /// call Gitoodo's MCP tools are appended (the role's own agent always stays first). An
    /// explicitly empty fallback list still disables fallback: only the role's own agent remains.
    #[must_use]
    pub fn all_candidates(
        &self,
        agents: &StepAgents,
        step: AgentStep,
        tools: bool,
    ) -> Vec<AgentKind> {
        let mut order = self.order(agents, step, tools);
        if self.get(step).is_empty() {
            return order;
        }
        for kind in AgentKind::ALL {
            if !order.contains(&kind) && (!tools || kind.takes_mcp()) {
                order.push(kind);
            }
        }
        order
    }
}

/// Whether `kind` sits at its usage limit at `now` (unix seconds), by the dispatcher's status:
/// locked, blocked, a window full or stopped at its API-key budget. An agent the dispatcher does
/// not meter is never at one.
#[must_use]
pub fn at_limit(providers: &[ProviderUsage], kind: AgentKind, now: i64) -> bool {
    providers
        .iter()
        .filter(|p| p.agent == kind && p.ready)
        .any(|p| {
            matches!(p.wait_at(now, 100, false), Some(UsageWait::Limit { .. }))
                || matches!(p.wait, Some(UsageWait::Budget { until }) if until > now)
        })
}

/// The order in which the app tries the agents of a role: those free now in the role's order,
/// then those at their limit (a chat that waits for a reset beats none).
#[must_use]
pub fn try_order(order: &[AgentKind], limited: impl Fn(AgentKind) -> bool) -> Vec<AgentKind> {
    let (free, full): (Vec<AgentKind>, Vec<AgentKind>) =
        order.iter().copied().partition(|kind| !limited(*kind));
    free.into_iter().chain(full).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agents(chat: AgentKind, drafting: AgentKind) -> StepAgents {
        StepAgents {
            chat,
            drafting,
            orchestrator: AgentKind::ClaudeCode,
        }
    }

    #[test]
    fn older_settings_get_pi_and_an_explicit_empty_order_is_respected() {
        let none: RoleFallbacks = serde_json::from_str("{}").unwrap();
        assert_eq!(none, RoleFallbacks::default());
        let step = agents(AgentKind::Codex, AgentKind::ClaudeCode);
        assert_eq!(
            none.order(&step, AgentStep::Chat, true),
            vec![AgentKind::Codex, AgentKind::Pi]
        );
        let off = RoleFallbacks {
            chat: vec![],
            drafting: vec![],
        };
        assert_eq!(
            serde_json::from_str::<RoleFallbacks>(&serde_json::to_string(&off).unwrap()).unwrap(),
            off
        );
    }

    #[test]
    fn the_order_starts_with_the_role_agent_and_drops_repeats() {
        let fallbacks: RoleFallbacks = serde_json::from_str(
            r#"{"chat":["codex","claude_code","antigravity","codex"],"drafting":["pi"]}"#,
        )
        .unwrap();
        let step = agents(AgentKind::ClaudeCode, AgentKind::Gemini);
        assert_eq!(
            fallbacks.order(&step, AgentStep::Chat, true),
            vec![
                AgentKind::ClaudeCode,
                AgentKind::Codex,
                AgentKind::Antigravity
            ]
        );
        assert_eq!(
            fallbacks.order(&step, AgentStep::Drafting, false),
            vec![AgentKind::Gemini, AgentKind::Pi]
        );
        assert_eq!(
            fallbacks.order(&step, AgentStep::Orchestrator, false),
            vec![AgentKind::ClaudeCode]
        );
    }

    #[test]
    fn pi_can_stand_in_for_the_orchestrator_chat() {
        let fallbacks = RoleFallbacks {
            chat: vec![AgentKind::Pi, AgentKind::Codex],
            drafting: Vec::new(),
        };
        let step = agents(AgentKind::ClaudeCode, AgentKind::ClaudeCode);
        assert_eq!(
            fallbacks.order(&step, AgentStep::Chat, true),
            vec![AgentKind::ClaudeCode, AgentKind::Pi, AgentKind::Codex]
        );
        assert_eq!(
            fallbacks.order(&step, AgentStep::Chat, false),
            vec![AgentKind::ClaudeCode, AgentKind::Pi, AgentKind::Codex]
        );
    }

    #[test]
    fn agents_at_their_limit_are_tried_last_in_their_order() {
        let order = [
            AgentKind::ClaudeCode,
            AgentKind::Codex,
            AgentKind::Antigravity,
            AgentKind::Gemini,
        ];
        let limited = |kind| matches!(kind, AgentKind::ClaudeCode | AgentKind::Antigravity);
        assert_eq!(
            try_order(&order, limited),
            vec![
                AgentKind::Codex,
                AgentKind::Gemini,
                AgentKind::ClaudeCode,
                AgentKind::Antigravity
            ]
        );
        assert_eq!(try_order(&order, |_| false), order.to_vec());
    }

    #[test]
    fn a_locked_agent_is_at_its_limit_until_the_lock_ends() {
        let provider: ProviderUsage = serde_json::from_value(serde_json::json!({
            "agent": "codex",
            "ready": true,
            "usage": {
                "five_hour": { "percent": 40, "resets_at": 2_000 },
                "seven_day": null,
                "models": {},
                "updated_at": 900,
                "stale": false,
                "source": null
            },
            "blocked": false,
            "locked_until": 1_500
        }))
        .unwrap();
        let providers = [provider];
        assert!(at_limit(&providers, AgentKind::Codex, 1_000));
        assert!(!at_limit(&providers, AgentKind::Codex, 1_600));
        assert!(!at_limit(&providers, AgentKind::ClaudeCode, 1_000));
    }

    #[test]
    fn a_full_window_is_a_limit_a_high_one_is_not() {
        let provider = |percent: u8| -> ProviderUsage {
            serde_json::from_value(serde_json::json!({
                "agent": "claude_code",
                "ready": true,
                "usage": {
                    "five_hour": { "percent": percent, "resets_at": 5_000 },
                    "seven_day": null,
                    "models": {},
                    "updated_at": 990,
                    "stale": false,
                    "source": null
                },
                "blocked": false,
                "locked_until": null
            }))
            .unwrap()
        };
        assert!(at_limit(&[provider(100)], AgentKind::ClaudeCode, 1_000));
        assert!(!at_limit(&[provider(95)], AgentKind::ClaudeCode, 1_000));
    }

    #[test]
    fn blackbox_candidates_include_every_other_agent_after_configured_order() {
        let none = RoleFallbacks::default();
        let step = agents(AgentKind::ClaudeCode, AgentKind::ClaudeCode);
        let all = none.all_candidates(&step, AgentStep::Chat, false);
        assert_eq!(all[0], AgentKind::ClaudeCode);
        assert!(all.contains(&AgentKind::Codex));
        assert!(all.contains(&AgentKind::Antigravity));
        assert_eq!(all.len(), AgentKind::ALL.len());

        // Configured fallbacks stay ahead of the remaining agents, without repeats.
        let configured = RoleFallbacks {
            chat: vec![AgentKind::Antigravity, AgentKind::Codex],
            drafting: Vec::new(),
        };
        let ordered = configured.all_candidates(&step, AgentStep::Chat, false);
        assert_eq!(
            &ordered[..3],
            &[
                AgentKind::ClaudeCode,
                AgentKind::Antigravity,
                AgentKind::Codex
            ]
        );
        assert_eq!(ordered.len(), AgentKind::ALL.len());

        // With tools required, only agents that call Gitoodo's tools stand in.
        let with_tools = none.all_candidates(&step, AgentStep::Chat, true);
        assert!(with_tools[1..].iter().all(|kind| kind.takes_mcp()));
        assert!(with_tools.contains(&AgentKind::Codex));
        assert!(with_tools.contains(&AgentKind::Antigravity));

        // An explicitly empty list keeps fallback off.
        let off = RoleFallbacks {
            chat: Vec::new(),
            drafting: Vec::new(),
        };
        assert_eq!(
            off.all_candidates(&step, AgentStep::Chat, false),
            vec![AgentKind::ClaudeCode]
        );
    }

    #[test]
    fn a_budget_stopped_agent_is_at_its_limit_until_reset() {
        let provider: ProviderUsage = serde_json::from_value(serde_json::json!({
            "agent": "claude_code",
            "ready": true,
            "usage": {
                "five_hour": null,
                "seven_day": null,
                "models": {},
                "updated_at": 900,
                "stale": false,
                "source": null
            },
            "blocked": false,
            "locked_until": null,
            "wait": { "kind": "budget", "until": 2_000 }
        }))
        .unwrap();
        assert!(at_limit(
            std::slice::from_ref(&provider),
            AgentKind::ClaudeCode,
            1_000
        ));
        assert!(!at_limit(&[provider], AgentKind::ClaudeCode, 2_500));
    }
}
