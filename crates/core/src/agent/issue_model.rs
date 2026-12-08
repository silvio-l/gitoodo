//! Global worker rules, independent of the forge and execution machine (#2319).
//! Missing settings retain the old size rule; an explicitly empty row means the worker model.

use super::{AgentKind, AgentStep};
use serde::{Deserialize, Serialize};

/// The five editable rows of one agent. Values are model ids or aliases; blank means default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    pub size_s: String,
    pub size_m: String,
    pub size_l: String,
    pub ui: String,
    pub docs: String,
}

/// Shared by every repository. Other agents keep their configured worker model.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Table {
    pub claude_code: Rules,
    pub codex: Rules,
    pub gemini: Rules,
    pub antigravity: Rules,
}

impl Table {
    #[must_use]
    pub fn get(&self, agent: AgentKind) -> Option<&Rules> {
        match agent {
            AgentKind::ClaudeCode => Some(&self.claude_code),
            AgentKind::Codex => Some(&self.codex),
            AgentKind::Gemini => Some(&self.gemini),
            AgentKind::Antigravity => Some(&self.antigravity),
            _ => None,
        }
    }

    /// Without a stored table (#2534): when "smaller models for smaller tasks" is on, small and
    /// medium tasks take the model the agent's maker advises for them
    /// (`triage::plan::sized_worker_model`); a large task keeps the worker model.
    #[must_use]
    pub fn inherited(ai: &crate::store::settings::AiConfig) -> Self {
        use crate::triage::output::Size;
        let rows = |kind| {
            let model = super::worker::model_for(kind, &ai.models, AgentStep::Orchestrator)
                .filter(|_| ai.triage.small_task_model);
            let offered = crate::triage::plan::models(kind);
            let sized = |size| {
                model
                    .as_deref()
                    .and_then(|m| crate::triage::plan::sized_worker_model(kind, m, size, &offered))
                    .unwrap_or_default()
            };
            Rules {
                size_s: sized(Size::S),
                size_m: sized(Size::M),
                ..Rules::default()
            }
        };
        Self {
            claude_code: rows(AgentKind::ClaudeCode),
            codex: rows(AgentKind::Codex),
            gemini: rows(AgentKind::Gemini),
            antigravity: rows(AgentKind::Antigravity),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Property {
    SizeS,
    SizeM,
    SizeL,
    Ui,
    Docs,
}

impl Property {
    fn of(label: &str) -> Option<Self> {
        match label.trim().to_ascii_lowercase().as_str() {
            "size:s" | "size/s" => Some(Self::SizeS),
            "size:m" | "size/m" => Some(Self::SizeM),
            "size:l" | "size/l" => Some(Self::SizeL),
            _ if crate::triage::plan::is_ui(label) => Some(Self::Ui),
            _ if crate::triage::plan::type_of(label) == Some(crate::triage::output::Kind::Docs) => {
                Some(Self::Docs)
            }
            _ => None,
        }
    }

    fn value(self, rules: &Rules) -> &str {
        match self {
            Self::SizeS => &rules.size_s,
            Self::SizeM => &rules.size_m,
            Self::SizeL => &rules.size_l,
            Self::Ui => &rules.ui,
            Self::Docs => &rules.docs,
        }
        .trim()
    }
}

/// The source remains available even when the chosen model needs a fallback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Rule {
    Default,
    Table { properties: Vec<Property> },
    Label { label: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fallback {
    pub requested: String,
    pub reason: String,
}

/// Passed with the session, including to SSH workers and when its login changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub model: Option<String>,
    pub rule: Rule,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<Fallback>,
}

pub const ENV: &str = "GITOODO_MODEL_CHOICE";

impl Choice {
    /// Read only the non-secret choice from a launch environment.
    #[must_use]
    pub fn from_env(env: &[(String, String)]) -> Option<Self> {
        env.iter()
            .find(|(k, _)| k == ENV)
            .and_then(|(_, v)| serde_json::from_str(v).ok())
    }

    /// Keep the original source while recording a machine or runtime fallback.
    pub fn fall_back(&mut self, model: Option<String>, reason: &str) {
        self.fallback = Some(Fallback {
            requested: self.model.clone().unwrap_or_default(),
            reason: reason.into(),
        });
        self.model = model;
    }

    pub fn write_env(&self, env: &mut Vec<(String, String)>) {
        if let Ok(value) = serde_json::to_string(self) {
            env.retain(|(key, _)| key != ENV);
            env.push((ENV.into(), value));
        }
    }
}

/// Pure selection against an explicit catalogue. Unknown entries never prevent a start.
#[must_use]
pub fn select(
    kind: AgentKind,
    worker: Option<&str>,
    rules: Option<&Rules>,
    labels: &[String],
    offered: &[String],
) -> Choice {
    let default = || Choice {
        model: worker.map(str::to_owned),
        rule: Rule::Default,
        fallback: None,
    };
    let Some(rules) = rules else {
        return default();
    };
    // Stable even when the forge changes label order. Multiple explicit labels use the first
    // in lexical order; unlike table rows, explicit overrides are never combined.
    let mut overrides: Vec<_> = labels
        .iter()
        .filter(|l| l.trim().to_ascii_lowercase().starts_with("model:"))
        .collect();
    overrides.sort();
    if let Some(label) = overrides.first() {
        return requested(
            kind,
            &label.trim()[6..],
            worker,
            Rule::Label {
                label: (*label).clone(),
            },
            offered,
        );
    }
    let properties: Vec<_> = [
        Property::SizeS,
        Property::SizeM,
        Property::SizeL,
        Property::Ui,
        Property::Docs,
    ]
    .into_iter()
    .filter(|p| labels.iter().any(|l| Property::of(l) == Some(*p)))
    .filter(|p| !p.value(rules).is_empty())
    .collect();
    if properties.is_empty() {
        return default();
    }
    let rule = Rule::Table {
        properties: properties.clone(),
    };
    let mut candidates = Vec::new();
    for property in properties {
        let choice = requested(kind, property.value(rules), worker, rule.clone(), offered);
        if choice.fallback.is_some() {
            return choice;
        }
        if let Some(model) = choice.model {
            candidates.push(model);
        }
    }
    candidates.sort_by_key(|m| strength(kind, m, offered));
    Choice {
        model: candidates.pop(),
        rule,
        fallback: None,
    }
}

fn requested(
    kind: AgentKind,
    id: &str,
    worker: Option<&str>,
    rule: Rule,
    offered: &[String],
) -> Choice {
    let id = id.trim();
    match resolve(kind, id, offered) {
        Some(model) => Choice {
            model: Some(model),
            rule,
            fallback: None,
        },
        None => Choice {
            model: worker.map(str::to_owned),
            rule,
            fallback: Some(Fallback {
                requested: id.to_owned(),
                reason: "unknown_or_unavailable_model".into(),
            }),
        },
    }
}

/// Exact ids follow the catalogue where available; short names select its strongest family member.
fn resolve(kind: AgentKind, id: &str, offered: &[String]) -> Option<String> {
    if let Some(exact) = offered.iter().find(|m| m.eq_ignore_ascii_case(id)) {
        return Some(exact.clone());
    }
    // These CLIs publish family aliases, not a versioned catalogue. A well-formed exact id
    // must be checked by the CLI; the dispatcher handles a refusal with the worker model.
    // When an actual id list is supplied, it is authoritative (including removals).
    if !offered.is_empty()
        && offered
            .iter()
            .all(|m| !m.contains(|c: char| c.is_ascii_digit()))
        && exact_alias_provider_id(kind, id)
    {
        return Some(id.to_owned());
    }
    let aliases: &[&str] = match kind {
        AgentKind::ClaudeCode => &super::model::MODELS,
        AgentKind::Gemini => &super::model::GEMINI_MODELS,
        AgentKind::Codex => &["astra", "sol", "terra", "luna"],
        AgentKind::Antigravity => &[
            "opus", "sonnet", "neon", "carbon", "argon", "hydrogen", "flash",
        ],
        _ => &[],
    };
    if !aliases.contains(&id) {
        return None;
    }
    offered
        .iter()
        .filter(|m| family_in(m, id))
        .max_by_key(|m| strength(kind, m, offered))
        .cloned()
}

fn family_in(id: &str, family: &str) -> bool {
    let bounded = format!("-{id}-");
    if family == "flash" && bounded.contains("-flash-lite-") {
        return false;
    }
    bounded.contains(&format!("-{family}-"))
}

fn exact_alias_provider_id(kind: AgentKind, id: &str) -> bool {
    if !super::catalog::plain_id(id) {
        return false;
    }
    match kind {
        AgentKind::ClaudeCode => super::model::MODELS.iter().any(|family| {
            id.strip_prefix(&format!("claude-{family}-"))
                .is_some_and(|v| {
                    !v.is_empty()
                        && v.chars()
                            .all(|c| c.is_ascii_digit() || c == '-' || c == '.')
                })
        }),
        AgentKind::Gemini => id.strip_prefix("gemini-").is_some_and(|rest| {
            rest.starts_with(|c: char| c.is_ascii_digit())
                && [
                    "-pro",
                    "-flash",
                    "-flash-lite",
                    "-pro-preview",
                    "-flash-preview",
                ]
                .iter()
                .any(|s| rest.ends_with(s))
        }),
        _ => false,
    }
}

/// Family tiers take precedence over catalogue order (Codex lists Sol before Astra).
/// Antigravity uses its own family order, then effort within that family.
fn strength(kind: AgentKind, id: &str, offered: &[String]) -> (usize, Vec<u32>, usize) {
    let order = offered.len().saturating_sub(
        offered
            .iter()
            .position(|m| m == id)
            .unwrap_or(offered.len()),
    );
    if kind == AgentKind::Antigravity {
        let efforts = ["low", "medium", "high", "xhigh"];
        if let Some((family, effort)) = id.rsplit_once('-')
            && let Some(level) = efforts.iter().position(|e| *e == effort)
        {
            let first = offered
                .iter()
                .position(|m| m.rsplit_once('-').is_some_and(|(f, _)| f == family))
                .unwrap_or(offered.len());
            return (offered.len().saturating_sub(first), Vec::new(), level);
        }
        return (order, Vec::new(), 0);
    }
    let families: &[&str] = match kind {
        AgentKind::ClaudeCode => &["haiku", "sonnet", "opus"],
        AgentKind::Gemini => &["flash-lite", "flash", "pro"],
        AgentKind::Codex => &["luna", "terra", "sol", "astra"],
        _ => &[],
    };
    let tier = families.iter().position(|f| family_in(id, f)).unwrap_or(0);
    let version = id
        .split('-')
        .skip_while(|p| !p.starts_with(|c: char| c.is_ascii_digit()))
        .flat_map(|p| p.split('.'))
        .map_while(|n| n.parse().ok())
        .collect();
    (tier, version, order)
}

#[cfg(test)]
mod tests;
