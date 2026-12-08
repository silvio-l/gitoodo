//! The lean start of a worker: an agent session Gitoodo starts for an issue loads only what the
//! work and Gitoodo need, so its tokens go to the work. The user's own MCP servers, plugins,
//! skills and slash commands, memory, output style and the extras a worker never uses (desktop and
//! browser control, image generation, scheduling itself) stay off for that session; the
//! repository's project instructions (`CLAUDE.md`, `AGENTS.md`), Gitoodo's own hooks, the
//! permission mode, the login, the model, the folder trust and the sub-agent switch stay as
//! they are. MCP servers a repository needs are allowed by name in its settings
//! (`worker_mcp_servers`). Everything is a setting of that session only; nothing is written to
//! the agent's configuration. Own sessions (#991) and automations keep the user's full setup.
//!
//! Two halves: the arguments the dispatcher builds ([`claude_args`], [`claude_settings`],
//! [`codex_args`]) and the part only the host that starts the process knows, the names in that
//! computer's agent configuration ([`for_host`]): the plugins a Claude Code user switched on and
//! the MCP servers and hook events of the Codex `config.toml`. Codex refuses to start when a
//! session setting names a server its configuration lacks, so names are never guessed.
//! Documented in `docs/orchestrator/dispatcher.md` ("What a worker loads").

use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// The Claude Code flag that switches skills and slash commands off. A Claude Code worker whose
/// arguments carry it starts lean, and the host that starts it switches the user's plugins off
/// ([`claude_host_args`]).
///
/// At a usage limit Claude Code submits `/rate-limit-options` by itself, the menu that offers
/// to wait, buy more usage or switch plans. With the flag the command does not exist, so the
/// worker's screen shows `Unknown command: /rate-limit-options` once and stays at its prompt.
/// That is wanted: the dispatcher pauses the worker until the reset and then types
/// `continue`, which an open menu would swallow; buying usage is the user's own decision in
/// Claude Code, not a worker's.
pub const CLAUDE_LEAN_FLAG: &str = "--disable-slash-commands";

/// Built-in Claude Code tools a worker never needs: scheduling itself for later (the dispatcher
/// decides when a worker runs) and leaving its worktree for another one. Denied per session;
/// an older Claude Code without them ignores the names.
pub const CLAUDE_EXTRA_TOOLS: [&str; 6] = [
    "CronCreate",
    "CronDelete",
    "CronList",
    "ScheduleWakeup",
    "EnterWorktree",
    "ExitWorktree",
];

/// `--mcp-config` of a worker without MCP servers.
const NO_MCP_SERVERS: &str = r#"{"mcpServers":{}}"#;

/// Codex features a worker starts without (names from `codex features list`, Codex 0.169):
/// plugins (with their skills, MCP servers and hooks), connectors (`apps`), memories, browser
/// and computer control, image generation, tool suggestions and goals. An unknown feature name
/// is ignored by Codex.
pub const CODEX_FEATURES_OFF: [&str; 9] = [
    "plugins",
    "apps",
    "memories",
    "browser_use",
    "computer_use",
    "in_app_browser",
    "image_generation",
    "tool_suggest",
    "goals",
];

/// Codex settings of a lean worker: no skills list in the instructions, no bundled skills.
const CODEX_SETTINGS: [&str; 2] = [
    "skills.include_instructions=false",
    "skills.bundled.enabled=false",
];

/// The session setting that carries a lean Codex worker's allowed MCP servers to the host that
/// starts it (`-c gitoodo_worker_mcp=[…]`). That host replaces it with the switches for its own
/// configuration ([`codex_host_args`]); Codex ignores the key should it ever arrive.
pub const CODEX_MCP_KEY: &str = "gitoodo_worker_mcp";

/// Longest MCP server name a repository may allow, and the most names.
const MAX_NAME: usize = 64;
pub const MAX_SERVERS: usize = 20;

/// Whether `name` can be an allowed MCP server name: letters, digits, `_`, `-` and `.`, at most
/// 64 characters. Codex itself only accepts letters, digits, `_` and `-`.
#[must_use]
pub fn valid_server_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// The allowed MCP server names as stored: trimmed, each once, in the given order.
///
/// # Errors
/// A name with other characters (named in the message) or more than [`MAX_SERVERS`] names.
pub fn normalize_servers(names: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for name in names.iter().map(|n| n.trim()).filter(|n| !n.is_empty()) {
        if !valid_server_name(name) {
            let shown: String = name.chars().take(MAX_NAME).collect();
            return Err(format!(
                "`{shown}` is no MCP server name (letters, digits, `_`, `-` and `.` only)"
            ));
        }
        if !out.iter().any(|n| n == name) {
            out.push(name.to_owned());
        }
    }
    if out.len() > MAX_SERVERS {
        return Err(format!("at most {MAX_SERVERS} MCP servers"));
    }
    Ok(out)
}

