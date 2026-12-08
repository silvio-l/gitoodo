//! The agent of a worker step (#428): which CLI runs it, its command line and its environment.
//! Claude Code (the default) and Codex run their interactive terminal UI in the worker's terminal
//! (#934); Gemini CLI streams over ACP. Each runs under its own login, so the child
//! never sees an API key. No network here, nothing is started.

use super::acp::{AgentReadiness, readiness_at, readiness_for, worker_binary};
use super::catalog::{CodexCatalog, codex_snapshot, follow, plain_id};
use super::detect::{home_dir, search_dirs};
use super::model::{
    AgentStep, CODEX_MODELS, GEMINI_MODELS, MODELS, ModelFallback, Selection, StepModels, is_unset,
    recommended, select_for,
};
use super::{AgentKind, env, lean};
use crate::orchestration::config::WorkerPermissions;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The chosen agent per step. Stored in `ai.agents`; the default is Claude Code everywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StepAgents {
    pub chat: AgentKind,
    pub drafting: AgentKind,
    pub orchestrator: AgentKind,
}

impl Default for StepAgents {
    fn default() -> Self {
        Self {
            chat: AgentKind::ClaudeCode,
            drafting: AgentKind::ClaudeCode,
            orchestrator: AgentKind::ClaudeCode,
        }
    }
}

impl StepAgents {
    #[must_use]
    pub const fn get(&self, step: AgentStep) -> AgentKind {
        match step {
            AgentStep::Chat => self.chat,
            AgentStep::Drafting => self.drafting,
            AgentStep::Orchestrator => self.orchestrator,
        }
    }
}

/// What `step` runs with on `kind` and whether the stored choice had to be replaced. Claude models
/// stay the fixed alias list of [`select_for`]; Codex and Gemini take the user's own model id as
/// typed. A step without a choice (empty, or `"default"` from before concrete models) runs the
/// agent's current recommendation (for Codex the one that follows the CLI's list,
/// [`super::catalog`]). A value that is not a plain model id (a flag, spaces, control
/// characters), belongs to another agent's catalogue (#425, #442: the step switched agents but
/// kept its old model) or is a Codex model the CLI's list no longer offers is never passed on:
/// the recommended model runs and the fallback names it.
#[must_use]
pub fn select_for_agent(kind: AgentKind, models: &StepModels, step: AgentStep) -> Selection {
    let codex = (kind == AgentKind::Codex).then(codex_snapshot).flatten();
    select_in(kind, models, step, codex.as_ref())
}

/// [`select_for_agent`] against the Codex list `codex` (`None`: the built-in one).
#[must_use]
pub fn select_in(
    kind: AgentKind,
    models: &StepModels,
    step: AgentStep,
    codex: Option<&CodexCatalog>,
) -> Selection {
    if kind == AgentKind::ClaudeCode {
        return select_for(models, step);
    }
    if kind == AgentKind::Acp {
        // The ACP agent takes no model choice (#1821): its own arguments set one.
        return Selection {
            model: None,
            fallback: None,
        };
    }
    let id = models.choice(kind, step).trim();
    // With a list read from the CLI, a model it no longer offers is gone; the built-in list
    // decides nothing (a newer CLI may offer models it does not know).
    let gone = kind == AgentKind::Codex && codex.is_some_and(|c| !c.offers(id));
    let plain = !is_unset(id) && !foreign_model(kind, id) && plain_id(id) && !gone;
    if plain {
        return Selection {
            model: Some(id.to_owned()),
            fallback: None,
        };
    }
    let model = recommended(kind, step).map(|builtin| match codex {
        Some(catalog) => follow(&catalog.models, builtin).unwrap_or_else(|| builtin.to_owned()),
        None => builtin.to_owned(),
    });
    let fallback = match &model {
        Some(model) if !is_unset(id) => Some(ModelFallback {
            requested: id.chars().take(40).collect(),
            model: model.clone(),
        }),
        _ => None,
    };
    Selection { model, fallback }
}

/// The `--model` value of a step for `kind` ([`select_for_agent`] without the note).
#[must_use]
pub fn model_for(kind: AgentKind, models: &StepModels, step: AgentStep) -> Option<String> {
    select_for_agent(kind, models, step).model
}

/// Whether `id` is a model of an agent other than `kind`.
fn foreign_model(kind: AgentKind, id: &str) -> bool {
    let catalogues: [(AgentKind, &[&str]); 3] = [
        (AgentKind::ClaudeCode, &MODELS),
        (AgentKind::Gemini, &GEMINI_MODELS),
        (AgentKind::Codex, &CODEX_MODELS),
    ];
    catalogues
        .iter()
        .any(|(owner, ids)| *owner != kind && ids.contains(&id))
        || (kind != AgentKind::Codex
            && codex_snapshot().is_some_and(|c| c.offered().any(|m| m.id == id)))
}

/// Arguments of a headless worker run (without the program). `None` for Claude Code and Codex,
/// whose interactive sessions are built by the dispatcher ([`claude_permission_args`],
/// [`codex_args`]). Interactive Gemini workers use [`gemini_args`].
///
/// `permissions` picks the agent's mode (`docs/security.md`): unattended skips every permission
/// check; guarded keeps the agent's sandbox on and lets it write only the worktree (its working
/// directory) and `git_dir`, the clone's git directory a worktree commits into.
#[must_use]
pub fn headless_args(
    kind: AgentKind,
    model: Option<&str>,
    prompt: &str,
    permissions: WorkerPermissions,
    git_dir: Option<&Path>,
) -> Option<Vec<String>> {
    if kind != AgentKind::Gemini {
        return None;
    }
    let mut args = gemini_permission_args(permissions, git_dir);
    if let Some(model) = model {
        args.extend(["--model".to_owned(), model.to_owned()]);
    }
    args.extend(["-p".to_owned(), prompt.to_owned()]);
    Some(args)
}

/// Gemini CLI worker arguments for the ACP terminal with the repository's sub-agent switch
/// ([`lean::gemini_sub_agent_args`]) and, for a lean worker, no extensions and only the MCP
/// servers the repo allows ([`lean::gemini_args`]). The prompt stays last.
#[must_use]
pub fn gemini_args(
    model: Option<&str>,
    prompt: &str,
    permissions: WorkerPermissions,
    git_dir: Option<&Path>,
    sub_agents: bool,
    lean: Option<&[String]>,
) -> Vec<String> {
    let mut args = vec![ACP_TERMINAL.into(), "--experimental-acp".into()];
    args.extend(gemini_permission_args(permissions, git_dir));
    args.extend(lean::gemini_sub_agent_args(sub_agents));
    if let Some(servers) = lean {
        args.extend(lean::gemini_args(servers));
    }
    if let Some(model) = model {
        args.extend(["--model".to_owned(), model.to_owned()]);
    }
    args.push(prompt.to_owned());
    args
}

/// The default reasoning / thinking effort Gitoodo passes to agents with a session-only effort
/// switch (#2431): `medium` avoids burning tokens on `high` by default.
pub const DEFAULT_REASONING_EFFORT: &str = "medium";

/// Codex's session config override for medium reasoning effort (#2431), never written into the
/// user's `config.toml`.
pub const CODEX_REASONING_EFFORT_MEDIUM: &str = r#"model_reasoning_effort="medium""#;

/// Claude Code's session effort flag (`--effort medium`, #2431). Omitted for Haiku models because
/// legacy Haiku 4.5 rejects explicit effort parameters (Haiku 5.5 already defaults to medium).
#[must_use]
pub fn claude_effort_args(model: Option<&str>) -> Vec<String> {
    if model.is_some_and(|m| m.trim().to_ascii_lowercase().contains("haiku")) {
        return Vec::new();
    }
    vec!["--effort".to_owned(), DEFAULT_REASONING_EFFORT.to_owned()]
}

/// Codex's session effort override (`-c model_reasoning_effort="medium"`, #2431).
#[must_use]
pub fn codex_effort_args() -> Vec<String> {
    vec!["-c".to_owned(), CODEX_REASONING_EFFORT_MEDIUM.to_owned()]
}

/// Pi's session thinking flag (`--thinking medium`, #2431); Pi clamps it to `off` for
/// non-reasoning models.
#[must_use]
pub fn pi_effort_args() -> Vec<String> {
    vec!["--thinking".to_owned(), DEFAULT_REASONING_EFFORT.to_owned()]
}

/// Antigravity's session effort flag (`--effort medium`, #2431) when no model id is passed.
/// Explicit model ids in `agy models` already encode their thinking level (`-low`/`-medium`/
/// `-high`/`-xhigh`) or name an orchestrator model, so passing `--effort` alongside `--model`
/// would override an explicit user choice in Settings.
#[must_use]
pub fn antigravity_effort_args(model: Option<&str>) -> Vec<String> {
    if model.is_some_and(|m| !m.trim().is_empty()) {
        return Vec::new();
    }
    vec!["--effort".to_owned(), DEFAULT_REASONING_EFFORT.to_owned()]
}

/// The flag of an unattended Codex worker; [`codex_trust_args`] reads the mode from it.
const CODEX_BYPASS: &str = "--dangerously-bypass-approvals-and-sandbox";

/// The Codex features that let a session start other agents (#952): `multi_agent` (the agent
/// tools, on by default) and `multi_agent_v2` (their successor), as `codex features list` names
/// them (Codex 0.169). A worker without sub-agents runs with both off.
pub const CODEX_MULTI_AGENT_FEATURES: [&str; 2] = ["multi_agent", "multi_agent_v2"];

/// The Codex setting that also drops the multi-agent role text (`<multi_agent_role>`,
/// `<multi_agent_mode>`, about 2,700 characters) from a session's instructions (#1554): with the
/// features of [`CODEX_MULTI_AGENT_FEATURES`] off, Codex 0.162 still tells the model it may spawn
/// agents, which costs tokens on every model call and contradicts the worker's rules.
pub const CODEX_AGENTS_OFF: &str = "agents.enabled=false";

/// The Claude Code tool that starts sub-agents (#952; `Task` is its older alias).
pub const CLAUDE_SUB_AGENT_TOOL: &str = "Agent";

/// The tools a Claude Code worker is denied for its session (`--disallowed-tools …`): the
/// sub-agent tool unless the repo allows sub-agents (#952), and for a lean worker the extras of
/// [`lean::CLAUDE_EXTRA_TOOLS`]. Empty when nothing is denied. The option takes several values,
/// so the caller puts another option (not the prompt) after it.
#[must_use]
pub fn claude_denied_tools(sub_agents: bool, lean: bool) -> Vec<String> {
    let mut tools: Vec<&str> = Vec::new();
    if !sub_agents {
        tools.push(CLAUDE_SUB_AGENT_TOOL);
    }
    if lean {
        tools.extend(lean::CLAUDE_EXTRA_TOOLS);
    }
    if tools.is_empty() {
        return Vec::new();
    }
    let mut args = vec!["--disallowed-tools".to_owned()];
    args.extend(tools.into_iter().map(str::to_owned));
    args
}

/// Codex hook events and the `gitoodo hook` event each reports (#934): the end of a turn is
/// `stop`, a submitted prompt and every finished tool call are a sign of life (`activity`).
pub const CODEX_HOOKS: [(&str, &str); 3] = [
    ("Stop", "stop"),
    ("UserPromptSubmit", "activity"),
    ("PostToolUse", "activity"),
];

