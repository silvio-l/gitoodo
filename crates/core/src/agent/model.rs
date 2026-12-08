//! Model choice per agent step (#341). The user picks which model each step uses, within their
//! own subscription: the choice becomes `--model <alias>` of the user's agent CLI, never an API
//! key. Every step always runs a concrete model: there is no "CLI default" choice, a step without
//! a stored choice runs its recommended model. Claude Code's and Gemini CLI's catalogues are
//! aliases the CLI resolves to the newest model of each family; Codex's list and recommendation
//! follow the installed CLI ([`super::catalog`]), with [`CODEX_MODELS`] and [`recommended`] as the
//! built-in fallback. An unset choice always runs the current recommendation, so a new model is
//! picked up without an app update.

use super::AgentKind;
use serde::{Deserialize, Serialize};

/// The stored value of settings from before #341's concrete models: the CLI's own default. It is
/// no longer offered; reading it yields the step's [`recommended`] model.
pub const DEFAULT_MODEL: &str = "default";

/// Aliases the `claude` CLI resolves to the newest model of that family on the user's plan.
pub const MODELS: [&str; 3] = ["opus", "sonnet", "haiku"];

/// Model aliases of the Gemini CLI (`--model`), resolved by the CLI on the user's own login.
pub const GEMINI_MODELS: [&str; 3] = ["pro", "flash", "flash-lite"];

/// Model ids of Antigravity (`--model`, ACP `session/set_model`), in the order of `agy models`
/// (agy 1.5.17, 2026-11-25). Only the fallback while no list was read from the installed CLI
/// ([`super::catalog::antigravity_ids`]).
pub const ANTIGRAVITY_MODELS: [&str; 27] = [
    "gemini-4-neon-high",
    "gemini-4-neon-xhigh",
    "gemini-4-neon-medium",
    "gemini-4-neon-low",
    "gemini-4-carbon-medium",
    "gemini-4-carbon-high",
    "gemini-4-carbon-low",
    "gemini-4-argon-medium",
    "gemini-4-argon-high",
    "gemini-4-argon-low",
    "gemini-4-hydrogen-high",
    "gemini-4-hydrogen-xhigh",
    "gemini-4-hydrogen-medium",
    "gemini-4-hydrogen-low",
    "gemini-pro-orchestrator-neon",
    "gemini-pro-orchestrator",
    "gemini-pro-orchestrator-argon",
    "gemini-3.8-flash-high",
    "gemini-3.8-flash-medium",
    "gemini-3.8-flash-low",
    "claude-opus-5-5-low",
    "claude-opus-5-5-medium",
    "claude-opus-5-5-high",
    "claude-sonnet-5-5-low",
    "claude-sonnet-5-5-medium",
    "claude-sonnet-5-5-high",
    "gpt-oss-120b-medium",
];

/// Antigravity's recommendation for the chats and workers (#2431): medium thinking balances
/// quality and token use instead of defaulting to `high`.
pub const ANTIGRAVITY_STRONG: &str = "gemini-4-neon-medium";

/// Antigravity's recommendation for answer drafts and triage: fast and light on the quota.
pub const ANTIGRAVITY_FAST: &str = "gemini-3.8-flash-medium";

/// Codex model ids (`-m`), in the order of the CLI's `model/list` (codex-cli 0.169.0,
/// 2026-11-24). Only the fallback while no list was read from the installed CLI
/// ([`super::catalog`]).
pub const CODEX_MODELS: [&str; 10] = [
    "gpt-6.2-sol",
    "gpt-6.2-astra",
    "gpt-6.1-terra",
    "gpt-6.1-sol",
    "gpt-6-astra",
    "gpt-6-sol",
    "gpt-6-luna",
    "gpt-5.6-sol",
    "gpt-5.6-terra",
    "gpt-5.6-luna",
];

/// The models the settings offer for `step` when it runs on `kind` (#442): every agent offers its
/// whole catalogue in every step (Codex's chats pass it to `thread/start`).
#[must_use]
pub fn models_for(kind: AgentKind, _step: AgentStep) -> &'static [&'static str] {
    match kind {
        AgentKind::ClaudeCode => &MODELS,
        AgentKind::Gemini => &GEMINI_MODELS,
        AgentKind::Antigravity => &ANTIGRAVITY_MODELS,
        AgentKind::Codex => &CODEX_MODELS,
        // Their models come from the providers the user set up in them (#1821): the id is typed.
        AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp => &[],
    }
}