/// The lean arguments of a Claude Code worker: skills and slash commands off and, unless the
/// repository allows servers, no MCP server from any configuration (`--strict-mcp-config` with
/// an empty `--mcp-config`). `--mcp-config` takes several values, so the caller puts another
/// option (not the prompt) after these.
#[must_use]
pub fn claude_args(mcp_servers: &[String]) -> Vec<String> {
    let mut args = vec![CLAUDE_LEAN_FLAG.to_owned()];
    if mcp_servers.is_empty() {
        args.extend([
            "--strict-mcp-config".to_owned(),
            "--mcp-config".to_owned(),
            NO_MCP_SERVERS.to_owned(),
        ]);
    }
    args
}

/// The lean entries of a Claude Code worker's `--settings`: no automatic memory and the default
/// output style; with allowed servers, only those load (`allowedMcpServers`, whichever
/// configuration names them).
#[must_use]
pub fn claude_settings(mcp_servers: &[String]) -> Map<String, Value> {
    let mut settings = Map::new();
    settings.insert("autoMemoryEnabled".into(), Value::Bool(false));
    settings.insert("outputStyle".into(), Value::String("default".into()));
    if !mcp_servers.is_empty() {
        let allowed = mcp_servers
            .iter()
            .map(|name| serde_json::json!({ "serverName": name }))
            .collect();
        settings.insert("allowedMcpServers".into(), Value::Array(allowed));
    }
    settings
}

/// The lean session settings of a Codex worker: [`CODEX_FEATURES_OFF`], no skills, and the
/// allowed MCP servers for the starting host ([`CODEX_MCP_KEY`]).
#[must_use]
pub fn codex_args(mcp_servers: &[String]) -> Vec<String> {
    let mut args = Vec::new();
    for feature in CODEX_FEATURES_OFF {
        args.extend(["-c".to_owned(), format!("features.{feature}=false")]);
    }
    for setting in CODEX_SETTINGS {
        args.extend(["-c".to_owned(), setting.to_owned()]);
    }
    let names: Vec<String> = mcp_servers.iter().map(|n| toml_string(n)).collect();
    args.extend([
        "-c".to_owned(),
        format!("{CODEX_MCP_KEY}=[{}]", names.join(",")),
    ]);
    args
}

/// The value of `--allowed-mcp-server-names` of a lean Gemini CLI worker the repository allows
/// no server: Gemini CLI loads every server for an empty list, so the worker names one that
/// cannot exist (a `:` is no allowed server name, [`valid_server_name`]) and none matches.
pub const GEMINI_NO_MCP_SERVER: &str = "gitoodo:none";

/// The lean arguments of a Gemini CLI worker (#1555): no extension (`-e none`; extensions bring
/// context files, MCP servers, commands, skills and hooks) and only the MCP servers the
/// repository allows (`--allowed-mcp-server-names`, one flag per name, [`GEMINI_NO_MCP_SERVER`]
/// for none). The repository's `GEMINI.md`, the user's `settings.json`, login, model and skills
/// stay. Both options take several values, so the caller puts another option after them.
#[must_use]
pub fn gemini_args(mcp_servers: &[String]) -> Vec<String> {
    let mut args = vec!["-e".to_owned(), "none".to_owned()];
    let names: Vec<&str> = if mcp_servers.is_empty() {
        vec![GEMINI_NO_MCP_SERVER]
    } else {
        mcp_servers.iter().map(String::as_str).collect()
    };
    for name in names {
        args.extend(["--allowed-mcp-server-names".to_owned(), name.to_owned()]);
    }
    args
}

/// The value after `--policy` that marks a Gemini CLI worker without sub-agents: Gemini CLI's own
/// user policy folder (`~/.gemini/policies`; Gemini CLI expands `~` with its home, which follows
/// `GEMINI_CLI_HOME`). A `--policy` replaces that folder in Gemini CLI 0.70 instead of adding to
/// it, so the worker names it first and the user's rules keep loading; the host that starts the
/// worker adds Gitoodo's policy after it ([`gemini_host_args`]). A host that does not know the
/// marker starts the worker with the user's folder alone, as before (only `policyPaths` in that
/// host's Gemini settings stay unread there).
pub const GEMINI_POLICY_MARKER: &str = "~/.gemini/policies";