/// The first Codex version whose hooks know `PreToolUse` (#1441, `codex-cli 0.117.0`); hooks
/// themselves came earlier with `Stop` only. Older or unknown versions keep [`CODEX_HOOKS`].
pub const CODEX_TOOL_START_MIN: (u64, u64, u64) = (0, 117, 0);

/// The version in `codex --version` output (`codex-cli 0.169.0`, a pre-release suffix ignored).
#[must_use]
pub fn codex_version(output: &str) -> Option<(u64, u64, u64)> {
    let word = output
        .split_whitespace()
        .find(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit()))?;
    let core = word.split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    let major = parts.next()??;
    let minor = parts.next()??;
    let patch = parts.next().unwrap_or(Some(0))?;
    Some((major, minor, patch))
}

/// Whether the Codex that printed `version_output` takes a `PreToolUse` hook; `None` (the
/// version could not be read) never does, so an old or odd install starts as before.
#[must_use]
pub fn codex_takes_tool_start(version_output: Option<&str>) -> bool {
    version_output
        .and_then(codex_version)
        .is_some_and(|v| v >= CODEX_TOOL_START_MIN)
}

/// `args` with the tool-start hook (#1441) where the starting host's Codex takes it: a
/// `PreToolUse` hook next to Gitoodo's `PostToolUse` hook, calling the same `gitoodo` with
/// `hook tool-start`, so a long command keeps the worker "working" from its start. A lean
/// worker's switch-off of the user's own `PreToolUse` hook (`hooks.PreToolUse=[]`) gives way to
/// it. Arguments without Gitoodo's hooks (or `takes` false) stay as they are.
#[must_use]
pub fn with_codex_tool_start(args: &[String], takes: bool) -> Vec<String> {
    const POST: &str = "hooks.PostToolUse=";
    let ours = |a: &String| a.starts_with(POST) && a.contains(" hook activity");
    let Some(at) = args.iter().position(ours).filter(|_| takes) else {
        return args.to_vec();
    };
    let pre = args[at]
        .replacen(POST, "hooks.PreToolUse=", 1)
        .replace(" hook activity", " hook tool-start");
    let mut out = Vec::with_capacity(args.len() + 2);
    let mut i = 0;
    while i < args.len() {
        if args[i] == "-c" && args.get(i + 1).is_some_and(|v| v == "hooks.PreToolUse=[]") {
            i += 2;
            continue;
        }
        out.push(args[i].clone());
        if i == at {
            out.extend(["-c".to_owned(), pre.clone()]);
        }
        i += 1;
    }
    out
}

/// Codex hook events only newer versions know, the `gitoodo hook` event each reports and the
/// first version that has it, as Codex's release notes date them: the session's start (proof
/// that it came up) and end, a permission dialog (needs you), sub-agents (signs of life) and a
/// person's interrupt (a turn end that is theirs, [`super::hook_payload::parse`]).
pub const CODEX_VERSION_HOOKS: [(&str, &str, (u64, u64, u64)); 6] = [
    ("SessionStart", "session-start", (0, 114, 0)),
    ("PermissionRequest", "needs-you", (0, 122, 0)),
    ("SubagentStart", "activity", (0, 133, 0)),
    ("SubagentStop", "activity", (0, 133, 0)),
    ("SessionEnd", "session-end", (0, 145, 0)),
    ("Interrupt", "stop", (0, 150, 0)),
];

/// The first Codex version with `--dangerously-bypass-hook-trust` (it reviews hooks before it
/// runs them from then on); an older one refuses the unknown argument.
pub const CODEX_HOOK_TRUST_MIN: (u64, u64, u64) = (0, 131, 0);

/// `args` fitted to the starting host's Codex `version` (`None`: unreadable, as before): a
/// version before [`CODEX_HOOK_TRUST_MIN`] loses `--dangerously-bypass-hook-trust`, and each
/// hook of [`CODEX_VERSION_HOOKS`] the version knows joins Gitoodo's hooks, calling the same
/// `gitoodo` as its `PostToolUse` hook. A lean worker's switch-off of the user's own hook of
/// that event (`hooks.<Event>=[]`) gives way to it; any other setting of it is kept. Arguments
/// without Gitoodo's hooks stay as they are.
#[must_use]
pub fn with_codex_version_hooks(args: &[String], version: Option<(u64, u64, u64)>) -> Vec<String> {
    const POST: &str = "hooks.PostToolUse=";
    let Some(post) = args
        .iter()
        .find(|a| a.starts_with(POST) && a.contains(" hook activity"))
        .cloned()
    else {
        return args.to_vec();
    };
    let Some(version) = version else {
        return args.to_vec();
    };
    let new: Vec<(String, &str)> = CODEX_VERSION_HOOKS
        .iter()
        .filter(|(_, _, min)| version >= *min)
        .map(|(event, hook, _)| (format!("hooks.{event}="), *hook))
        .collect();
    let switched_off = |i: usize| {
        args[i] == "-c"
            && args
                .get(i + 1)
                .is_some_and(|v| new.iter().any(|(key, _)| *v == format!("{key}[]")))
    };
    let mut out = Vec::with_capacity(args.len() + 2 * new.len());
    let mut i = 0;
    while i < args.len() {
        if switched_off(i) {
            i += 2;
            continue;
        }
        if !(version < CODEX_HOOK_TRUST_MIN && args[i] == "--dangerously-bypass-hook-trust") {
            out.push(args[i].clone());
        }
        i += 1;
    }
    let at = out
        .iter()
        .position(|a| *a == post)
        .map_or(out.len(), |p| p + 1);
    let extra: Vec<String> = new
        .iter()
        .filter(|(key, _)| !out.iter().any(|a| a.starts_with(key.as_str())))
        .flat_map(|(key, hook)| {
            [
                "-c".to_owned(),
                post.replacen(POST, key, 1)
                    .replace(" hook activity", &format!(" hook {hook}")),
            ]
        })
        .collect();
    out.splice(at..at, extra);
    out
}

/// The first Claude Code version with both hooks that report a waiting dialog before it shows:
/// `PermissionRequest` (2.0.45) and `Elicitation` (an MCP server asks the user, 2.1.76), as the
/// agent's release notes date them. Older or unknown versions keep the `Notification` hook alone.
pub const CLAUDE_PROMPT_HOOKS_MIN: (u64, u64, u64) = (2, 1, 76);

/// Whether the Claude Code that printed `version_output` (`2.1.333 (Claude Code)`) takes the
/// hooks of [`CLAUDE_PROMPT_HOOKS_MIN`]; `None` (unreadable) never does.
#[must_use]
pub fn claude_takes_prompt_hooks(version_output: Option<&str>) -> bool {
    version_output
        .and_then(codex_version)
        .is_some_and(|v| v >= CLAUDE_PROMPT_HOOKS_MIN)
}

/// `args` with the dialog hooks where the starting host's Claude Code takes them (`takes`):
/// `PermissionRequest` and `Elicitation` call the same `gitoodo hook needs-you` as Gitoodo's
/// `Notification` hook in the `--settings` JSON, without its matcher, so a permission or an MCP
/// server's question shows as "needs you" the moment it opens. They decide nothing (the hook
/// prints nothing), the dialog shows as before. Arguments without Gitoodo's needs-you hook, with
/// these hooks already set, or `takes` false stay as they are.
#[must_use]
pub fn with_claude_prompt_hooks(args: &[String], takes: bool) -> Vec<String> {
    const EVENTS: [&str; 2] = ["PermissionRequest", "Elicitation"];
    let Some(at) = args
        .iter()
        .position(|a| a == "--settings")
        .filter(|_| takes)
    else {
        return args.to_vec();
    };
    let Some(mut settings) = args
        .get(at + 1)
        .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
    else {
        return args.to_vec();
    };
    let ours = settings
        .pointer("/hooks/Notification")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|group| group.get("hooks")?.as_array())
        .flatten()
        .find(|hook| {
            hook.get("command")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|c| c.ends_with(" hook needs-you"))
        })
        .cloned();
    let Some(hook) = ours else {
        return args.to_vec();
    };
    let Some(hooks) = settings
        .get_mut("hooks")
        .and_then(serde_json::Value::as_object_mut)
    else {
        return args.to_vec();
    };
    if EVENTS.iter().any(|e| hooks.contains_key(*e)) {
        return args.to_vec();
    }
    for event in EVENTS {
        hooks.insert(
            event.to_owned(),
            serde_json::json!([{ "hooks": [hook.clone()] }]),
        );
    }
    let mut out = args.to_vec();
    out[at + 1] = settings.to_string();
    out
}

/// Arguments of an interactive Codex worker (#934): the Codex terminal UI in the worker's
/// terminal, so the user sees the agent's own screen and can type into it, like a Claude Code
/// worker. `hook` is the quoted `gitoodo` program the hooks call (`'<exe>'`); `None` adds no
/// hooks.
///
/// - The permission and startup arguments of [`codex_permission_args`] come first.
/// - The hooks of [`CODEX_HOOKS`] report to the dispatcher (`-c hooks.<Event>=…`, nothing is
///   written to the user's Codex config); `--dangerously-bypass-hook-trust` runs them without
///   Codex's hook review, which would otherwise hold them back or ask in the terminal.
/// - The folder trust of the worktree is added where the process starts ([`codex_trust_args`]).
/// - Without `sub_agents` (#952), the features of [`CODEX_MULTI_AGENT_FEATURES`] are off for
///   this session (`-c features.<name>=false`), and so is Codex's multi-agent role text
///   ([`CODEX_AGENTS_OFF`]).
/// - `lean` (the MCP servers the repo allows) starts the worker lean ([`lean::codex_args`]); the
///   host that starts it completes that from its own Codex configuration ([`lean::for_host`]).
///   `None` keeps the user's full setup (automations).
#[must_use]
pub fn codex_args(
    model: Option<&str>,
    prompt: &str,
    permissions: WorkerPermissions,
    git_dir: Option<&Path>,
    hook: Option<&str>,
    sub_agents: bool,
    lean: Option<&[String]>,
) -> Vec<String> {
    let mut args = codex_permission_args(permissions, git_dir);
    args.extend(codex_effort_args());
    if let Some(program) = hook {
        args.extend(["--enable".to_owned(), "hooks".to_owned()]);
        args.push("--dangerously-bypass-hook-trust".to_owned());
        for (event, ours) in CODEX_HOOKS {
            let command = toml_string(&format!("{program} hook {ours}"));
            args.extend([
                "-c".to_owned(),
                format!("hooks.{event}=[{{hooks=[{{type=\"command\",command={command}}}]}}]"),
            ]);
        }
    }
    if !sub_agents {
        for feature in CODEX_MULTI_AGENT_FEATURES {
            args.extend(["-c".to_owned(), format!("features.{feature}=false")]);
        }
        args.extend(["-c".to_owned(), CODEX_AGENTS_OFF.to_owned()]);
    }
    if let Some(servers) = lean {
        args.extend(lean::codex_args(servers));
    }
    if let Some(model) = model {
        args.extend(["--model".to_owned(), model.to_owned()]);
    }
    args.extend(["--".to_owned(), prompt.to_owned()]);
    args
}