/// The built-in recommendation of a step on `kind`: the strongest model for the chat and the
/// workers, a fast and cheaper one for the answer drafts. For Codex it names the family the
/// live recommendation follows ([`super::catalog::current_recommended`]: the newest model of that
/// family the installed CLI offers). `None` for OpenCode, Pi and the ACP agent (#1821): their
/// models depend on the providers set up in them, so a step without a choice runs the agent's own
/// default model.
#[must_use]
pub const fn recommended(kind: AgentKind, step: AgentStep) -> Option<&'static str> {
    match (kind, step) {
        (AgentKind::ClaudeCode, AgentStep::Chat | AgentStep::Orchestrator) => Some("opus"),
        (AgentKind::ClaudeCode, AgentStep::Drafting) => Some("sonnet"),
        (AgentKind::Gemini, AgentStep::Chat | AgentStep::Orchestrator) => Some("pro"),
        (AgentKind::Gemini, AgentStep::Drafting) => Some("flash"),
        // Antigravity's medium-thinking flagship and its fast one, as `agy models` lists them (#2431).
        (AgentKind::Antigravity, AgentStep::Chat | AgentStep::Orchestrator) => {
            Some(ANTIGRAVITY_STRONG)
        }
        (AgentKind::Antigravity, AgentStep::Drafting) => Some(ANTIGRAVITY_FAST),
        // "Our most capable model for complex coding and professional work" in `model/list`.
        (AgentKind::Codex, AgentStep::Chat | AgentStep::Orchestrator) => Some("gpt-6.2-astra"),
        // "Fast and affordable model for easier tasks".
        (AgentKind::Codex, AgentStep::Drafting) => Some("gpt-6-luna"),
        (AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp, _) => None,
    }
}

/// Whether a stored value means "no choice": empty or the old [`DEFAULT_MODEL`].
#[must_use]
pub fn is_unset(id: &str) -> bool {
    let id = id.trim();
    id.is_empty() || id == DEFAULT_MODEL
}

/// A step of the app that runs a Claude session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStep {
    /// The orchestrator chat tab (#309).
    Chat,
    /// The question-card chat that drafts answers (#338).
    Drafting,
    /// The dispatcher's worker sessions.
    Orchestrator,
}

/// The chosen model id per step (a model of the step's agent). Stored in `ai.models`; the default
/// is the recommended Claude Code model of each step, since Claude Code is the default agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StepModels {
    pub chat: String,
    pub drafting: String,
    pub orchestrator: String,
    /// The workers' model per agent (#963): a worker may run on any agent (the worker
    /// distribution), so each agent keeps its own choice. Empty for an agent means
    /// `orchestrator` when that is one of its models, otherwise its recommended model.
    #[serde(skip_serializing_if = "WorkerModels::is_empty")]
    pub workers: WorkerModels,
}

/// The workers' model id per agent (#963); empty means not chosen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkerModels {
    pub claude_code: String,
    pub codex: String,
    pub gemini: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub antigravity: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub opencode: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub pi: String,
}

impl WorkerModels {
    /// The trimmed choice of `kind`, empty when none was made.
    #[must_use]
    pub fn get(&self, kind: AgentKind) -> &str {
        match kind {
            AgentKind::ClaudeCode => self.claude_code.trim(),
            AgentKind::Codex => self.codex.trim(),
            AgentKind::Gemini => self.gemini.trim(),
            AgentKind::Antigravity => self.antigravity.trim(),
            AgentKind::OpenCode => self.opencode.trim(),
            AgentKind::Pi => self.pi.trim(),
            // The ACP agent takes no model choice: its arguments set one if it has any.
            AgentKind::Acp => "",
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        AgentKind::ALL.iter().all(|&kind| self.get(kind).is_empty())
    }
}

impl Default for StepModels {
    fn default() -> Self {
        let d = |step| {
            recommended(AgentKind::ClaudeCode, step)
                .unwrap_or_default()
                .to_owned()
        };
        Self {
            chat: d(AgentStep::Chat),
            drafting: d(AgentStep::Drafting),
            orchestrator: d(AgentStep::Orchestrator),
            workers: WorkerModels::default(),
        }
    }
}

impl StepModels {
    /// The stored choice of `step` when it runs on `kind`: a worker takes its agent's own choice
    /// (#963) and otherwise the step's; the chats take the step's.
    #[must_use]
    pub fn choice(&self, kind: AgentKind, step: AgentStep) -> &str {
        let own = self.workers.get(kind);
        if step == AgentStep::Orchestrator && !own.is_empty() {
            own
        } else {
            self.get(step)
        }
    }

    #[must_use]
    pub fn get(&self, step: AgentStep) -> &str {
        match step {
            AgentStep::Chat => &self.chat,
            AgentStep::Drafting => &self.drafting,
            AgentStep::Orchestrator => &self.orchestrator,
        }
    }