/// The tools that start Gemini CLI's sub-agents: `invoke_agent` (Gemini CLI 0.70) and the
/// built-in agents' names, which older versions offered as tools of their own. Unknown names in
/// a policy rule match nothing.
pub const GEMINI_SUB_AGENT_TOOLS: [&str; 4] = [
    "invoke_agent",
    "codebase_investigator",
    "generalist",
    "cli_help",
];

/// File name of the sub-agent policy in Gitoodo's state folder.
const GEMINI_POLICY_FILE: &str = "gemini-worker-policy.toml";

/// The sub-agent switch of a Gemini CLI session (#952, #1555): when the repository does not
/// allow sub-agents, a policy whose rule denies [`GEMINI_SUB_AGENT_TOOLS`] ([`gemini_policy`]).
/// Gemini CLI leaves a denied tool out of the model's tools, and its system prompt drops the
/// section that tells the model to delegate to sub-agents.
#[must_use]
pub fn gemini_sub_agent_args(sub_agents: bool) -> Vec<String> {
    if sub_agents {
        return Vec::new();
    }
    vec!["--policy".to_owned(), GEMINI_POLICY_MARKER.to_owned()]
}

/// The policy file's text (Gemini CLI's policy engine, TOML): one rule that denies the
/// sub-agent tools in every mode, with the highest priority of its tier.
#[must_use]
pub fn gemini_policy() -> String {
    let tools: Vec<String> = GEMINI_SUB_AGENT_TOOLS
        .iter()
        .map(|t| format!("\"{t}\""))
        .collect();
    format!(
        "# Written by Gitoodo for its Gemini CLI workers: sub-agents are off for this repository.\n\
         [[rule]]\n\
         toolName = [{}]\n\
         decision = \"deny\"\n\
         priority = 999\n\
         denyMessage = \"Sub-agents are off for this repository's workers; do the work in this session.\"\n",
        tools.join(", ")
    )
}

/// A Gemini CLI worker's arguments for this host: after the [`GEMINI_POLICY_MARKER`] pair it adds
/// `--policy` with the path of [`gemini_policy`] in `dir` (Gitoodo's state folder), written when
/// it is missing or differs. Settings files (`settings`, [`gemini_settings_files`]) that name
/// `policyPaths` themselves would be replaced by any `--policy`, so then, without a folder, or
/// when the file cannot be written, the marker pair is removed and the worker starts as before
/// (the brief's rule and the process check still apply). Gemini CLI splits these values at
/// commas: a path with one is left out as well. Other arguments are unchanged.
#[must_use]
pub fn gemini_host_args(args: &[String], dir: Option<&Path>, settings: &[PathBuf]) -> Vec<String> {
    let Some(at) = args
        .windows(2)
        .position(|w| w[0] == "--policy" && w[1] == GEMINI_POLICY_MARKER)
    else {
        return args.to_vec();
    };
    let mut out = args.to_vec();
    if settings.iter().any(|path| settings_name_policy_paths(path)) {
        tracing::info!(
            event = "worker.gemini_policy_skipped",
            "Gemini CLI settings name their own policyPaths; the worker starts without the sub-agent policy"
        );
        out.drain(at..at + 2);
        return out;
    }
    match dir.map(write_gemini_policy) {
        Some(Ok(path)) if !path.to_string_lossy().contains(',') => {
            out.splice(
                at + 2..at + 2,
                ["--policy".to_owned(), path.display().to_string()],
            );
        }
        failed => {
            if let Some(Err(error)) = failed {
                tracing::warn!(event = "worker.gemini_policy_failed", error = %error, "cannot write the Gemini CLI sub-agent policy; the worker starts without it");
            }
            out.drain(at..at + 2);
        }
    }
    out
}

/// The Gemini CLI settings files of this host that can name `policyPaths`: the user's
/// `<gemini_home>/settings.json` and the system's (`GEMINI_CLI_SYSTEM_SETTINGS_PATH`, else the
/// platform's path). A repository's own `.gemini/settings.json` is not read here.
#[must_use]
pub fn gemini_settings_files(gemini_home: &Path, system: Option<String>) -> Vec<PathBuf> {
    let system = system
        .filter(|p| !p.trim().is_empty())
        .map_or_else(gemini_system_settings, PathBuf::from);
    vec![gemini_home.join("settings.json"), system]
}