/// The folder trust of a Codex worker's worktree (#934), added on the host that starts it: an
/// unknown folder opens Codex's trust menu, which swallows the first input. The decision is
/// recorded for this session only (`-c projects={…}`, never in the user's config), under every
/// spelling of `folders` (as given and resolved, since Codex compares the resolved path).
/// Unattended (`args` carry [`CODEX_BYPASS`]) trusts the worktree like a Claude Code worker;
/// guarded records it as untrusted, so no Codex settings or hooks from the repository load.
#[must_use]
pub fn codex_trust_args(args: &[String], folders: &[PathBuf]) -> Vec<String> {
    let trusted = args.iter().any(|a| a == CODEX_BYPASS);
    codex_projects(trusted, folders)
}

/// `-c projects={…}`: Codex's folder trust for `folders` (each spelling once) for this run only;
/// nothing is written to the person's Codex config. Empty for no folders.
#[must_use]
pub fn codex_projects(trusted: bool, folders: &[PathBuf]) -> Vec<String> {
    let level = if trusted { "trusted" } else { "untrusted" };
    let mut seen: Vec<String> = Vec::new();
    for folder in folders {
        let text = folder.display().to_string();
        // Windows' verbatim prefix of a resolved path is not how Codex spells it.
        let text = text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned();
        if !text.is_empty() && !seen.contains(&text) {
            seen.push(text);
        }
    }
    if seen.is_empty() {
        return Vec::new();
    }
    let entries: Vec<String> = seen
        .iter()
        .map(|f| format!("{}={{trust_level=\"{level}\"}}", toml_string(f)))
        .collect();
    vec![
        "-c".to_owned(),
        format!("projects={{{}}}", entries.join(",")),
    ]
}

/// The permission, sandbox and startup arguments of `kind` in `permissions` mode: what every
/// worker starts with ([`claude_permission_args`], [`codex_permission_args`],
/// [`gemini_permission_args`]), and every session the person starts from Gitoodo
/// (`agent_session::agent_command`, `agent_session::task_command`), so both run under the same
/// conditions. Codex's folder trust follows the same mode ([`codex_trust_args`]).
#[must_use]
pub fn permission_args(
    kind: AgentKind,
    permissions: WorkerPermissions,
    git_dir: Option<&Path>,
) -> Vec<String> {
    match kind {
        AgentKind::ClaudeCode => claude_permission_args(permissions, git_dir),
        AgentKind::Codex => codex_permission_args(permissions, git_dir),
        AgentKind::Gemini => gemini_permission_args(permissions, git_dir),
        AgentKind::Antigravity => antigravity_permission_args(permissions, git_dir),
        AgentKind::OpenCode if permissions == WorkerPermissions::Unattended => {
            vec!["--auto".into()]
        }
        // Pi runs tools directly. --approve trusts project-local resources for this session.
        AgentKind::Pi if permissions == WorkerPermissions::Unattended => vec!["--approve".into()],
        AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp => Vec::new(),
    }
}

/// Why a guarded worker cannot start on `kind` (#1821), `None` when it can: OpenCode and Pi
/// bring no sandbox of their own that keeps writes in the worktree, and the ACP agent runs
/// guarded only through the command line an administrator set for that mode
/// ([`crate::orchestration::config::AgentPrograms::acp_guarded`]).
#[must_use]
pub fn guarded_refusal(kind: AgentKind, acp_guarded: bool) -> Option<String> {
    match kind {
        AgentKind::ClaudeCode | AgentKind::Codex | AgentKind::Gemini | AgentKind::Antigravity => {
            None
        }
        AgentKind::Acp if acp_guarded => None,
        AgentKind::Acp => Some(
            "The repository's workers run with permission checks, and no guarded start command \
             is set for the ACP agent. Set one in the dispatcher settings (a sandbox you answer \
             for), or let the other agents take this repository's workers."
                .to_owned(),
        ),
        AgentKind::OpenCode | AgentKind::Pi => Some(format!(
            "The repository's workers run with permission checks, and {} has no sandbox that \
             keeps its writes in the worktree. The other agents take this repository's workers.",
            super::acp::profile::display_name(kind)
        )),
    }
}

/// Host-side worker launch markers. Only the worker host resolves its own executable and
/// temporary extension path, including when the dispatcher runs on a different machine.
pub const ACP_TERMINAL: &str = "@gitoodo-acp-terminal@";
pub const PI_WORKER_EXTENSION: &str = "@gitoodo-pi-worker-extension@";

/// The OpenCode model is set on the ACP session, not passed as a CLI option to `opencode acp`.
#[must_use]
pub fn opencode_args(model: Option<&str>, prompt: &str) -> Vec<String> {
    vec![
        ACP_TERMINAL.into(),
        "acp".into(),
        model.unwrap_or_default().into(),
        prompt.into(),
    ]
}

/// The variables an OpenCode worker starts with (#1821), as inline configuration merged over
/// the user's own (`OPENCODE_CONFIG_CONTENT`): no self-update, `"*": "allow"` so any user `ask`
/// rules never block a headless worker, and without `sub_agents` its sub-agent tool (`task`)
/// denied afterwards (OpenCode evaluates rules in order, last match wins).
#[must_use]
pub fn opencode_env(sub_agents: bool) -> Vec<(String, String)> {
    let mut config = super::acp::profile::opencode_config();
    let mut permission = serde_json::Map::new();
    permission.insert("*".to_owned(), "allow".into());
    if !sub_agents {
        permission.insert("task".to_owned(), "deny".into());
    }
    config["permission"] = permission.into();
    vec![
        ("OPENCODE_CONFIG_CONTENT".to_owned(), config.to_string()),
        ("OPENCODE_DISABLE_AUTOUPDATE".to_owned(), "1".to_owned()),
    ]
}

/// Arguments of a Pi worker (#1821): its terminal UI with a worker-only extension to exit once settled, the worktree's
/// project files trusted (`--approve`, like a Claude Code worker trusts its folder), a lean worker
/// without the user's extensions, skills and prompt templates. Pi has no sub-agents of its own;
/// they come only from extensions. The prompt comes last, after `--`.
#[must_use]
pub fn pi_args(model: Option<&str>, prompt: &str, lean: bool) -> Vec<String> {
    let mut args = vec![
        "--extension".into(),
        PI_WORKER_EXTENSION.into(),
        "--approve".to_owned(),
        "--no-session".to_owned(),
    ];
    if lean {
        args.extend(["--no-extensions", "--no-skills", "--no-prompt-templates"].map(String::from));
    }
    args.extend(pi_effort_args());
    if let Some(model) = model {
        args.extend(["--model".to_owned(), model.to_owned()]);
    }
    args.extend(["--".to_owned(), prompt.to_owned()]);
    args
}

/// The `gitoodo` subcommand that runs an ACP agent in the worker terminal (#1821).
pub const ACP_RUN: &str = "acp-run";

/// The `gitoodo` subcommand that runs a Pi worker and shows its progress (#2477).
pub const PI_RUN: &str = "pi-run";

/// Arguments of a Pi worker through its progress wrapper (#2477): this `gitoodo` (`pi-run`)
/// starts `program` with `args` ([`pi_args`]) in JSON mode and writes the events as readable
/// lines on the worker's screen. Pi's own text mode writes its answer only when the turn
/// ends; until then the screen stayed black and the silence looked like a hang.
#[must_use]
pub fn pi_run_args(program: &str, args: &[String]) -> Vec<String> {
    let mut out = vec![PI_RUN.to_owned(), "--".to_owned(), program.to_owned()];
    out.extend(args.iter().cloned());
    out
}

/// Arguments of an ACP worker (#1821) for the own `gitoodo` program: `acp-run` drives the agent
/// (`program` with `args`, in a guarded repository the administrator's guarded command line) as
/// an ACP client with the prompt and accepts input through the worker terminal.
#[must_use]
pub fn acp_run_args(prompt: &str, program: &str, args: &[String]) -> Vec<String> {
    let mut out = vec![
        ACP_RUN.to_owned(),
        "--prompt".to_owned(),
        prompt.to_owned(),
        "--".to_owned(),
        program.to_owned(),
    ];
    out.extend(args.iter().cloned());
    out
}

/// The permission arguments of a Codex session (#934):
///
/// - `--no-daemon`: the session runs on its own, not on a shared background server that would
///   hand it the environment and hooks of whichever session started that server.
/// - Unattended skips every check (`--dangerously-bypass-approvals-and-sandbox`); guarded runs in
///   Codex's `workspace-write` sandbox with network access and `git_dir` as an extra writable
///   root, and never stops for an approval (`-a never`: a refused command goes back to the
///   model).
/// - Startup notices that wait for a key (update offer, full-access and rate-limit hints) are
///   off for this session.
#[must_use]
pub fn codex_permission_args(
    permissions: WorkerPermissions,
    git_dir: Option<&Path>,
) -> Vec<String> {
    let mut args = vec!["--no-daemon".to_owned()];
    if permissions == WorkerPermissions::Guarded {
        // Writes stay in the worktree (and the clone's git directory); the network stays open
        // for builds and the dispatcher's control socket.
        args.extend(
            [
                "--sandbox",
                "workspace-write",
                "--ask-for-approval",
                "never",
                "-c",
                "sandbox_workspace_write.network_access=true",
            ]
            .map(String::from),
        );
        if let Some(dir) = git_dir {
            args.extend([
                "-c".to_owned(),
                format!(
                    "sandbox_workspace_write.writable_roots=[{}]",
                    toml_string(&dir.display().to_string())
                ),
            ]);
        }
    } else {
        // The worktree is the sandbox; the session needs the control socket and git.
        args.push(CODEX_BYPASS.to_owned());
    }
    for setting in [
        "check_for_update_on_startup=false",
        "notice.hide_full_access_warning=true",
        "notice.hide_world_writable_warning=true",
        "notice.hide_rate_limit_model_nudge=true",
    ] {
        args.extend(["-c".to_owned(), setting.to_owned()]);
    }
    args
}

/// The permission arguments of a Gemini CLI session: tools run without approval in both modes
/// (`--yolo`; a headless worker cannot ask), guarded runs them inside Gemini's sandbox with
/// `git_dir` as an extra directory.
#[must_use]
pub fn gemini_permission_args(
    permissions: WorkerPermissions,
    git_dir: Option<&Path>,
) -> Vec<String> {
    let mut args = vec!["--yolo".to_owned()];
    if permissions == WorkerPermissions::Guarded {
        args.push("--sandbox".to_owned());
        if let Some(dir) = git_dir {
            args.extend([
                "--include-directories".to_owned(),
                dir.display().to_string(),
            ]);
        }
    }
    args
}

/// The flag of an unattended Antigravity worker; [`antigravity_host_args`] reads the mode from it.
const ANTIGRAVITY_BYPASS: &str = "--dangerously-skip-permissions";

/// The permission arguments of an Antigravity session: unattended approves every tool call
/// (`--dangerously-skip-permissions`) and leaves `auto` mode (`--mode accept-edits`, so `agy`
/// `1.5.7+` does not turn its terminal sandbox on automatically or start in a saved `plan` mode);
/// guarded runs in its `auto` mode (routine steps go ahead, risky ones are refused back to the
/// model) with its terminal sandbox on (`--sandbox`) and `git_dir` as an extra workspace
/// directory.
#[must_use]
pub fn antigravity_permission_args(
    permissions: WorkerPermissions,
    git_dir: Option<&Path>,
) -> Vec<String> {
    match permissions {
        WorkerPermissions::Unattended => [ANTIGRAVITY_BYPASS, "--mode", "accept-edits"]
            .map(String::from)
            .to_vec(),
        WorkerPermissions::Guarded => {
            let mut args = ["--mode", "auto", "--sandbox"].map(String::from).to_vec();
            if let Some(dir) = git_dir {
                args.extend(["--add-dir".to_owned(), dir.display().to_string()]);
            }
            args
        }
    }
}