    fn get_mut(&mut self, step: AgentStep) -> &mut String {
        match step {
            AgentStep::Chat => &mut self.chat,
            AgentStep::Drafting => &mut self.drafting,
            AgentStep::Orchestrator => &mut self.orchestrator,
        }
    }

    /// Turns an unset choice (blank, or `"default"` from before concrete models) into the empty
    /// value, which always runs the step's current recommendation; a concrete choice stays.
    pub fn normalize(&mut self) {
        for step in [
            AgentStep::Chat,
            AgentStep::Drafting,
            AgentStep::Orchestrator,
        ] {
            let stored = self.get_mut(step);
            if is_unset(stored) {
                stored.clear();
            }
        }
    }

    /// The one-time move to following recommendations (#341): a Codex choice equal to the
    /// recommendation of older builds (`gpt-6-astra` for the chat and the workers, `gpt-6-luna`
    /// for drafts) was stored by them on their own (a switch to Codex stored its recommendation),
    /// so it becomes unset and follows the current recommendation. Returns whether it changed
    /// anything.
    pub fn follow_old_codex_defaults(&mut self, agents: impl Fn(AgentStep) -> AgentKind) -> bool {
        let mut changed = false;
        for step in [
            AgentStep::Chat,
            AgentStep::Drafting,
            AgentStep::Orchestrator,
        ] {
            let stored = self.get_mut(step);
            if agents(step) == AgentKind::Codex && stored.trim() == old_codex_default(step) {
                stored.clear();
                changed = true;
            }
        }
        if self.workers.codex.trim() == old_codex_default(AgentStep::Orchestrator) {
            self.workers.codex.clear();
            changed = true;
        }
        changed
    }
}

/// The Codex recommendation of builds before the live list, per step.
#[must_use]
pub const fn old_codex_default(step: AgentStep) -> &'static str {
    match step {
        AgentStep::Drafting => "gpt-6-luna",
        AgentStep::Chat | AgentStep::Orchestrator => "gpt-6-astra",
    }
}

/// The requested model was not available, so `model` runs instead (shown as a note).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelFallback {
    pub requested: String,
    /// The model that runs instead: the step's recommended one.
    pub model: String,
}

/// What a step runs with: `model` is the `--model` value (`None` only where the agent takes no
/// model choice).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub model: Option<String>,
    pub fallback: Option<ModelFallback>,
}

/// Resolves a stored choice against the available models. Empty or `"default"` (settings from
/// before concrete models) means `recommended` without a note; an id that is not available
/// (removed, mistyped, edited by hand) falls back to `recommended` and names both.
#[must_use]
pub fn select_model(requested: &str, available: &[&str], recommended: &str) -> Selection {
    let id = requested.trim();
    if is_unset(id) {
        return Selection {
            model: Some(recommended.to_owned()),
            fallback: None,
        };
    }
    if available.contains(&id) {
        return Selection {
            model: Some(id.to_owned()),
            fallback: None,
        };
    }
    Selection {
        model: Some(recommended.to_owned()),
        fallback: Some(ModelFallback {
            requested: id.chars().take(40).collect(),
            model: recommended.to_owned(),
        }),
    }
}