/// The platform's path of Gemini CLI's system settings.
fn gemini_system_settings() -> PathBuf {
    if cfg!(target_os = "macos") {
        PathBuf::from("/Library/Application Support/GeminiCli/settings.json")
    } else if cfg!(windows) {
        PathBuf::from(r"C:\ProgramData\gemini-cli\settings.json")
    } else {
        PathBuf::from("/etc/gemini-cli/settings.json")
    }
}

/// Whether the Gemini CLI settings file at `path` names `policyPaths`: a non-empty list in plain
/// JSON, or the key anywhere in a file that is not plain JSON (comments). A missing file does not.
fn settings_name_policy_paths(path: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(value) => value
            .get("policyPaths")
            .is_some_and(|v| v.as_array().is_none_or(|a| !a.is_empty())),
        Err(_) => text.contains("policyPaths"),
    }
}

/// Writes [`gemini_policy`] into `dir` unless it is there already (atomically, so a worker
/// starting at the same time never reads half a file); its path.
fn write_gemini_policy(dir: &Path) -> Result<PathBuf, crate::store::StoreError> {
    let path = dir.join(GEMINI_POLICY_FILE);
    let text = gemini_policy();
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        crate::store::fsutil::write_atomic(&path, text.as_bytes())?;
    }
    Ok(path)
}

/// The arguments of `program` as the host that starts it runs them: a lean worker's are
/// completed from this computer's agent configuration ([`claude_host_args`],
/// [`codex_host_args`]); everything else is returned unchanged. `var` reads the environment the
/// agent will see (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`); `home` is the user's home folder.
#[must_use]
pub fn for_host(
    program: &Path,
    args: &[String],
    var: &dyn Fn(&str) -> Option<String>,
    home: Option<&Path>,
) -> Vec<String> {
    let stem = program
        .file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase());
    let dir = |name: &str, default: &str| {
        var(name)
            .filter(|d| !d.trim().is_empty())
            .map(PathBuf::from)
            .or_else(|| home.map(|h| h.join(default)))
    };
    match stem.as_deref() {
        Some("claude") => claude_host_args(args, dir("CLAUDE_CONFIG_DIR", ".claude").as_deref()),
        Some("codex") => codex_host_args(args, dir("CODEX_HOME", ".codex").as_deref()),
        Some("gemini") => {
            let settings = var("GEMINI_CLI_HOME")
                .filter(|d| !d.trim().is_empty())
                .map(PathBuf::from)
                .or_else(|| home.map(Path::to_path_buf))
                .map_or_else(Vec::new, |h| {
                    gemini_settings_files(
                        &h.join(".gemini"),
                        var("GEMINI_CLI_SYSTEM_SETTINGS_PATH"),
                    )
                });
            gemini_host_args(args, crate::paths::state_dir().ok().as_deref(), &settings)
        }
        _ => args.to_vec(),
    }
}

/// A lean Claude Code worker's arguments ([`CLAUDE_LEAN_FLAG`]) with every plugin the user
/// switched on in `<config_dir>/settings.json` switched off for the session (`enabledPlugins`
/// in the worker's `--settings`); plugins bring skills, agents, hooks, MCP and language servers.
/// A repository's own plugins (its `.claude/settings.json`) stay. Other arguments, and lean
/// ones without user plugins, are returned unchanged.
#[must_use]
pub fn claude_host_args(args: &[String], config_dir: Option<&Path>) -> Vec<String> {
    let mut out = args.to_vec();
    if !args.iter().any(|a| a == CLAUDE_LEAN_FLAG) {
        return out;
    }
    let plugins = config_dir.map(user_plugins).unwrap_or_default();
    if plugins.is_empty() {
        return out;
    }
    let off: Map<String, Value> = plugins
        .into_iter()
        .map(|p| (p, Value::Bool(false)))
        .collect();
    match out.iter().position(|a| a == "--settings") {
        Some(at) if at + 1 < out.len() => {
            // Gitoodo's own settings are always JSON; a settings file is left alone.
            if let Ok(Value::Object(mut settings)) = serde_json::from_str::<Value>(&out[at + 1]) {
                settings.insert("enabledPlugins".into(), Value::Object(off));
                out[at + 1] = Value::Object(settings).to_string();
            }
        }
        _ => {
            let settings = serde_json::json!({ "enabledPlugins": off });
            out.splice(0..0, ["--settings".to_owned(), settings.to_string()]);
        }
    }
    out
}