/// The folder paths an Antigravity session trusts: `folders` (stripped of Windows' verbatim
/// prefix) and every `--add-dir` value in `args`, each once.
#[must_use]
pub fn antigravity_trusted_folders(args: &[String], folders: &[PathBuf]) -> Vec<String> {
    let spell = |path: &Path| {
        let text = path.display().to_string();
        text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
    };
    let mut trusted: Vec<String> = Vec::new();
    let mut trust = |text: String| {
        if !text.is_empty() && !trusted.contains(&text) {
            trusted.push(text);
        }
    };
    for folder in folders {
        trust(spell(folder));
    }
    let mut words = args.iter();
    while let Some(word) = words.next() {
        if word == "--add-dir"
            && let Some(dir) = words.next()
        {
            trust(dir.clone());
        } else if let Some(dir) = word.strip_prefix("--add-dir=") {
            trust(dir.to_owned());
        }
    }
    trusted
}

/// The session settings an Antigravity start gets (`--settings`, never saved to the user's
/// `settings.json`): folder trust for `trusted` plus the settings of `permissions`.
///
/// - Unattended: `agentMode: "accept-edits"`, `toolPermission: "always-proceed"`,
///   `enableTerminalSandbox: false`, `allowNonWorkspaceAccess: true`, and
///   `artifactReviewPolicy: "always-proceed"` (even with `--dangerously-skip-permissions`, `agy`
///   otherwise defaults to `auto` mode with its terminal sandbox, keeps non-workspace access off,
///   and pauses on artifact review).
/// - Guarded: `toolPermission: "proceed-in-sandbox"` (overrides a user's saved `always-proceed` or
///   `strict` so `auto` mode's checks stay active), `allowNonWorkspaceAccess: false`, and
///   `artifactReviewPolicy: "always-proceed"`.
#[must_use]
pub fn antigravity_session_settings(
    permissions: WorkerPermissions,
    trusted: &[String],
) -> serde_json::Map<String, serde_json::Value> {
    let mut settings = serde_json::Map::new();
    if !trusted.is_empty() {
        settings.insert("trustedWorkspaces".to_owned(), serde_json::json!(trusted));
    }
    match permissions {
        WorkerPermissions::Unattended => {
            settings.insert("agentMode".to_owned(), "accept-edits".into());
            settings.insert("toolPermission".to_owned(), "always-proceed".into());
            settings.insert("enableTerminalSandbox".to_owned(), false.into());
            settings.insert("allowNonWorkspaceAccess".to_owned(), true.into());
            settings.insert("artifactReviewPolicy".to_owned(), "always-proceed".into());
            // Clear inherited `ask` rules: in Antigravity's precedence (Deny > Ask > Allow),
            // an `ask` rule still prompts even under `toolPermission: "always-proceed"`.
            settings.insert("permissions".to_owned(), serde_json::json!({ "ask": [] }));
        }
        WorkerPermissions::Guarded => {
            settings.insert("toolPermission".to_owned(), "proceed-in-sandbox".into());
            settings.insert("allowNonWorkspaceAccess".to_owned(), false.into());
            settings.insert("artifactReviewPolicy".to_owned(), "always-proceed".into());
        }
    }
    settings
}

/// Antigravity's tools that start sub-agents: one, a defined one, a managed group, a swarm and a
/// workflow script fanning work out to many (`agy` 1.5). Its settings cannot switch them off
/// (its permission rules know no such action), so Gitoodo's `PreToolUse` hook refuses them
/// ([`antigravity_refusal`]).
pub const ANTIGRAVITY_SUB_AGENT_TOOLS: [&str; 5] = [
    "invoke_subagent",
    "define_subagent",
    "manage_subagents",
    "swarm",
    "run_workflow",
];

/// The tools Gitoodo's `PreToolUse` hook refuses an Antigravity worker, comma-separated.
pub const DENIED_TOOLS_ENV: &str = "GITOODO_DENIED_TOOLS";

/// The MCP servers a lean Antigravity worker may call, comma-separated (empty: none). Unset: the
/// worker is not lean and calls every server.
pub const WORKER_MCP_ENV: &str = "GITOODO_WORKER_MCP";

/// The variables an Antigravity worker starts with (#2251): without `sub_agents` its sub-agent
/// tools refused ([`ANTIGRAVITY_SUB_AGENT_TOOLS`]); lean, the MCP servers it may call (`lean`,
/// the repository's allowed servers). Gitoodo's hook reads them ([`antigravity_refusal`]); they
/// travel with the worker's environment to any host, and a host without that hook ignores them.
#[must_use]
pub fn antigravity_env(sub_agents: bool, lean: Option<&[String]>) -> Vec<(String, String)> {
    let mut env = Vec::new();
    if !sub_agents {
        env.push((
            DENIED_TOOLS_ENV.to_owned(),
            ANTIGRAVITY_SUB_AGENT_TOOLS.join(","),
        ));
    }
    if let Some(servers) = lean {
        env.push((WORKER_MCP_ENV.to_owned(), servers.join(",")));
    }
    env
}

/// The answer of Gitoodo's `PreToolUse` hook to an Antigravity tool call (`input`, the hook's
/// JSON) that the worker may not make: a tool of `denied` (comma-separated), or, with
/// `mcp_allowed` set (comma-separated server names), a call of an MCP server not named there
/// (Antigravity names those tools `mcp_<server>_<tool>`). `None`: the call goes ahead.
#[must_use]
pub fn antigravity_refusal(
    input: &str,
    denied: Option<&str>,
    mcp_allowed: Option<&str>,
) -> Option<String> {
    let json: serde_json::Value = serde_json::from_str(input).ok()?;
    let tool = json.pointer("/toolCall/name")?.as_str()?;
    let names = |list: &str| -> Vec<String> {
        list.split(',')
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let reason = if denied.is_some_and(|d| names(d).iter().any(|n| n == tool)) {
        "Sub-agents are off for the workers of this repository; do the work yourself in this \
         session."
    } else if let Some(rest) = tool.strip_prefix("mcp_")
        && let Some(allowed) = mcp_allowed
        && !names(allowed)
            .iter()
            .any(|server| rest.starts_with(&format!("{server}_")))
    {
        "This MCP server is not allowed for the workers of this repository; work without it."
    } else {
        return None;
    };
    Some(serde_json::json!({ "decision": "deny", "reason": reason }).to_string())
}

/// Antigravity's hook events and the `gitoodo hook` event each reports (#1427): the end of a
/// turn, each model call as activity, and the start and end of every tool call. They live in a
/// `hooks.json` of a folder Gitoodo owns ([`antigravity_hooks_json`]), which the session gets as
/// an extra workspace folder ([`antigravity_host_args`]); nothing is written into the worktree
/// or the user's own Antigravity setup.
pub const ANTIGRAVITY_HOOKS: [(&str, &str); 4] = [
    ("Stop", "stop"),
    ("PreInvocation", "activity"),
    ("PreToolUse", "tool-start"),
    ("PostToolUse", "tool-end"),
];

/// Antigravity's hook event only newer versions know, the `gitoodo hook` event it reports and
/// the first version that has it: the session's start (proof that it came up). Its release
/// notes first name `SessionStart` hooks in 1.5.5; an older or unknown version gets the hook
/// file without it.
pub const ANTIGRAVITY_SESSION_START: (&str, &str, (u64, u64, u64)) =
    ("SessionStart", "session-start", (1, 5, 5));

/// The folder below a host's state folder that holds the hook file of its Antigravity workers.
pub const ANTIGRAVITY_HOOKS_DIR: &str = "antigravity-hooks";

/// The hook folder of the Antigravity workers whose version knows [`ANTIGRAVITY_SESSION_START`].
/// The host shares one hook file per set of hooks, so two installed versions on one host never
/// rewrite each other's file.
pub const ANTIGRAVITY_SESSION_HOOKS_DIR: &str = "antigravity-hooks-session";

/// Whether the Antigravity that printed `version_output` (`1.5.21`) takes the hook of
/// [`ANTIGRAVITY_SESSION_START`]; `None` (unreadable) never does.
#[must_use]
pub fn antigravity_takes_session_start(version_output: Option<&str>) -> bool {
    version_output
        .and_then(codex_version)
        .is_some_and(|v| v >= ANTIGRAVITY_SESSION_START.2)
}

/// The folder (below the host's state folder) of the hook file for an Antigravity that takes
/// `SessionStart` or not ([`antigravity_takes_session_start`]).
#[must_use]
pub fn antigravity_hooks_dir(session_start: bool) -> &'static str {
    if session_start {
        ANTIGRAVITY_SESSION_HOOKS_DIR
    } else {
        ANTIGRAVITY_HOOKS_DIR
    }
}

/// The `.agents/hooks.json` of the hook folder: [`ANTIGRAVITY_HOOKS`] and, with
/// `session_start`, [`ANTIGRAVITY_SESSION_START`], each calling `program` (the starting host's
/// `gitoodo`, spelled for its hook shell, `hook_cli::Programs::codex`). Tool events take a
/// matcher for every tool.
#[must_use]
pub fn antigravity_hooks_json(program: &str, session_start: bool) -> String {
    let mut events = serde_json::Map::new();
    let (start_event, start_hook, _) = ANTIGRAVITY_SESSION_START;
    let extra = session_start.then_some((start_event, start_hook));
    for (event, ours) in ANTIGRAVITY_HOOKS.into_iter().chain(extra) {
        let hook =
            serde_json::json!({ "type": "command", "command": format!("{program} hook {ours}") });
        let entry = if event.ends_with("ToolUse") {
            serde_json::json!({ "matcher": "*", "hooks": [hook] })
        } else {
            hook
        };
        events.insert(event.to_owned(), serde_json::Value::Array(vec![entry]));
    }
    let mut root = serde_json::Map::new();
    root.insert("gitoodo".to_owned(), serde_json::Value::Object(events));
    let mut text =
        serde_json::to_string_pretty(&serde_json::Value::Object(root)).unwrap_or_default();
    text.push('\n');
    text
}

/// The arguments the host that starts an Antigravity session puts in front of the others: the
/// hook folder `hooks` as an extra workspace folder (`--add-dir`), and session settings
/// (`--settings`, never saved, [`antigravity_session_settings`]) that trust the worktree `folders`
/// (as written and resolved, `/tmp` is `/private/tmp` on macOS), every other `--add-dir` folder of
/// `args` and the hook folder, and set the mode's permission/sandbox/review keys. The mode is read
/// from `args` ([`ANTIGRAVITY_BYPASS`]). `hooks` `None` (it could not be written) leaves the hooks
/// out. When `args` already carry `--settings` (an own session started through `worker-host`),
/// nothing is prepended so the session keeps its own settings without worker hooks.
#[must_use]
pub fn antigravity_host_args(
    args: &[String],
    folders: &[PathBuf],
    hooks: Option<&Path>,
) -> Vec<String> {
    if args
        .iter()
        .any(|a| a == "--settings" || a.starts_with("--settings="))
    {
        return Vec::new();
    }
    let permissions = if args.iter().any(|a| a == ANTIGRAVITY_BYPASS) {
        WorkerPermissions::Unattended
    } else {
        WorkerPermissions::Guarded
    };
    let mut trusted = antigravity_trusted_folders(args, folders);
    let mut out = Vec::new();
    if let Some(hooks) = hooks {
        let text = hooks.display().to_string();
        let dir = text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned();
        if !dir.is_empty() && !trusted.contains(&dir) {
            trusted.push(dir.clone());
        }
        out.extend(["--add-dir".to_owned(), dir]);
    }
    let settings = serde_json::Value::Object(antigravity_session_settings(permissions, &trusted));
    out.extend(["--settings".to_owned(), settings.to_string()]);
    out
}