/// [`select_model`] of a Claude Code step against the built-in catalogue.
#[must_use]
pub fn select_for(models: &StepModels, step: AgentStep) -> Selection {
    let fallback = recommended(AgentKind::ClaudeCode, step).unwrap_or(MODELS[0]);
    select_model(
        models.choice(AgentKind::ClaudeCode, step),
        &MODELS,
        fallback,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_and_empty_run_the_recommended_model_without_a_note() {
        for id in ["", "  ", "default"] {
            let s = select_model(id, &MODELS, "opus");
            assert_eq!(s.model.as_deref(), Some("opus"));
            assert_eq!(s.fallback, None);
        }
    }

    #[test]
    fn available_model_is_passed() {
        let s = select_model(" sonnet ", &MODELS, "opus");
        assert_eq!(s.model.as_deref(), Some("sonnet"));
        assert_eq!(s.fallback, None);
    }

    #[test]
    fn unavailable_model_falls_back_to_the_recommended_one_and_names_it() {
        let s = select_model("opus", &["sonnet"], "sonnet");
        assert_eq!(s.model.as_deref(), Some("sonnet"));
        assert_eq!(
            s.fallback,
            Some(ModelFallback {
                requested: "opus".into(),
                model: "sonnet".into(),
            })
        );
        // A value that looks like a flag is never passed on.
        let s = select_model("--dangerously-skip-permissions", &MODELS, "opus");
        assert_eq!(s.model.as_deref(), Some("opus"));
        assert!(s.fallback.is_some());
    }

    #[test]
    fn every_step_recommends_a_model_of_its_agent() {
        for step in [
            AgentStep::Chat,
            AgentStep::Drafting,
            AgentStep::Orchestrator,
        ] {
            for kind in [
                AgentKind::ClaudeCode,
                AgentKind::Gemini,
                AgentKind::Codex,
                AgentKind::Antigravity,
            ] {
                match recommended(kind, step) {
                    Some(model) => assert!(models_for(kind, step).contains(&model)),
                    None => assert!(models_for(kind, step).is_empty()),
                }
            }
        }
        let claude = |step| recommended(AgentKind::ClaudeCode, step);
        assert_eq!(claude(AgentStep::Chat), Some("opus"));
        assert_eq!(claude(AgentStep::Drafting), Some("sonnet"));
        assert_eq!(claude(AgentStep::Orchestrator), Some("opus"));
        assert_eq!(
            recommended(AgentKind::Gemini, AgentStep::Drafting),
            Some("flash")
        );
        assert_eq!(
            recommended(AgentKind::Codex, AgentStep::Orchestrator),
            Some("gpt-6.2-astra")
        );
        assert_eq!(
            recommended(AgentKind::Codex, AgentStep::Drafting),
            Some("gpt-6-luna")
        );
        assert_eq!(
            recommended(AgentKind::Antigravity, AgentStep::Chat),
            Some("gemini-4-neon-medium")
        );
        assert_eq!(
            recommended(AgentKind::Antigravity, AgentStep::Orchestrator),
            Some("gemini-4-neon-medium")
        );
        assert_eq!(
            recommended(AgentKind::Antigravity, AgentStep::Drafting),
            Some("gemini-3.8-flash-medium")
        );
    }

    #[test]
    fn old_default_choices_become_unset_and_follow_the_recommendation() {
        let mut models = StepModels {
            chat: "default".into(),
            drafting: "  ".into(),
            orchestrator: "haiku".into(),
            workers: WorkerModels::default(),
        };
        models.normalize();
        assert_eq!(models.chat, "");
        assert_eq!(models.drafting, "");
        // A concrete choice is kept.
        assert_eq!(models.orchestrator, "haiku");
        let s = select_for(&models, AgentStep::Chat);
        assert_eq!(s.model.as_deref(), Some("opus"));
        assert_eq!(s.fallback, None);
    }

    #[test]
    fn codex_choices_older_builds_stored_by_themselves_follow_once() {
        let mut models = StepModels {
            chat: "gpt-6-astra".into(),
            drafting: "gpt-6-luna".into(),
            orchestrator: "gpt-6-astra".into(),
            workers: WorkerModels {
                codex: "gpt-6-astra".into(),
                ..WorkerModels::default()
            },
        };
        // The workers' step runs on Claude Code here: its value is not Codex's.
        let agents = |step| match step {
            AgentStep::Orchestrator => AgentKind::ClaudeCode,
            _ => AgentKind::Codex,
        };
        assert!(models.follow_old_codex_defaults(agents));
        assert_eq!(models.chat, "");
        assert_eq!(models.drafting, "");
        assert_eq!(models.orchestrator, "gpt-6-astra");
        assert_eq!(models.workers.codex, "");
        // Another choice stays.
        let mut picked = StepModels {
            chat: "gpt-6-sol".into(),
            drafting: "gpt-6-astra".into(),
            ..StepModels::default()
        };
        assert!(!picked.follow_old_codex_defaults(|_| AgentKind::Codex));
        assert_eq!(picked.chat, "gpt-6-sol");
        assert_eq!(picked.drafting, "gpt-6-astra");
    }

    #[test]
    fn each_step_reads_its_own_choice() {
        let models = StepModels {
            chat: "opus".into(),
            drafting: "haiku".into(),
            orchestrator: "nope".into(),
            workers: WorkerModels::default(),
        };
        assert_eq!(
            select_for(&models, AgentStep::Chat).model.as_deref(),
            Some("opus")
        );
        assert_eq!(
            select_for(&models, AgentStep::Drafting).model.as_deref(),
            Some("haiku")
        );
        assert!(
            select_for(&models, AgentStep::Orchestrator)
                .fallback
                .is_some()
        );
        let fallback = select_for(&models, AgentStep::Orchestrator)
            .fallback
            .unwrap();
        assert_eq!(fallback.model, "opus");
        assert_eq!(StepModels::default().get(AgentStep::Chat), "opus");
        assert_eq!(StepModels::default().get(AgentStep::Drafting), "sonnet");
    }
}