/// The plugins switched on in `<config_dir>/settings.json` (`enabledPlugins`); none when the
/// file is missing or unreadable.
fn user_plugins(config_dir: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(config_dir.join("settings.json")) else {
        return Vec::new();
    };
    let Ok(Value::Object(settings)) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    let Some(Value::Object(plugins)) = settings.get("enabledPlugins") else {
        return Vec::new();
    };
    plugins
        .iter()
        .filter(|(_, on)| on.as_bool() == Some(true))
        .map(|(name, _)| name.clone())
        .collect()
}

/// A lean Codex worker's arguments ([`CODEX_MCP_KEY`]) for this host: the key goes, and in its
/// place every MCP server of `<codex_home>/config.toml` the repository does not allow is
/// switched off (`-c mcp_servers.<name>.enabled=false`), and every hook event of that file that
/// Gitoodo does not set itself is emptied (`-c hooks.<Event>=[]`), so the user's hooks do not run
/// in the worker. Only names the file holds and Codex can address are used. Other arguments are
/// returned unchanged.
#[must_use]
pub fn codex_host_args(args: &[String], codex_home: Option<&Path>) -> Vec<String> {
    let prefix = format!("{CODEX_MCP_KEY}=");
    let Some(at) = args
        .windows(2)
        .position(|w| w[0] == "-c" && w[1].starts_with(&prefix))
    else {
        return args.to_vec();
    };
    let allowed: Vec<String> = toml::from_str::<toml::Table>(&args[at + 1])
        .ok()
        .and_then(|t| t.get(CODEX_MCP_KEY).cloned())
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    let config = codex_home.and_then(codex_config).unwrap_or_default();
    let mut host = Vec::new();
    if let Some(toml::Value::Table(servers)) = config.get("mcp_servers") {
        for name in servers.keys() {
            if bare_key(name) && !allowed.contains(name) {
                host.extend(["-c".to_owned(), format!("mcp_servers.{name}.enabled=false")]);
            }
        }
    }
    if let Some(toml::Value::Table(hooks)) = config.get("hooks") {
        let ours = super::worker::CODEX_HOOKS.map(|(event, _)| event);
        for (event, value) in hooks {
            if value.is_array() && bare_key(event) && !ours.contains(&event.as_str()) {
                host.extend(["-c".to_owned(), format!("hooks.{event}=[]")]);
            }
        }
    }
    let mut out = args[..at].to_vec();
    out.extend(host);
    out.extend_from_slice(&args[at + 2..]);
    out
}

/// `<codex_home>/config.toml` as a table; `None` when missing or not TOML.
fn codex_config(codex_home: &Path) -> Option<toml::Table> {
    let text = std::fs::read_to_string(codex_home.join("config.toml")).ok()?;
    toml::from_str(&text).ok()
}

/// Whether `key` can stand unquoted in a Codex `-c` path (Codex splits the path at dots and
/// takes quotes literally).
fn bare_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

