//! Whether an agent's login here is billed per token (an API key) or by a subscription (#1713),
//! read from the agent's own login files. Only the kind of login is looked at: no key, token or
//! account leaves this module, and nothing is logged.
//!
//! * Claude Code (`.claude.json`): an `oauthAccount` of a Claude plan (`organizationType`
//!   `claude_…` or a `…subscription` billing type) is a subscription; a `primaryApiKey` without
//!   any `oauthAccount` is an API key. A console sign-in looks like neither: unknown.
//! * Codex (`auth.json`): `auth_mode` `chatgpt` is a subscription, `apikey` an API key; without
//!   it, ChatGPT tokens are a subscription and an `OPENAI_API_KEY` alone is an API key.
//! * Gemini CLI (`settings.json`, `security.auth.selectedType`, older files `selectedAuthType`):
//!   `gemini-api-key` and `vertex-ai` are billed per token, `oauth-personal` (a Google account)
//!   is not.
//!
//! Workers never get a key through the environment (`agent::env` drops every `*_API_KEY`), so
//! the login file is what they use. What cannot be told is `Unknown`: the settings let the person
//! say it.
//!
//! The kind is per machine (#1859): a worker machine reads its own logins with [`detect_all`] and
//! reports them to the main host with its spend (`dispatcher_rpc::Reply::Report`).

use crate::agent::AgentKind;
use crate::agent::cleanup::{AGENTS, Homes};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

/// How a login is billed, as far as its files tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Billing {
    Subscription,
    ApiKey,
    /// Also any kind a newer build knows and this one does not.
    #[serde(other)]
    Unknown,
}

/// One agent's billing on one machine, as its login files tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentBillingInfo {
    pub agent: AgentKind,
    pub detected: Billing,
}

/// The billing of every agent's login on this machine (Antigravity's is always its plan).
#[must_use]
pub fn detect_all(homes: &Homes) -> Vec<AgentBillingInfo> {
    AGENTS
        .into_iter()
        .map(|agent| AgentBillingInfo {
            agent,
            detected: detect(agent, homes),
        })
        .collect()
}

fn read(file: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.as_str().filter(|s| !s.trim().is_empty())
}

/// The billing of `agent`'s login on this machine.
#[must_use]
pub fn detect(agent: AgentKind, homes: &Homes) -> Billing {
    match agent {
        AgentKind::ClaudeCode => crate::agent::claude_trust::config_file()
            .and_then(|f| read(&f))
            .map_or(Billing::Unknown, |v| claude(&v)),
        AgentKind::Codex => homes
            .codex
            .as_deref()
            .and_then(|h| read(&h.join("auth.json")))
            .map_or(Billing::Unknown, |v| codex(&v)),
        AgentKind::Gemini => homes
            .gemini
            .as_deref()
            .and_then(|h| read(&h.join("settings.json")))
            .map_or(Billing::Unknown, |v| gemini(&v)),
        // Antigravity signs in with a Google account only (Gitoodo never gives it a key): its
        // runs count against that account's plan.
        AgentKind::Antigravity => Billing::Subscription,
        // Their providers are set up in the agent (#1821); what they bill is not read.
        AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp => Billing::Unknown,
    }
}

/// Claude Code's `.claude.json`.
#[must_use]
pub fn claude(config: &Value) -> Billing {
    match config.get("oauthAccount").filter(|a| a.is_object()) {
        Some(account) => {
            let plan = text(account, "organizationType").is_some_and(|t| t.starts_with("claude_"));
            let subscription =
                text(account, "billingType").is_some_and(|t| t.contains("subscription"));
            if plan || subscription {
                Billing::Subscription
            } else {
                Billing::Unknown
            }
        }
        None if text(config, "primaryApiKey").is_some() => Billing::ApiKey,
        None => Billing::Unknown,
    }
}

/// Codex's `auth.json`.
#[must_use]
pub fn codex(auth: &Value) -> Billing {
    match text(auth, "auth_mode")
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("chatgpt") => return Billing::Subscription,
        Some("apikey" | "api_key") => return Billing::ApiKey,
        _ => {}
    }
    if auth.get("tokens").is_some_and(Value::is_object) {
        Billing::Subscription
    } else if text(auth, "OPENAI_API_KEY").is_some() {
        Billing::ApiKey
    } else {
        Billing::Unknown
    }
}

