//! Per-agent command line and login file of the known ACP agents.

use crate::agent::AgentKind;
use std::ffi::OsString;

/// Arguments that put the agent into ACP mode: Gemini CLI's `--experimental-acp` (spelled `--acp`
/// where the installed version takes it, [`crate::agent::session::acp_command`]) with `model` as
/// its `--model`, OpenCode's `acp` subcommand (#1821). Codex runs its
/// app server ([`crate::agent::codex_app`]), Pi its RPC mode ([`crate::agent::pi_rpc`]); the ACP
/// agent the user configures gets only the arguments set for it.
#[must_use]
pub fn acp_args(kind: AgentKind, model: Option<&str>) -> Vec<String> {
    let mut args = Vec::new();
    match kind {
        AgentKind::Gemini => {
            args.push("--experimental-acp".to_owned());
            if let Some(model) = model {
                args.push("--model".to_owned());
                args.push(model.to_owned());
            }
        }
        // Antigravity's `acp` takes no `--model`: the session picks it (`session/set_model`).
        AgentKind::OpenCode | AgentKind::Antigravity => {
            args.push("acp".to_owned());
        }
        AgentKind::Codex | AgentKind::ClaudeCode | AgentKind::Pi | AgentKind::Acp => {}
    }
    args
}

/// OpenCode's tools that only read the web (#2062): fetching a page and searching.
pub const WEB_TOOLS: [&str; 2] = ["webfetch", "websearch"];

/// Session configuration shared by OpenCode workers and chats. Wait until a summary
/// is needed before paying for it. OpenCode sizes the free space for the selected model.
pub(crate) fn opencode_config() -> serde_json::Value {
    serde_json::json!({
        "autoupdate": false,
        "compaction": { "auto": true, "background": false }
    })
}

/// Variables an ACP agent gets on top of the allowlisted environment. OpenCode (#1821) gets inline
/// configuration merged over the user's own (`OPENCODE_CONFIG_CONTENT`): every tool denied except
/// those of the MCP servers handed over (`servers`, OpenCode names their tools
/// `<server>_<tool>`), so a chat can only write text and call Gitoodo's tools; OpenCode takes the
/// last rule that matches and does not even offer a tool denied for every pattern. With `web` (the
/// idea interview's research, #2062) its [`WEB_TOOLS`] are allowed too: they read web pages,
/// never a file of this computer. Its `acp` takes no `--model`, so the model comes the same way.
/// No credential is ever added.
#[must_use]
pub fn acp_env(
    kind: AgentKind,
    model: Option<&str>,
    servers: &[&str],
    web: bool,
) -> Vec<(OsString, OsString)> {
    if kind != AgentKind::OpenCode {
        return Vec::new();
    }
    let mut permission = serde_json::Map::new();
    permission.insert("*".to_owned(), "deny".into());
    if web {
        for tool in WEB_TOOLS {
            permission.insert(tool.to_owned(), "allow".into());
        }
    }
    for server in servers {
        permission.insert(format!("{server}_*"), "allow".into());
    }
    let mut config = opencode_config();
    config["permission"] = permission.into();
    if let Some(model) = model {
        config["model"] = model.into();
    }
    vec![
        (
            OsString::from("OPENCODE_CONFIG_CONTENT"),
            OsString::from(config.to_string()),
        ),
        (
            OsString::from("OPENCODE_DISABLE_AUTOUPDATE"),
            OsString::from("1"),
        ),
    ]
}

/// The CLI's own credential file, relative to the home folder; only its existence is ever
/// checked. `None` = not cheaply knowable (Claude Code keeps it in the system keychain).
#[must_use]
pub const fn credential_file(kind: AgentKind) -> Option<&'static str> {
    match kind {
        AgentKind::Gemini => Some(".gemini/oauth_creds.json"),
        AgentKind::Codex => Some(".codex/auth.json"),
        // Antigravity keeps its login in the system keyring; the CLI itself is asked
        // (`agent::login::antigravity_check`). OpenCode and Pi also run local models without any
        // login; the ACP agent is unknown.
        AgentKind::Antigravity
        | AgentKind::ClaudeCode
        | AgentKind::OpenCode
        | AgentKind::Pi
        | AgentKind::Acp => None,
    }
}

/// One installable program of an agent: what to look for and how to name and install it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binary {
    pub program: &'static str,
    pub name: &'static str,
    pub install: &'static str,
}

/// The program of an agent: the one its workers and its chats start (Codex's chat runs
/// `codex app-server`, no adapter), and whose presence makes an agent "installed" in the settings.
#[must_use]
pub const fn worker_binary(kind: AgentKind) -> Binary {
    Binary {
        program: kind.program(),
        name: display_name(kind),
        install: install_hint(kind),
    }
}

/// How the user logs in, for the "not logged in" reason.
pub(super) const fn login_command(kind: AgentKind) -> &'static str {
    match kind {
        AgentKind::Gemini => "gemini",
        AgentKind::Antigravity => "agy",
        AgentKind::Codex => "codex login",
        AgentKind::ClaudeCode => "claude",
        AgentKind::OpenCode => "opencode auth login",
        AgentKind::Pi => "pi",
        AgentKind::Acp => "",
    }
}

pub const fn display_name(kind: AgentKind) -> &'static str {
    match kind {
        AgentKind::Gemini => "Gemini CLI",
        AgentKind::Antigravity => "Antigravity",
        AgentKind::Codex => "Codex",
        AgentKind::ClaudeCode => "Claude Code",
        AgentKind::OpenCode => "OpenCode",
        AgentKind::Pi => "Pi",
        AgentKind::Acp => "ACP agent",
    }
}

pub(crate) const fn install_hint(kind: AgentKind) -> &'static str {
    match kind {
        AgentKind::Gemini => "npm install -g @google/gemini-cli",
        // Google's own installer (antigravity.google/docs/getting-started), into `~/.local/bin`;
        // on Windows `irm https://antigravity.google/cli/install.ps1 | iex`.
        AgentKind::Antigravity if cfg!(windows) => {
            "irm https://antigravity.google/cli/install.ps1 | iex"
        }
        AgentKind::Antigravity => "curl -fsSL https://antigravity.google/cli/install.sh | bash",
        AgentKind::Codex => "npm install -g @openai/codex",
        AgentKind::ClaudeCode => "npm install -g @anthropic-ai/claude-code",
        AgentKind::OpenCode => "npm install -g @opencode/cli",
        AgentKind::Pi => "npm install -g @earendil-works/pi-coding-agent",
        // No package: the user sets the program in the dispatcher settings.
        AgentKind::Acp => "",
    }
}