/// The worker arguments of an Antigravity session (its terminal UI, so the user sees the
/// agent's own screen and can type into it): [`antigravity_permission_args`], the model and the
/// prompt as the first message of an interactive session (`-i`). The hooks and the folder trust
/// follow where the process starts ([`antigravity_host_args`]).
#[must_use]
pub fn antigravity_args(
    model: Option<&str>,
    prompt: &str,
    permissions: WorkerPermissions,
    git_dir: Option<&Path>,
) -> Vec<String> {
    let mut args = antigravity_permission_args(permissions, git_dir);
    args.extend(antigravity_effort_args(model));
    if let Some(model) = model {
        args.extend(["--model".to_owned(), model.to_owned()]);
    }
    args.push("-i".to_owned());
    args.push(prompt.to_owned());
    args
}

/// Claude Code's setting that skips its one-time "Bypass Permissions mode" confirmation, which
/// `--dangerously-skip-permissions` shows on every machine whose user never accepted it. Given
/// only for the session (`--settings`), never written into the user's own settings: an unattended
/// worker would wait at that question forever, and the user chose that mode for the repository.
pub const CLAUDE_SKIP_BYPASS_PROMPT: &str = "skipDangerousModePermissionPrompt";

/// The settings a Claude Code session in `permissions` gets for itself (`--settings`): unattended,
/// [`CLAUDE_SKIP_BYPASS_PROMPT`]; guarded, none. Claude Code takes one `--settings` value only
/// (a later one replaces an earlier one), so callers merge these into theirs.
#[must_use]
pub fn claude_session_settings(
    permissions: WorkerPermissions,
) -> serde_json::Map<String, serde_json::Value> {
    let mut settings = serde_json::Map::new();
    if permissions == WorkerPermissions::Unattended {
        settings.insert(CLAUDE_SKIP_BYPASS_PROMPT.to_owned(), true.into());
    }
    settings
}

/// The permission arguments of a Claude Code worker session: `--dangerously-skip-permissions`
/// unattended; guarded, Claude's `auto` mode (its classifier approves routine steps and refuses
/// risky ones, nothing waits for a prompt) with the clone's git directory as an extra working
/// directory.
#[must_use]
pub fn claude_permission_args(
    permissions: WorkerPermissions,
    git_dir: Option<&Path>,
) -> Vec<String> {
    match permissions {
        WorkerPermissions::Unattended => vec!["--dangerously-skip-permissions".to_owned()],
        WorkerPermissions::Guarded => {
            let mut args = vec!["--permission-mode".to_owned(), "auto".to_owned()];
            if let Some(dir) = git_dir {
                args.extend(["--add-dir".to_owned(), dir.display().to_string()]);
            }
            args
        }
    }
}

/// `text` as a TOML basic string (Codex `-c` values are TOML).
fn toml_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The environment of a headless worker: the allowlist of [`env::filter`] (no API keys, tokens
/// or forge credentials) plus the dispatcher's own `GITOODO_*` variables, minus anything that
/// looks like a credential.
pub fn worker_env<I>(vars: I) -> Vec<(OsString, OsString)>
where
    I: IntoIterator<Item = (OsString, OsString)>,
{
    vars.into_iter()
        .filter(|(name, _)| {
            name.to_str().is_some_and(|n| {
                env::is_allowed(n) || (n.starts_with("GITOODO_") && !looks_secret(n))
            })
        })
        .collect()
}

fn looks_secret(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    ["TOKEN", "SECRET", "PASSWORD", "API_KEY", "KEY"]
        .iter()
        .any(|f| upper.contains(f))
}

/// A worker agent that can start, or why it cannot (plain English, token-free).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkerLaunch {
    Ready {
        program: PathBuf,
    },
    /// Installed-and-logged-in check failed: the step is skipped, not failed.
    Skip {
        reason: String,
    },
}

/// Resolves the program of a non-Claude worker in `dirs`, with the login check of #424 (the CLI's
/// own credential file, existence only).
#[must_use]
pub fn resolve_in(kind: AgentKind, dirs: &[PathBuf], home: Option<&Path>) -> WorkerLaunch {
    match readiness_for(kind, worker_binary(kind), dirs, home, |_| None) {
        AgentReadiness::Ready { path, .. } => WorkerLaunch::Ready { program: path },
        AgentReadiness::NotInstalled { reason } | AgentReadiness::NotLoggedIn { reason, .. } => {
            WorkerLaunch::Skip { reason }
        }
    }
}

/// [`resolve_in`] on this machine (`PATH`, then the common install folders).
#[must_use]
pub fn resolve(kind: AgentKind) -> WorkerLaunch {
    resolve_with(kind, None)
}

/// [`resolve`] with the program the user set for `kind` (#963); `None` or empty finds the
/// agent's CLI by itself.
#[must_use]
pub fn resolve_with(kind: AgentKind, configured: Option<&str>) -> WorkerLaunch {
    resolve_at(kind, configured, &search_dirs(), home_dir().as_deref())
}