/// `text` as a TOML basic string.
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

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    /// The `-c` values that follow `-c` in `args`.
    fn overrides(args: &[String]) -> Vec<&str> {
        args.windows(2)
            .filter(|w| w[0] == "-c")
            .map(|w| w[1].as_str())
            .collect()
    }

    #[test]
    fn server_names_are_checked_trimmed_and_kept_once() {
        assert_eq!(
            normalize_servers(&strings(&[" docs ", "", "docs", "my_db-2", "a.b"])).unwrap(),
            ["docs", "my_db-2", "a.b"]
        );
        let long = "n".repeat(65);
        for bad in ["a b", "x=1", "\"q\"", "a/b", long.as_str()] {
            assert!(normalize_servers(&strings(&[bad])).is_err(), "{bad}");
        }
        let many: Vec<String> = (0..=MAX_SERVERS).map(|i| format!("s{i}")).collect();
        assert!(normalize_servers(&many).is_err());
    }

    #[test]
    fn a_claude_worker_starts_without_mcp_servers_skills_and_memory() {
        assert_eq!(
            claude_args(&[]),
            [
                "--disable-slash-commands",
                "--strict-mcp-config",
                "--mcp-config",
                r#"{"mcpServers":{}}"#
            ]
        );
        let settings = Value::Object(claude_settings(&[]));
        assert_eq!(settings["autoMemoryEnabled"], false);
        assert_eq!(settings["outputStyle"], "default");
        assert!(settings.get("allowedMcpServers").is_none());
    }

    /// Claude Code's own `/rate-limit-options` menu stays shut in a worker ([`CLAUDE_LEAN_FLAG`]):
    /// every lean argument list keeps the flag, also with servers allowed.
    #[test]
    fn a_worker_at_its_usage_limit_gets_no_limit_menu() {
        assert!(claude_args(&[]).iter().any(|a| a == CLAUDE_LEAN_FLAG));
        assert!(
            claude_args(&["github".to_owned()])
                .iter()
                .any(|a| a == CLAUDE_LEAN_FLAG)
        );
    }

    #[test]
    fn a_repository_can_allow_named_mcp_servers_for_claude() {
        let allowed = strings(&["docs", "db"]);
        // The servers load from wherever the user configured them, filtered by name.
        assert_eq!(claude_args(&allowed), ["--disable-slash-commands"]);
        let settings = Value::Object(claude_settings(&allowed));
        assert_eq!(
            settings["allowedMcpServers"],
            serde_json::json!([{"serverName": "docs"}, {"serverName": "db"}])
        );
    }

    #[test]
    fn a_codex_worker_switches_off_plugins_skills_and_extras() {
        let args = codex_args(&[]);
        let set = overrides(&args);
        for feature in ["plugins", "apps", "memories", "computer_use", "browser_use"] {
            assert!(set.contains(&format!("features.{feature}=false").as_str()));
        }
        assert!(set.contains(&"skills.include_instructions=false"));
        assert!(set.contains(&"gitoodo_worker_mcp=[]"));
        let allowed = codex_args(&strings(&["docs", "a\"b"]));
        assert!(overrides(&allowed).contains(&r#"gitoodo_worker_mcp=["docs","a\"b"]"#));
    }

    fn home_with(files: &[(&str, &str)]) -> tempfile::TempDir {
        let home = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let path = home.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        home
    }

    const CODEX_CONFIG: &str = r#"
model = "m"
[mcp_servers.docs]
command = "docs-mcp"
[mcp_servers.mail]
url = "https://mail.example/mcp"
[mcp_servers."has.dot"]
command = "x"
[hooks]
SessionStart = [{ hooks = [{ type = "command", command = "echo hi" }] }]
Stop = [{ hooks = [{ type = "command", command = "notify" }] }]
[hooks.state]
"x:hooks.json:stop:0:0" = { trusted_hash = "h" }
"#;

    #[test]
    fn the_codex_host_switches_off_the_servers_and_hooks_of_its_own_config() {
        let home = home_with(&[(".codex/config.toml", CODEX_CONFIG)]);
        let mut args = strings(&["--no-daemon"]);
        args.extend(codex_args(&strings(&["docs"])));
        args.extend(strings(&["--", "do it"]));
        let host = for_host(Path::new("/bin/codex"), &args, &|_| None, Some(home.path()));
        let set = overrides(&host);
        assert!(set.contains(&"mcp_servers.mail.enabled=false"), "{host:?}");
        assert!(
            !set.iter().any(|s| s.starts_with("mcp_servers.docs")),
            "allowed"
        );
        assert!(
            !set.iter().any(|s| s.contains("has.dot")),
            "not addressable"
        );
        assert!(set.contains(&"hooks.SessionStart=[]"));
        // Gitoodo sets Stop itself; `state` is no event.
        assert!(!set.contains(&"hooks.Stop=[]"));
        assert!(!set.iter().any(|s| s.starts_with("hooks.state")));
        assert!(
            !set.iter().any(|s| s.starts_with(CODEX_MCP_KEY)),
            "marker gone"
        );
        assert_eq!(host[0], "--no-daemon");
        assert_eq!(host[host.len() - 2..], ["--", "do it"]);
        // CODEX_HOME wins over the home folder.
        let other = home_with(&[("config.toml", "[mcp_servers.solo]\ncommand = \"s\"\n")]);
        let dir = other.path().display().to_string();
        let host = for_host(
            Path::new("codex.exe"),
            &args,
            &|name| (name == "CODEX_HOME").then(|| dir.clone()),
            Some(home.path()),
        );
        assert_eq!(
            overrides(&host)
                .into_iter()
                .filter(|s| s.starts_with("mcp_servers."))
                .collect::<Vec<_>>(),
            ["mcp_servers.solo.enabled=false"]
        );
    }

    #[test]
    fn a_codex_host_without_config_only_drops_the_marker() {
        let home = tempfile::tempdir().unwrap();
        let mut args = codex_args(&[]);
        args.extend(strings(&["--", "p"]));
        let host = codex_host_args(&args, Some(home.path()));
        assert_eq!(host.len(), args.len() - 2);
        assert!(!host.iter().any(|a| a.starts_with(CODEX_MCP_KEY)));
        // A broken config switches nothing off by guesswork.
        std::fs::write(home.path().join("config.toml"), "not = [toml").unwrap();
        assert_eq!(codex_host_args(&args, Some(home.path())), host);
        // Arguments without the marker (own sessions, automations) stay as they are.
        let plain = strings(&["--no-daemon", "--", "p"]);
        assert_eq!(codex_host_args(&plain, Some(home.path())), plain);
    }

    const CLAUDE_SETTINGS: &str = r#"{
  "model": "opus",
  "enabledPlugins": { "warp@market": true, "old@market": false, "lsp@official": true }
}"#;

    #[test]
    fn the_claude_host_switches_off_the_users_plugins() {
        let home = home_with(&[(".claude/settings.json", CLAUDE_SETTINGS)]);
        let mut args = strings(&["--dangerously-skip-permissions"]);
        args.extend(claude_args(&[]));
        args.extend(strings(&[
            "--settings",
            r#"{"hooks":{"Stop":[]},"autoMemoryEnabled":false}"#,
            "do it",
        ]));
        let host = for_host(
            Path::new("/usr/local/bin/claude"),
            &args,
            &|_| None,
            Some(home.path()),
        );
        assert_eq!(host.len(), args.len());
        let at = host.iter().position(|a| a == "--settings").unwrap();
        let settings: Value = serde_json::from_str(&host[at + 1]).unwrap();
        assert_eq!(
            settings["enabledPlugins"],
            serde_json::json!({"warp@market": false, "lsp@official": false})
        );
        assert_eq!(settings["hooks"], serde_json::json!({"Stop": []}), "kept");
        assert_eq!(settings["autoMemoryEnabled"], false);
        assert_eq!(host.last().unwrap(), "do it");
        // CLAUDE_CONFIG_DIR wins; without plugins nothing changes.
        let empty = home_with(&[("settings.json", "{}")]);
        let dir = empty.path().display().to_string();
        let var = move |name: &str| (name == "CLAUDE_CONFIG_DIR").then(|| dir.clone());
        assert_eq!(
            for_host(Path::new("claude"), &args, &var, Some(home.path())),
            args
        );
        // Without its own `--settings` the switch comes first, never after the prompt.
        let bare = strings(&["--disable-slash-commands", "p"]);
        let host = claude_host_args(&bare, Some(&home.path().join(".claude")));
        assert_eq!(host[0], "--settings");
        assert_eq!(host[host.len() - 1], "p");
    }

    /// #1555: a lean Gemini CLI worker starts without extensions and without MCP servers unless
    /// the repository allows them by name; Gemini CLI loads every server for an empty list.
    #[test]
    fn a_gemini_worker_starts_without_extensions_and_mcp_servers() {
        assert_eq!(
            gemini_args(&[]),
            [
                "-e",
                "none",
                "--allowed-mcp-server-names",
                GEMINI_NO_MCP_SERVER
            ]
        );
        assert!(
            !valid_server_name(GEMINI_NO_MCP_SERVER),
            "never a real name"
        );
        assert_eq!(
            gemini_args(&strings(&["tracker", "docs"])),
            [
                "-e",
                "none",
                "--allowed-mcp-server-names",
                "tracker",
                "--allowed-mcp-server-names",
                "docs"
            ]
        );
    }

    /// #1555: sub-agents off means a policy that denies their tools; the host writes it into
    /// Gitoodo's state folder and names it after the user's own policy folder (a `--policy`
    /// replaces that folder in Gemini CLI), once, atomically and only when it changed.
    #[test]
    fn the_gemini_host_writes_the_sub_agent_policy() {
        assert!(gemini_sub_agent_args(true).is_empty());
        assert_eq!(
            gemini_sub_agent_args(false),
            ["--policy", "~/.gemini/policies"],
            "an older host passes the user's own folder alone"
        );
        let mut args = strings(&["--yolo"]);
        args.extend(gemini_sub_agent_args(false));
        args.extend(strings(&["-p", "do it"]));
        let state = tempfile::tempdir().unwrap();
        let dir = state.path().join("state");
        let gemini = state.path().join("home/.gemini");
        let settings = gemini_settings_files(
            &gemini,
            Some(state.path().join("system.json").display().to_string()),
        );
        let host = gemini_host_args(&args, Some(&dir), &settings);
        let path = dir.join(GEMINI_POLICY_FILE);
        assert_eq!(
            host,
            [
                "--yolo",
                "--policy",
                GEMINI_POLICY_MARKER,
                "--policy",
                &path.display().to_string(),
                "-p",
                "do it"
            ]
        );
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, gemini_policy());
        let policy: toml::Table = text.parse().unwrap();
        let rule = &policy["rule"].as_array().unwrap()[0];
        assert_eq!(rule["decision"].as_str(), Some("deny"));
        let tools: Vec<&str> = rule["toolName"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(toml::Value::as_str)
            .collect();
        assert_eq!(tools, GEMINI_SUB_AGENT_TOOLS);
        assert!(
            rule.get("argsPattern").is_none(),
            "a global rule hides the tool"
        );
        assert!(rule.get("modes").is_none(), "every mode, yolo included");
        // An outdated file is replaced; the next worker reuses it.
        std::fs::write(&path, "old").unwrap();
        assert_eq!(gemini_host_args(&args, Some(&dir), &settings), host);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), gemini_policy());
        let before = ["--yolo", "-p", "do it"];
        // Without a state folder the worker starts as before.
        assert_eq!(gemini_host_args(&args, None, &settings), before);
        // A folder that cannot be written (a file in its place) leaves the policy out too.
        let blocked = state.path().join("file");
        std::fs::write(&blocked, "").unwrap();
        assert_eq!(
            gemini_host_args(&args, Some(&blocked.join("sub")), &settings),
            before
        );
        // A comma would split the path in two.
        assert_eq!(
            gemini_host_args(&args, Some(&state.path().join("a,b")), &settings),
            before
        );
        // Arguments without the marker stay as they are.
        assert_eq!(
            gemini_host_args(&strings(&["--yolo", "-p", "x"]), Some(&dir), &settings),
            ["--yolo", "-p", "x"]
        );
    }

    /// #1555: settings that name their own `policyPaths` would be replaced by any `--policy`,
    /// so the worker then starts without Gitoodo's policy; an empty list or none does not count.
    #[test]
    fn gemini_settings_with_own_policy_paths_keep_them() {
        let state = tempfile::tempdir().unwrap();
        let dir = state.path().join("state");
        let gemini = state.path().join(".gemini");
        std::fs::create_dir_all(&gemini).unwrap();
        let system = state.path().join("system.json");
        let settings = gemini_settings_files(&gemini, Some(system.display().to_string()));
        assert_eq!(settings, [gemini.join("settings.json"), system.clone()]);
        let args = strings(&["--yolo", "--policy", GEMINI_POLICY_MARKER, "-p", "p"]);
        let lean = |settings: &[PathBuf]| gemini_host_args(&args, Some(&dir), settings).len();
        for (file, text, kept) in [
            (
                &gemini.join("settings.json"),
                r#"{"model":{"name":"pro"}}"#,
                true,
            ),
            (&gemini.join("settings.json"), r#"{"policyPaths":[]}"#, true),
            (
                &gemini.join("settings.json"),
                r#"{"policyPaths":["~/p"]}"#,
                false,
            ),
            (
                &gemini.join("settings.json"),
                "{ // mine\n \"policyPaths\": [\"~/p\"] }",
                false,
            ),
            (&gemini.join("settings.json"), "{ // mine\n }", true),
            (&system, r#"{"policyPaths":["/etc/p"]}"#, false),
        ] {
            let _ = std::fs::remove_file(gemini.join("settings.json"));
            let _ = std::fs::remove_file(&system);
            std::fs::write(file, text).unwrap();
            assert_eq!(lean(&settings) == 7, kept, "{text}");
            if !kept {
                assert_eq!(
                    gemini_host_args(&args, Some(&dir), &settings),
                    ["--yolo", "-p", "p"]
                );
            }
        }
        // The platform's system settings when the variable is empty.
        assert_ne!(gemini_settings_files(&gemini, Some(" ".into()))[1], system);
    }

    #[test]
    fn sessions_that_are_not_lean_keep_the_users_setup() {
        let home = home_with(&[
            (".claude/settings.json", CLAUDE_SETTINGS),
            (".codex/config.toml", CODEX_CONFIG),
        ]);
        let own = strings(&["--append-system-prompt", "primer"]);
        assert_eq!(
            for_host(Path::new("claude"), &own, &|_| None, Some(home.path())),
            own
        );
        let codex = strings(&["-c", "projects={}", "--", "primer"]);
        assert_eq!(
            for_host(Path::new("codex"), &codex, &|_| None, Some(home.path())),
            codex
        );
        let gemini = strings(&["--yolo", "-p", "x"]);
        assert_eq!(
            for_host(Path::new("gemini"), &gemini, &|_| None, Some(home.path())),
            gemini
        );
    }
}