/// Gemini CLI's `settings.json`.
#[must_use]
pub fn gemini(settings: &Value) -> Billing {
    let kind = settings
        .pointer("/security/auth/selectedType")
        .and_then(Value::as_str)
        .or_else(|| text(settings, "selectedAuthType"));
    match kind {
        Some("gemini-api-key" | "vertex-ai") => Billing::ApiKey,
        Some("oauth-personal") => Billing::Subscription,
        _ => Billing::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn claude_tells_a_plan_from_a_key() {
        let plan = json!({"oauthAccount":{"organizationType":"claude_max","billingType":"stripe_subscription"}});
        assert_eq!(claude(&plan), Billing::Subscription);
        assert_eq!(
            claude(&json!({"primaryApiKey":"sk-ant-x"})),
            Billing::ApiKey
        );
        assert_eq!(
            claude(&json!({"oauthAccount":{"organizationType":"api"}})),
            Billing::Unknown
        );
        assert_eq!(claude(&json!({})), Billing::Unknown);
    }

    #[test]
    fn codex_reads_its_auth_mode() {
        assert_eq!(
            codex(&json!({"auth_mode":"chatgpt"})),
            Billing::Subscription
        );
        assert_eq!(codex(&json!({"auth_mode":"apikey"})), Billing::ApiKey);
        assert_eq!(
            codex(&json!({"OPENAI_API_KEY":"sk-x","tokens":null})),
            Billing::ApiKey
        );
        assert_eq!(
            codex(&json!({"OPENAI_API_KEY":null,"tokens":{"id_token":"a"}})),
            Billing::Subscription
        );
        assert_eq!(codex(&json!({})), Billing::Unknown);
    }

    #[test]
    fn gemini_reads_its_auth_type_new_and_old() {
        let new = |t: &str| json!({"security":{"auth":{"selectedType":t}}});
        assert_eq!(gemini(&new("gemini-api-key")), Billing::ApiKey);
        assert_eq!(gemini(&new("vertex-ai")), Billing::ApiKey);
        assert_eq!(gemini(&new("oauth-personal")), Billing::Subscription);
        assert_eq!(
            gemini(&json!({"selectedAuthType":"gemini-api-key"})),
            Billing::ApiKey
        );
        assert_eq!(gemini(&json!({})), Billing::Unknown);
    }

    #[test]
    fn a_kind_this_build_does_not_know_reads_as_unknown() {
        let info: AgentBillingInfo =
            serde_json::from_str(r#"{"agent":"codex","detected":"prepaid_credits"}"#).unwrap();
        assert_eq!(info.detected, Billing::Unknown);
        let info: AgentBillingInfo =
            serde_json::from_str(r#"{"agent":"codex","detected":"api_key"}"#).unwrap();
        assert_eq!(info.detected, Billing::ApiKey);
    }

    #[test]
    fn missing_files_are_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let homes = Homes::in_home(dir.path());
        assert_eq!(detect(AgentKind::Codex, &homes), Billing::Unknown);
        assert_eq!(detect(AgentKind::Gemini, &homes), Billing::Unknown);
        std::fs::create_dir_all(dir.path().join(".codex")).unwrap();
        std::fs::write(
            dir.path().join(".codex/auth.json"),
            r#"{"auth_mode":"apikey","OPENAI_API_KEY":"sk-x"}"#,
        )
        .unwrap();
        assert_eq!(detect(AgentKind::Codex, &homes), Billing::ApiKey);
        let all = detect_all(&homes);
        assert_eq!(all.len(), 4);
        assert!(all.contains(&AgentBillingInfo {
            agent: AgentKind::Codex,
            detected: Billing::ApiKey
        }));
        assert!(all.contains(&AgentBillingInfo {
            agent: AgentKind::Antigravity,
            detected: Billing::Subscription
        }));
    }
}