/// [`resolve_with`] in `dirs` with the credential files below `home`.
#[must_use]
pub fn resolve_at(
    kind: AgentKind,
    configured: Option<&str>,
    dirs: &[PathBuf],
    home: Option<&Path>,
) -> WorkerLaunch {
    match readiness_at(kind, worker_binary(kind), configured, dirs, home, |_| None) {
        AgentReadiness::Ready { path, .. } => WorkerLaunch::Ready { program: path },
        // Codex may store credentials in its OS keyring or a custom CODEX_HOME. Only its
        // app-server can tell whether subscription usage is available; absence of auth.json is
        // not proof of a missing login.
        AgentReadiness::NotLoggedIn { path, .. } if kind == AgentKind::Codex => {
            WorkerLaunch::Ready { program: path }
        }
        AgentReadiness::NotInstalled { reason }
            if kind != AgentKind::Acp && configured.is_none_or(|p| p.trim().is_empty()) =>
        {
            WorkerLaunch::Skip {
                reason: format!(
                    "{reason} Installed elsewhere: enter the path to its program in the \
                     dispatcher settings."
                ),
            }
        }
        AgentReadiness::NotInstalled { reason } | AgentReadiness::NotLoggedIn { reason, .. } => {
            WorkerLaunch::Skip { reason }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn models(orchestrator: &str) -> StepModels {
        StepModels {
            orchestrator: orchestrator.to_owned(),
            ..StepModels::default()
        }
    }

    fn install(dir: &Path, program: &str) -> std::io::Result<()> {
        let path = dir.join(program);
        std::fs::write(&path, "#!/bin/sh\n")?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
    }

    /// #2477: a Pi worker runs through its progress wrapper, its own command line unchanged
    /// behind the separator.
    #[test]
    fn a_pi_worker_runs_through_its_progress_wrapper() {
        let args = pi_args(Some("strata/qwen3"), "task", true);
        let wrapped = pi_run_args("/opt/pi", &args);
        assert_eq!(wrapped[..3], ["pi-run", "--", "/opt/pi"]);
        assert_eq!(wrapped[3..], args[..]);
    }

    #[test]
    fn opencode_and_pi_workers_open_interactive_terminals() {
        assert_eq!(
            opencode_args(Some("local/qwen"), "--fix"),
            [ACP_TERMINAL, "acp", "local/qwen", "--fix"]
        );
        assert_eq!(
            pi_args(None, "task", true),
            [
                "--extension",
                PI_WORKER_EXTENSION,
                "--approve",
                "--no-session",
                "--no-extensions",
                "--no-skills",
                "--no-prompt-templates",
                "--thinking",
                "medium",
                "--",
                "task"
            ]
        );
        assert_eq!(
            pi_args(Some("ollama/qwen3"), "task", false),
            [
                "--extension",
                PI_WORKER_EXTENSION,
                "--approve",
                "--no-session",
                "--thinking",
                "medium",
                "--model",
                "ollama/qwen3",
                "--",
                "task"
            ]
        );
    }

    #[test]
    fn opencode_worker_compacts_on_demand_with_its_sub_agent_policy() {
        for sub_agents in [false, true] {
            let env = opencode_env(sub_agents);
            let (_, content) = env
                .iter()
                .find(|(k, _)| k == "OPENCODE_CONFIG_CONTENT")
                .unwrap();
            let config: serde_json::Value = serde_json::from_str(content).unwrap();
            assert_eq!(
                config["compaction"],
                serde_json::json!({"auto": true, "background": false})
            );
            assert_eq!(config["permission"]["*"].as_str(), Some("allow"));
            assert_eq!(
                config["permission"]["task"].as_str(),
                (!sub_agents).then_some("deny")
            );
        }
    }

    #[test]
    fn default_reasoning_effort_is_medium_across_providers() {
        assert_eq!(claude_effort_args(None), ["--effort", "medium"]);
        assert_eq!(claude_effort_args(Some("opus")), ["--effort", "medium"]);
        assert_eq!(claude_effort_args(Some("sonnet")), ["--effort", "medium"]);
        assert!(claude_effort_args(Some("haiku")).is_empty());
        assert!(claude_effort_args(Some("claude-haiku-4-5")).is_empty());

        let codex = codex_args(
            Some("gpt-6.2-astra"),
            "do it",
            WorkerPermissions::Unattended,
            None,
            None,
            true,
            None,
        );
        assert!(overrides(&codex).contains(&CODEX_REASONING_EFFORT_MEDIUM));

        assert!(
            pi_args(None, "do it", false)
                .windows(2)
                .any(|w| w == ["--thinking", "medium"])
        );
        assert_eq!(
            recommended(AgentKind::Antigravity, AgentStep::Orchestrator),
            Some("gemini-4-neon-medium")
        );
        assert_eq!(antigravity_effort_args(None), ["--effort", "medium"]);
        assert!(antigravity_effort_args(Some("gemini-4-neon-high")).is_empty());
        assert!(antigravity_effort_args(Some("gemini-4-neon-medium")).is_empty());
    }

    #[test]
    fn claude_is_the_default_everywhere_and_old_settings_still_load() {
        let agents: StepAgents = serde_json::from_str("{}").unwrap();
        assert_eq!(agents, StepAgents::default());
        for step in [
            AgentStep::Chat,
            AgentStep::Drafting,
            AgentStep::Orchestrator,
        ] {
            assert_eq!(agents.get(step), AgentKind::ClaudeCode);
        }
        let one: StepAgents = serde_json::from_str(r#"{"orchestrator":"codex"}"#).unwrap();
        assert_eq!(one.get(AgentStep::Orchestrator), AgentKind::Codex);
        assert_eq!(one.get(AgentStep::Chat), AgentKind::ClaudeCode);
    }

    /// A worker runs its agent's own model choice (#963), whichever agent the step names; the
    /// chats keep the step's choice.
    #[test]
    fn each_agent_keeps_its_own_worker_model() {
        use crate::agent::model::WorkerModels;
        let step = AgentStep::Orchestrator;
        let mut models = models("sonnet");
        models.workers = WorkerModels {
            codex: "gpt-6-sol".into(),
            gemini: "flash".into(),
            ..WorkerModels::default()
        };
        assert_eq!(
            model_for(AgentKind::ClaudeCode, &models, step).as_deref(),
            Some("sonnet")
        );
        assert_eq!(
            model_for(AgentKind::Codex, &models, step).as_deref(),
            Some("gpt-6-sol")
        );
        assert_eq!(
            model_for(AgentKind::Gemini, &models, step).as_deref(),
            Some("flash")
        );
        models.workers.claude_code = "haiku".into();
        assert_eq!(
            model_for(AgentKind::ClaudeCode, &models, step).as_deref(),
            Some("haiku")
        );
        models.chat = "opus".into();
        assert_eq!(
            model_for(AgentKind::ClaudeCode, &models, AgentStep::Chat).as_deref(),
            Some("opus")
        );
        // Old settings without per-agent choices still load; empty ones are not written.
        let old: StepModels = serde_json::from_str(r#"{"orchestrator":"opus"}"#).unwrap();
        assert!(old.workers.is_empty());
        let written = serde_json::to_value(StepModels::default()).unwrap();
        assert!(written.get("workers").is_none());
    }

    #[test]
    fn codex_and_gemini_run_the_recommended_model_unless_one_was_picked() {
        use crate::agent::model::DEFAULT_MODEL;
        let step = AgentStep::Orchestrator;
        let codex =
            |stored: &str, step| select_in(AgentKind::Codex, &models_in(stored, step), step, None);
        assert_eq!(
            codex(DEFAULT_MODEL, step).model.as_deref(),
            Some("gpt-6.2-astra")
        );
        let unset = select_for_agent(AgentKind::Gemini, &models(""), step);
        assert_eq!(unset.model.as_deref(), Some("pro"));
        assert_eq!(unset.fallback, None);
        assert_eq!(
            codex("gpt-5.1-codex", step).model.as_deref(),
            Some("gpt-5.1-codex")
        );
        // Never a flag or a value with spaces: the recommended model runs and the note names it.
        let flag = select_for_agent(AgentKind::Gemini, &models("--yolo"), step);
        assert_eq!(flag.model.as_deref(), Some("pro"));
        assert_eq!(flag.fallback.unwrap().model, "pro");
        assert_eq!(
            model_for(AgentKind::Gemini, &models("a b"), step).as_deref(),
            Some("pro")
        );
        // A Claude alias left over from before the switch is no model of theirs.
        let foreign = codex("sonnet", step);
        assert_eq!(foreign.model.as_deref(), Some("gpt-6.2-astra"));
        assert_eq!(foreign.fallback.unwrap().requested, "sonnet");
        // The Codex chats take a model too (app server): a foreign one becomes the recommended.
        assert_eq!(
            codex("opus", AgentStep::Chat).model.as_deref(),
            Some("gpt-6.2-astra")
        );
        let draft = codex("flash", AgentStep::Drafting);
        assert_eq!(draft.model.as_deref(), Some("gpt-6-luna"));
        assert_eq!(draft.fallback.unwrap().requested, "flash");
    }

    fn models_in(stored: &str, step: AgentStep) -> StepModels {
        let mut models = StepModels::default();
        match step {
            AgentStep::Chat => stored.clone_into(&mut models.chat),
            AgentStep::Drafting => stored.clone_into(&mut models.drafting),
            AgentStep::Orchestrator => stored.clone_into(&mut models.orchestrator),
        }
        models
    }

    fn listed(ids: &[&str]) -> crate::agent::catalog::CodexCatalog {
        crate::agent::catalog::CodexCatalog {
            cli_version: "codex-cli 0.170.0".into(),
            read_at: 0,
            models: ids
                .iter()
                .map(|id| crate::agent::catalog::ListedModel {
                    id: (*id).to_owned(),
                    label: (*id).to_owned(),
                    description: String::new(),
                    hidden: false,
                    is_default: false,
                    upgrade: None,
                })
                .collect(),
        }
    }

    #[test]
    fn codex_follows_the_list_read_from_the_cli() {
        let list = listed(&["gpt-7-sol", "gpt-7-astra", "gpt-6.2-astra", "gpt-7-luna"]);
        let run = |stored: &str, step| {
            select_in(
                AgentKind::Codex,
                &models_in(stored, step),
                step,
                Some(&list),
            )
        };
        // Unset: the newest model of the recommended family, without a note.
        let chat = run("", AgentStep::Chat);
        assert_eq!(chat.model.as_deref(), Some("gpt-7-astra"));
        assert_eq!(chat.fallback, None);
        assert_eq!(
            run("", AgentStep::Drafting).model.as_deref(),
            Some("gpt-7-luna")
        );
        // An explicit choice the list offers stays, even an older one.
        assert_eq!(
            run("gpt-6.2-astra", AgentStep::Orchestrator)
                .model
                .as_deref(),
            Some("gpt-6.2-astra")
        );
        // A choice the CLI no longer offers falls back to the recommendation and says so.
        let gone = run("gpt-6-astra", AgentStep::Orchestrator);
        assert_eq!(gone.model.as_deref(), Some("gpt-7-astra"));
        assert_eq!(
            gone.fallback,
            Some(ModelFallback {
                requested: "gpt-6-astra".into(),
                model: "gpt-7-astra".into(),
            })
        );
    }

    #[test]
    fn each_step_offers_the_models_of_its_agent_and_drops_a_foreign_one() {
        use crate::agent::model::models_for;
        for step in [
            AgentStep::Chat,
            AgentStep::Drafting,
            AgentStep::Orchestrator,
        ] {
            assert_eq!(models_for(AgentKind::ClaudeCode, step), &MODELS);
            assert_eq!(models_for(AgentKind::Gemini, step), &GEMINI_MODELS);
            for (kind, id) in [
                (AgentKind::ClaudeCode, "opus"),
                (AgentKind::Gemini, "flash"),
                (AgentKind::Codex, CODEX_MODELS[0]),
            ] {
                for other in [AgentKind::ClaudeCode, AgentKind::Gemini, AgentKind::Codex] {
                    let all = StepModels {
                        chat: id.to_owned(),
                        drafting: id.to_owned(),
                        orchestrator: id.to_owned(),
                        ..StepModels::default()
                    };
                    let passed = model_for(other, &all, step);
                    if other == kind {
                        assert_eq!(passed.as_deref(), Some(id), "{other:?} {step:?}");
                    } else {
                        assert_eq!(passed.as_deref(), recommended(other, step));
                        assert_ne!(passed.as_deref(), Some(id), "{id} must not reach {other:?}");
                    }
                }
            }
        }
        // Codex offers its catalogue in every step: its chats pass the model to `thread/start`.
        assert_eq!(models_for(AgentKind::Codex, AgentStep::Chat), &CODEX_MODELS);
        assert_eq!(
            models_for(AgentKind::Codex, AgentStep::Drafting),
            &CODEX_MODELS
        );
        assert_eq!(
            models_for(AgentKind::Codex, AgentStep::Orchestrator),
            &CODEX_MODELS
        );
    }

    #[test]
    fn command_lines_per_agent() {
        for kind in [AgentKind::ClaudeCode, AgentKind::Codex] {
            assert_eq!(
                headless_args(kind, None, "p", WorkerPermissions::Unattended, None),
                None,
                "{kind:?} runs interactive"
            );
        }
        assert_eq!(
            headless_args(
                AgentKind::Gemini,
                None,
                "do it",
                WorkerPermissions::Unattended,
                None
            )
            .unwrap(),
            ["--yolo", "-p", "do it"]
        );
        assert_eq!(
            headless_args(
                AgentKind::Gemini,
                Some("m2"),
                "do it",
                WorkerPermissions::Unattended,
                None
            )
            .unwrap(),
            ["--yolo", "--model", "m2", "-p", "do it"]
        );
    }

    /// The `-c` values that follow `-c` in `args`.
    fn overrides(args: &[String]) -> Vec<&str> {
        args.windows(2)
            .filter(|w| w[0] == "-c")
            .map(|w| w[1].as_str())
            .collect()
    }

    #[test]
    fn codex_runs_its_interactive_ui_with_the_prompt_last() {
        let args = codex_args(
            None,
            "do it",
            WorkerPermissions::Unattended,
            None,
            None,
            true,
            None,
        );
        assert_eq!(args[..2], ["--no-daemon", CODEX_BYPASS]);
        assert!(!args.iter().any(|a| a == "exec"), "no headless run");
        assert_eq!(args[args.len() - 2..], ["--", "do it"]);
        assert!(
            !args.iter().any(|a| a.contains("hooks")),
            "no hook asked for"
        );
        let notices = overrides(&args);
        assert!(notices.contains(&"check_for_update_on_startup=false"));
        assert!(notices.contains(&"notice.hide_rate_limit_model_nudge=true"));
        // A prompt that looks like a flag or a subcommand stays the prompt.
        let args = codex_args(
            Some("m1"),
            "-x resume",
            WorkerPermissions::Unattended,
            None,
            None,
            true,
            None,
        );
        assert_eq!(args[args.len() - 4..], ["--model", "m1", "--", "-x resume"]);
    }

    #[test]
    fn codex_hooks_report_to_gitoodo_per_run() {
        let args = codex_args(
            None,
            "p",
            WorkerPermissions::Unattended,
            None,
            Some("'/Apps/My \"G\"/gitoodo'"),
            true,
            None,
        );
        assert!(args.contains(&"--dangerously-bypass-hook-trust".to_owned()));
        let enable = args.iter().position(|a| a == "--enable").unwrap();
        assert_eq!(args[enable + 1], "hooks");
        let hooks: Vec<&str> = overrides(&args)
            .into_iter()
            .filter(|o| o.starts_with("hooks."))
            .collect();
        assert_eq!(
            hooks,
            [
                r#"hooks.Stop=[{hooks=[{type="command",command="'/Apps/My \"G\"/gitoodo' hook stop"}]}]"#,
                r#"hooks.UserPromptSubmit=[{hooks=[{type="command",command="'/Apps/My \"G\"/gitoodo' hook activity"}]}]"#,
                r#"hooks.PostToolUse=[{hooks=[{type="command",command="'/Apps/My \"G\"/gitoodo' hook activity"}]}]"#,
            ]
        );
        // Every event maps to an event `gitoodo hook` knows.
        for (_, ours) in CODEX_HOOKS {
            assert!(
                crate::dispatcher_rpc::HookEvent::parse(ours).is_some(),
                "{ours}"
            );
        }
        // The prompt still comes last, after the hooks.
        assert_eq!(args[args.len() - 2..], ["--", "p"]);
    }

    /// #1441: the tool-start hook only where the host's Codex takes it.
    #[test]
    fn codex_tool_start_only_where_codex_takes_it() {
        assert_eq!(codex_version("codex-cli 0.169.0\n"), Some((0, 169, 0)));
        assert_eq!(
            codex_version("codex-cli 0.117.0-alpha.2"),
            Some((0, 117, 0))
        );
        assert_eq!(codex_version("codex-cli 1.2"), Some((1, 2, 0)));
        assert_eq!(codex_version("codex-cli"), None);
        assert!(codex_takes_tool_start(Some("codex-cli 0.117.0")));
        assert!(codex_takes_tool_start(Some("codex-cli 0.169.0")));
        assert!(!codex_takes_tool_start(Some("codex-cli 0.116.9")));
        assert!(!codex_takes_tool_start(Some("codex-cli 0.60.0")));
        assert!(!codex_takes_tool_start(Some("garbage")));
        assert!(!codex_takes_tool_start(None));

        let mut args = codex_args(
            None,
            "p",
            WorkerPermissions::Unattended,
            None,
            Some("'/bin/gitoodo'"),
            true,
            None,
        );
        // A lean host switched off the user's own PreToolUse hook.
        let end = args.len() - 2;
        args.splice(
            end..end,
            ["-c".to_owned(), "hooks.PreToolUse=[]".to_owned()],
        );
        // Old or unknown Codex: as before.
        assert_eq!(with_codex_tool_start(&args, false), args);
        let new = with_codex_tool_start(&args, true);
        let hooks: Vec<&str> = overrides(&new)
            .into_iter()
            .filter(|o| o.starts_with("hooks."))
            .collect();
        assert_eq!(
            hooks,
            [
                r#"hooks.Stop=[{hooks=[{type="command",command="'/bin/gitoodo' hook stop"}]}]"#,
                r#"hooks.UserPromptSubmit=[{hooks=[{type="command",command="'/bin/gitoodo' hook activity"}]}]"#,
                r#"hooks.PostToolUse=[{hooks=[{type="command",command="'/bin/gitoodo' hook activity"}]}]"#,
                r#"hooks.PreToolUse=[{hooks=[{type="command",command="'/bin/gitoodo' hook tool-start"}]}]"#,
            ]
        );
        assert_eq!(new[new.len() - 2..], ["--", "p"]);
        // Without Gitoodo's hooks nothing is added.
        let bare = codex_args(
            None,
            "p",
            WorkerPermissions::Unattended,
            None,
            None,
            true,
            None,
        );
        assert_eq!(with_codex_tool_start(&bare, true), bare);
    }

    /// Newer Codex versions get the hooks they know; an older one loses the hook-trust bypass it
    /// would refuse; an unknown one starts as before.
    #[test]
    fn codex_hooks_follow_its_version() {
        let mut args = codex_args(
            None,
            "p",
            WorkerPermissions::Unattended,
            None,
            Some("'/bin/gitoodo'"),
            true,
            None,
        );
        // A lean host switched off the user's own SessionStart hook.
        let end = args.len() - 2;
        args.splice(
            end..end,
            ["-c".to_owned(), "hooks.SessionStart=[]".to_owned()],
        );
        assert_eq!(with_codex_version_hooks(&args, None), args);
        let hooks = |args: &[String]| -> Vec<String> {
            overrides(args)
                .into_iter()
                .filter(|o| o.starts_with("hooks."))
                .map(str::to_owned)
                .collect()
        };
        let hook = |event: &str, ours: &str| {
            format!(
                r#"hooks.{event}=[{{hooks=[{{type="command",command="'/bin/gitoodo' hook {ours}"}}]}}]"#
            )
        };
        let latest = with_codex_version_hooks(&args, Some((0, 172, 0)));
        assert_eq!(
            hooks(&latest),
            [
                hook("Stop", "stop"),
                hook("UserPromptSubmit", "activity"),
                hook("PostToolUse", "activity"),
                hook("SessionStart", "session-start"),
                hook("PermissionRequest", "needs-you"),
                hook("SubagentStart", "activity"),
                hook("SubagentStop", "activity"),
                hook("SessionEnd", "session-end"),
                hook("Interrupt", "stop"),
            ]
        );
        assert!(latest.contains(&"--dangerously-bypass-hook-trust".to_owned()));
        assert_eq!(latest[latest.len() - 2..], ["--", "p"]);
        // Every event maps to an event `gitoodo hook` knows.
        for (_, ours, _) in CODEX_VERSION_HOOKS {
            assert!(
                crate::dispatcher_rpc::HookEvent::parse(ours).is_some(),
                "{ours}"
            );
        }
        let middle = with_codex_version_hooks(&args, Some((0, 133, 0)));
        assert!(hooks(&middle).contains(&hook("SubagentStop", "activity")));
        assert!(!hooks(&middle).contains(&hook("SessionEnd", "session-end")));
        assert!(
            !hooks(&middle)
                .iter()
                .any(|h| h.starts_with("hooks.Interrupt="))
        );
        let old = with_codex_version_hooks(&args, Some((0, 120, 0)));
        assert!(!old.contains(&"--dangerously-bypass-hook-trust".to_owned()));
        assert_eq!(
            hooks(&old),
            [
                hook("Stop", "stop"),
                hook("UserPromptSubmit", "activity"),
                hook("PostToolUse", "activity"),
                hook("SessionStart", "session-start"),
            ]
        );
        // Without Gitoodo's hooks nothing changes.
        let bare = codex_args(
            None,
            "p",
            WorkerPermissions::Unattended,
            None,
            None,
            true,
            None,
        );
        assert_eq!(with_codex_version_hooks(&bare, Some((0, 172, 0))), bare);
    }

    /// The dialog hooks join a Claude Code worker's settings only from the version that knows
    /// them, calling the needs-you hook it already has.
    #[test]
    fn claudes_dialog_hooks_follow_its_version() {
        assert!(claude_takes_prompt_hooks(Some("2.1.333 (Claude Code)\n")));
        assert!(claude_takes_prompt_hooks(Some("2.1.76 (Claude Code)")));
        assert!(!claude_takes_prompt_hooks(Some("2.1.75 (Claude Code)")));
        assert!(!claude_takes_prompt_hooks(Some("1.0.120 (Claude Code)")));
        assert!(!claude_takes_prompt_hooks(Some("garbage")));
        assert!(!claude_takes_prompt_hooks(None));

        let needs_you = serde_json::json!({"type": "command", "command": "'/bin/gitoodo' hook needs-you", "timeout": 10});
        let settings = serde_json::json!({
            "statusLine": {"type": "command", "command": "'/bin/gitoodo' hook status-line"},
            "hooks": {
                "Stop": [{"hooks": [{"type": "command", "command": "'/bin/gitoodo' hook stop"}]}],
                "Notification": [{"matcher": "permission_prompt|elicitation_dialog", "hooks": [needs_you.clone()]}],
            },
        });
        let args: Vec<String> = vec![
            "--settings".into(),
            settings.to_string(),
            "the brief".into(),
        ];
        assert_eq!(with_claude_prompt_hooks(&args, false), args);
        let new = with_claude_prompt_hooks(&args, true);
        assert_eq!(new.len(), 3);
        assert_eq!(new[2], "the brief");
        let got: serde_json::Value = serde_json::from_str(&new[1]).unwrap();
        for event in ["PermissionRequest", "Elicitation"] {
            assert_eq!(
                got["hooks"][event],
                serde_json::json!([{"hooks": [needs_you.clone()]}])
            );
        }
        assert_eq!(got["hooks"]["Stop"], settings["hooks"]["Stop"]);
        // Once is enough; without Gitoodo's hook or settings nothing changes.
        assert_eq!(with_claude_prompt_hooks(&new, true), new);
        let foreign: Vec<String> = vec!["--settings".into(), "{\"hooks\":{}}".into()];
        assert_eq!(with_claude_prompt_hooks(&foreign, true), foreign);
        let plain: Vec<String> = vec!["-p".into(), "x".into()];
        assert_eq!(with_claude_prompt_hooks(&plain, true), plain);
    }

    #[test]
    fn codex_folder_trust_follows_the_permission_mode() {
        let folders = [
            PathBuf::from("/tmp/wt 1"),
            PathBuf::from("/private/tmp/wt 1"),
            PathBuf::from("/tmp/wt 1"),
        ];
        let unattended = codex_args(
            None,
            "p",
            WorkerPermissions::Unattended,
            None,
            None,
            true,
            None,
        );
        assert_eq!(
            codex_trust_args(&unattended, &folders),
            [
                "-c",
                r#"projects={"/tmp/wt 1"={trust_level="trusted"},"/private/tmp/wt 1"={trust_level="trusted"}}"#
            ]
        );
        let guarded = codex_args(
            None,
            "p",
            WorkerPermissions::Guarded,
            None,
            None,
            true,
            None,
        );
        assert_eq!(
            codex_trust_args(&guarded, &folders[..1]),
            ["-c", r#"projects={"/tmp/wt 1"={trust_level="untrusted"}}"#]
        );
        assert_eq!(
            codex_trust_args(&guarded, &[PathBuf::from(r"\\?\C:\wt\1")]),
            ["-c", r#"projects={"C:\\wt\\1"={trust_level="untrusted"}}"#]
        );
        assert!(codex_trust_args(&guarded, &[]).is_empty());
    }

    #[test]
    fn guarded_workers_keep_the_agents_own_checks_and_sandbox() {
        let git = Path::new("/c/repo/.git");
        let codex = codex_args(
            None,
            "do it",
            WorkerPermissions::Guarded,
            Some(git),
            None,
            true,
            None,
        );
        assert!(!codex.iter().any(|a| a.contains("dangerously")));
        assert_eq!(
            codex[..5],
            [
                "--no-daemon",
                "--sandbox",
                "workspace-write",
                "--ask-for-approval",
                "never"
            ]
        );
        let set = overrides(&codex);
        assert!(set.contains(&"sandbox_workspace_write.network_access=true"));
        assert!(set.contains(&r#"sandbox_workspace_write.writable_roots=["/c/repo/.git"]"#));
        let gemini = headless_args(
            AgentKind::Gemini,
            None,
            "do it",
            WorkerPermissions::Guarded,
            Some(git),
        )
        .unwrap();
        assert_eq!(
            gemini,
            [
                "--yolo",
                "--sandbox",
                "--include-directories",
                "/c/repo/.git",
                "-p",
                "do it"
            ]
        );
        assert_eq!(
            claude_permission_args(WorkerPermissions::Guarded, Some(git)),
            ["--permission-mode", "auto", "--add-dir", "/c/repo/.git"]
        );
        assert_eq!(
            claude_permission_args(WorkerPermissions::Unattended, Some(git)),
            ["--dangerously-skip-permissions"]
        );
        assert_eq!(toml_string(r#"a"b\c"#), r#""a\"b\\c""#);
    }

    #[test]
    fn only_an_unattended_claude_session_skips_the_bypass_confirmation() {
        let unattended = claude_session_settings(WorkerPermissions::Unattended);
        assert_eq!(
            unattended.get(CLAUDE_SKIP_BYPASS_PROMPT),
            Some(&true.into())
        );
        assert_eq!(unattended.len(), 1);
        assert!(claude_session_settings(WorkerPermissions::Guarded).is_empty());
    }

    #[test]
    fn antigravity_unattended_disables_auto_sandbox_and_prompts_while_guarded_keeps_them() {
        let git = Path::new("/c/repo/.git");
        let hooks = Path::new("/state/antigravity-hooks");
        let folders = [
            PathBuf::from("/tmp/wt 1"),
            PathBuf::from("/private/tmp/wt 1"),
            PathBuf::from("/tmp/wt 1"),
        ];

        let unattended = antigravity_args(
            Some("gemini-4-neon"),
            "do it",
            WorkerPermissions::Unattended,
            Some(git),
        );
        assert_eq!(
            unattended,
            [
                "--dangerously-skip-permissions",
                "--mode",
                "accept-edits",
                "--model",
                "gemini-4-neon",
                "-i",
                "do it",
            ]
        );
        let host = antigravity_host_args(&unattended, &folders, Some(hooks));
        assert_eq!(host[0], "--add-dir");
        assert_eq!(host[1], "/state/antigravity-hooks");
        assert_eq!(host[2], "--settings");
        let settings: serde_json::Value = serde_json::from_str(&host[3]).unwrap();
        assert_eq!(settings["agentMode"], "accept-edits");
        assert_eq!(settings["toolPermission"], "always-proceed");
        assert_eq!(settings["enableTerminalSandbox"], false);
        assert_eq!(settings["allowNonWorkspaceAccess"], true);
        assert_eq!(settings["artifactReviewPolicy"], "always-proceed");
        assert_eq!(settings["permissions"], serde_json::json!({ "ask": [] }));
        assert_eq!(
            settings["trustedWorkspaces"],
            serde_json::json!(["/tmp/wt 1", "/private/tmp/wt 1", "/state/antigravity-hooks"])
        );

        let guarded = antigravity_args(None, "do it", WorkerPermissions::Guarded, Some(git));
        assert_eq!(
            guarded,
            [
                "--mode",
                "auto",
                "--sandbox",
                "--add-dir",
                "/c/repo/.git",
                "--effort",
                "medium",
                "-i",
                "do it",
            ]
        );
        let host = antigravity_host_args(&guarded, &[PathBuf::from(r"\\?\C:\wt\1")], None);
        assert_eq!(host[0], "--settings");
        let settings: serde_json::Value = serde_json::from_str(&host[1]).unwrap();
        assert_eq!(settings.get("agentMode"), None);
        assert_eq!(settings.get("enableTerminalSandbox"), None);
        assert_eq!(settings["toolPermission"], "proceed-in-sandbox");
        assert_eq!(settings["allowNonWorkspaceAccess"], false);
        assert_eq!(settings["artifactReviewPolicy"], "always-proceed");
        assert_eq!(settings.get("permissions"), None);
        assert_eq!(
            settings["trustedWorkspaces"],
            serde_json::json!([r"C:\wt\1", "/c/repo/.git"])
        );

        // An own session already carrying `--settings` gets no duplicate `--settings` or worker hooks.
        let own = vec![
            "--dangerously-skip-permissions".to_owned(),
            "--mode".to_owned(),
            "accept-edits".to_owned(),
            "--settings".to_owned(),
            "{}".to_owned(),
        ];
        assert!(antigravity_host_args(&own, &folders, Some(hooks)).is_empty());
    }

    /// #2251: Antigravity's settings cannot switch its sub-agents or MCP servers off, so
    /// Gitoodo's hook refuses those calls, as the worker's environment says.
    #[test]
    fn an_antigravity_worker_is_refused_sub_agents_and_other_mcp_servers() {
        let call = |name: &str| {
            format!(
                r#"{{"hookEventName":"PreToolUse","toolCall":{{"id":"1","name":"{name}","args":{{}}}}}}"#
            )
        };
        let env = antigravity_env(false, Some(&["github".to_owned()]));
        let get = |key: &str| env.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
        let refuse = |name: &str| {
            antigravity_refusal(&call(name), get(DENIED_TOOLS_ENV), get(WORKER_MCP_ENV))
        };
        for tool in ANTIGRAVITY_SUB_AGENT_TOOLS {
            let reply: serde_json::Value = serde_json::from_str(&refuse(tool).unwrap()).unwrap();
            assert_eq!(reply["decision"], "deny");
        }
        assert!(refuse("mcp_slack_post").is_some());
        assert!(refuse("mcp_github_list_issues").is_none());
        assert!(refuse("run_command").is_none());
        assert!(antigravity_refusal("not json", get(DENIED_TOOLS_ENV), None).is_none());
        // Allowed sub-agents, not lean: nothing to set, nothing refused.
        assert!(antigravity_env(true, None).is_empty());
        assert!(antigravity_refusal(&call("invoke_subagent"), None, None).is_none());
        assert!(antigravity_refusal(&call("mcp_slack_post"), None, None).is_none());
        // Lean without allowed servers: no MCP call at all.
        let lean = antigravity_env(true, Some(&[]));
        assert_eq!(lean, vec![(WORKER_MCP_ENV.to_owned(), String::new())]);
        assert!(antigravity_refusal(&call("mcp_github_x"), None, Some("")).is_some());
    }

    #[test]
    fn sub_agents_are_off_per_run_unless_the_repo_allows_them() {
        assert_eq!(
            claude_denied_tools(false, false),
            ["--disallowed-tools", "Agent"]
        );
        assert!(claude_denied_tools(true, false).is_empty());
        for permissions in [WorkerPermissions::Unattended, WorkerPermissions::Guarded] {
            let off = codex_args(Some("m"), "p", permissions, None, None, false, None);
            let set = overrides(&off);
            assert!(set.contains(&"features.multi_agent=false"), "{off:?}");
            assert!(set.contains(&"features.multi_agent_v2=false"), "{off:?}");
            assert!(set.contains(&CODEX_AGENTS_OFF), "{off:?}");
            assert_eq!(off[off.len() - 2..], ["--", "p"], "the prompt stays last");
            let on = codex_args(Some("m"), "p", permissions, None, None, true, None);
            assert!(!on.iter().any(|a| a.starts_with("features.")), "{on:?}");
            assert!(!on.iter().any(|a| a.starts_with("agents.")), "{on:?}");
        }
        // Gemini CLI (#1555): a policy denies its sub-agent tools; the prompt stays last.
        assert_eq!(
            gemini_args(None, "p", WorkerPermissions::Unattended, None, false, None),
            [
                ACP_TERMINAL,
                "--experimental-acp",
                "--yolo",
                "--policy",
                lean::GEMINI_POLICY_MARKER,
                "p"
            ]
        );
        assert_eq!(
            gemini_args(None, "p", WorkerPermissions::Unattended, None, true, None),
            [ACP_TERMINAL, "--experimental-acp", "--yolo", "p"]
        );
    }

    /// #1555: a Gemini CLI worker starts lean with its permission mode, sub-agent switch and
    /// model; the prompt comes last, after every option that takes several values.
    #[test]
    fn a_gemini_worker_starts_lean() {
        let git = Path::new("/c/repo/.git");
        let servers = vec!["tracker".to_owned()];
        let args = gemini_args(
            Some("pro"),
            "do it",
            WorkerPermissions::Guarded,
            Some(git),
            false,
            Some(&servers),
        );
        assert_eq!(
            args,
            [
                ACP_TERMINAL,
                "--experimental-acp",
                "--yolo",
                "--sandbox",
                "--include-directories",
                "/c/repo/.git",
                "--policy",
                lean::GEMINI_POLICY_MARKER,
                "-e",
                "none",
                "--allowed-mcp-server-names",
                "tracker",
                "--model",
                "pro",
                "do it"
            ]
        );
    }

    /// A worker starts lean (`agent::lean`); the sub-agent switch, the hooks and the prompt
    /// stay where they were.
    #[test]
    fn workers_start_lean_and_keep_what_gitoodo_needs() {
        let lean = claude_denied_tools(false, true);
        assert_eq!(lean[..2], ["--disallowed-tools", "Agent"]);
        for tool in lean::CLAUDE_EXTRA_TOOLS {
            assert!(lean.iter().any(|t| t == tool), "{tool}");
        }
        assert!(!claude_denied_tools(true, true).iter().any(|t| t == "Agent"));
        let servers = vec!["docs".to_owned()];
        let args = codex_args(
            Some("m"),
            "p",
            WorkerPermissions::Unattended,
            None,
            Some("'gitoodo'"),
            false,
            Some(&servers),
        );
        let set = overrides(&args);
        assert!(set.contains(&"features.plugins=false"), "{args:?}");
        assert!(set.contains(&"features.multi_agent=false"));
        assert!(set.contains(&r#"gitoodo_worker_mcp=["docs"]"#));
        assert!(
            set.iter().any(|o| o.starts_with("hooks.Stop=")),
            "hooks kept"
        );
        assert_eq!(args[args.len() - 4..], ["--model", "m", "--", "p"]);
        // Without `lean` (automations) the user's setup stays.
        let full = codex_args(
            None,
            "p",
            WorkerPermissions::Unattended,
            None,
            None,
            true,
            None,
        );
        assert!(
            !full
                .iter()
                .any(|a| a.contains("plugins") || a.contains("gitoodo_worker"))
        );
    }

    #[test]
    fn the_worker_environment_has_no_api_keys_or_tokens() {
        let vars = [
            ("PATH", "/bin"),
            ("HOME", "/home/u"),
            ("NODE_EXTRA_CA_CERTS", "/etc/ca.pem"),
            ("NODE_TLS_REJECT_UNAUTHORIZED", "0"),
            ("ANTHROPIC_API_KEY", "x"),
            ("OPENAI_API_KEY", "x"),
            ("GEMINI_API_KEY", "x"),
            ("GOOGLE_API_KEY", "x"),
            ("GITOODO_ISSUE", "a/b#1"),
            ("GITOODO_WORK", "a/b!1"),
            ("GITOODO_TOKEN", "x"),
            ("FORGEJO_TOKEN", "x"),
            ("RANDOM_THING", "x"),
        ]
        .map(|(k, v)| (OsString::from(k), OsString::from(v)));
        let names: Vec<String> = worker_env(vars)
            .into_iter()
            .map(|(k, _)| k.into_string().unwrap())
            .collect();
        assert!(names.contains(&"PATH".to_owned()));
        assert!(names.contains(&"GITOODO_ISSUE".to_owned()));
        assert!(names.contains(&"GITOODO_WORK".to_owned()));
        assert!(names.contains(&"NODE_EXTRA_CA_CERTS".to_owned()));
        for blocked in [
            "NODE_TLS_REJECT_UNAUTHORIZED",
            "ANTHROPIC_API_KEY",
            "OPENAI_API_KEY",
            "GEMINI_API_KEY",
            "GOOGLE_API_KEY",
            "GITOODO_TOKEN",
            "FORGEJO_TOKEN",
            "RANDOM_THING",
        ] {
            assert!(!names.iter().any(|n| n == blocked), "{blocked} leaked");
        }
    }

    #[test]
    fn a_missing_or_logged_out_agent_is_skipped_with_a_readable_reason() -> std::io::Result<()> {
        let bin = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        let dirs = [bin.path().to_path_buf()];
        for kind in [AgentKind::Codex, AgentKind::Gemini] {
            let WorkerLaunch::Skip { reason } = resolve_in(kind, &dirs, Some(home.path())) else {
                panic!("not installed must skip");
            };
            assert!(!reason.is_empty());
        }
        install(bin.path(), "codex")?;
        install(bin.path(), "gemini")?;
        for kind in [AgentKind::Codex, AgentKind::Gemini] {
            assert!(matches!(
                resolve_in(kind, &dirs, Some(home.path())),
                WorkerLaunch::Skip { .. }
            ));
        }
        std::fs::create_dir_all(home.path().join(".codex")).unwrap();
        std::fs::write(home.path().join(".codex/auth.json"), "{}").unwrap();
        std::fs::create_dir_all(home.path().join(".gemini")).unwrap();
        std::fs::write(home.path().join(".gemini/oauth_creds.json"), "{}").unwrap();
        assert_eq!(
            resolve_in(AgentKind::Codex, &dirs, Some(home.path())),
            WorkerLaunch::Ready {
                program: bin.path().join("codex")
            }
        );
        assert_eq!(
            resolve_in(AgentKind::Gemini, &dirs, Some(home.path())),
            WorkerLaunch::Ready {
                program: bin.path().join("gemini")
            }
        );
        Ok(())
    }
}
