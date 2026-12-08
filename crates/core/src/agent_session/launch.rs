//! How an agent session is started (#433), as data: the interactive agent command, the small
//! launcher script that strips credentials from the environment and sets the window title, and
//! the command that opens the system terminal with that script. Nothing here runs anything.

use crate::agent::AgentKind;
use crate::agent::worker::{
    antigravity_effort_args, antigravity_session_settings, antigravity_trusted_folders,
    claude_effort_args, claude_session_settings, codex_effort_args, codex_trust_args,
    permission_args, pi_effort_args,
};
use crate::orchestration::config::WorkerPermissions;
use std::path::{Path, PathBuf};

/// The interactive program of `kind` (Codex runs as `codex`, not its ACP adapter).
#[must_use]
pub const fn interactive_program(kind: AgentKind) -> &'static str {
    match kind {
        AgentKind::ClaudeCode => "claude",
        AgentKind::Gemini => "gemini",
        AgentKind::Antigravity => "agy",
        AgentKind::Codex => "codex",
        AgentKind::OpenCode => "opencode",
        AgentKind::Pi => "pi",
        // No terminal UI: own sessions do not offer the ACP agent ([`has_terminal_ui`]).
        AgentKind::Acp => "",
    }
}

/// Whether `kind` has a terminal UI a person can work in (own sessions, #433): every agent but
/// the ACP agent, which only speaks the protocol (#1821).
#[must_use]
pub const fn has_terminal_ui(kind: AgentKind) -> bool {
    !matches!(kind, AgentKind::Acp)
}

/// Appended for agents that get the primer as their first prompt: they answer it at once, so
/// the answer is kept to one line and no work starts.
const ACK: &str = "\nReply to this message with one short line saying you are ready, nothing else.";

/// How a session the person starts may act: the permission mode of the repository's workers and
/// the clone's git directory a worktree commits into, so the session runs under the same
/// conditions as a worker (no prompts and no sandbox by default, the agent's own checks and
/// sandbox when the repository's workers run guarded), and the folders it trusts.
#[derive(Debug, Clone, Copy)]
pub struct Access<'a> {
    pub permissions: WorkerPermissions,
    pub git_dir: Option<&'a Path>,
    pub trusted: &'a [PathBuf],
}

/// One program with its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentCommand {
    pub program: PathBuf,
    pub args: Vec<String>,
}

/// The interactive agent with the primer: Claude Code takes it as an appended system prompt and
/// waits without a first prompt; Gemini CLI (`--prompt-interactive`) and Codex (positional
/// prompt) take it as their first prompt and stay interactive. Never print/headless mode.
#[must_use]
pub fn agent_command(
    kind: AgentKind,
    program: PathBuf,
    primer: &str,
    model: Option<&str>,
    access: &Access<'_>,
) -> AgentCommand {
    let mut args = common_args(kind, model, access);
    match kind {
        AgentKind::ClaudeCode => {
            args.push("--append-system-prompt".into());
            args.push(primer.into());
        }
        AgentKind::Gemini | AgentKind::Antigravity => {
            args.push("--prompt-interactive".into());
            args.push(format!("{primer}{ACK}"));
        }
        AgentKind::Codex => {
            args.push("--".into());
            args.push(format!("{primer}{ACK}"));
        }
        // Pi takes the primer into its system prompt and waits, like Claude Code.
        AgentKind::Pi => {
            args.push("--append-system-prompt".into());
            args.push(primer.into());
        }
        AgentKind::OpenCode => {
            args.push("--prompt".into());
            args.push(format!("{primer}{ACK}"));
        }
        AgentKind::Acp => {}
    }
    AgentCommand { program, args }
}

/// The session command `command` ([`agent_command`]) that resumes the agent's session `session`
/// instead of starting a new one: the start of an own session the person reconnects after an
/// update cut it off from the local network. Claude Code gets `--resume <id>` and keeps its
/// primer as the appended system prompt; Codex becomes `codex resume [options] -- <id>`. Neither
/// gets a first prompt: the agent waits for the person as before. Without a session (none found,
/// Gemini CLI) the command starts the agent afresh with its primer.
#[must_use]
pub fn resumed_command(
    kind: AgentKind,
    command: AgentCommand,
    session: Option<&str>,
) -> AgentCommand {
    let Some(id) = session.filter(|id| crate::agent::cleanup::is_session_id(id)) else {
        return command;
    };
    let AgentCommand { program, args } = command;
    let args = match kind {
        AgentKind::ClaudeCode => ["--resume".to_owned(), id.to_owned()]
            .into_iter()
            .chain(args)
            .collect(),
        AgentKind::Codex => {
            let options = args.iter().take_while(|a| *a != "--").cloned();
            std::iter::once("resume".to_owned())
                .chain(options)
                .chain(["--".to_owned(), id.to_owned()])
                .collect()
        }
        AgentKind::Antigravity => ["--conversation".to_owned(), id.to_owned()]
            .into_iter()
            .chain(args)
            .collect(),
        AgentKind::Gemini | AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp => args,
    };
    AgentCommand { program, args }
}

/// The interactive agent that starts working on `task` at once, as its first prompt, and stays
/// interactive for the person's answers: the session the person opens to solve a stuck issue
/// (#1212). Claude Code and Codex take the task as a positional prompt, Gemini CLI through
/// `--prompt-interactive`. Never print/headless mode.
#[must_use]
pub fn task_command(
    kind: AgentKind,
    program: PathBuf,
    task: &str,
    model: Option<&str>,
    access: &Access<'_>,
) -> AgentCommand {
    let mut args = common_args(kind, model, access);
    match kind {
        AgentKind::ClaudeCode => args.push(task.into()),
        AgentKind::Gemini | AgentKind::Antigravity => {
            args.push("--prompt-interactive".into());
            args.push(task.into());
        }
        AgentKind::Codex | AgentKind::Pi => {
            args.push("--".into());
            args.push(task.into());
        }
        AgentKind::OpenCode => {
            args.push("--prompt".into());
            args.push(task.into());
        }
        AgentKind::Acp => {}
    }
    AgentCommand { program, args }
}

/// The arguments before the opening text: the workers' permission, sandbox and startup
/// arguments ([`permission_args`]), Codex's folder trust in the same mode, Claude's and
/// Antigravity's session settings ([`claude_session_settings`]: no bypass confirmation when
/// unattended; [`antigravity_session_settings`]: folder trust and mode settings), then the
/// model. No worker hooks, brief or tool restrictions: the session is the person's own.
fn common_args(kind: AgentKind, model: Option<&str>, access: &Access<'_>) -> Vec<String> {
    let mut args = permission_args(kind, access.permissions, access.git_dir);
    if kind == AgentKind::Codex {
        args.extend(codex_effort_args());
        // Codex would otherwise stop at its folder-trust question in every fresh worktree;
        // trusted like an unattended worker's worktree, untrusted like a guarded one's.
        let trust = codex_trust_args(&args, access.trusted);
        args.extend(trust);
    }
    if kind == AgentKind::ClaudeCode {
        let settings = claude_session_settings(access.permissions);
        if !settings.is_empty() {
            args.push(SETTINGS_FLAG.into());
            args.push(serde_json::Value::Object(settings).to_string());
        }
        args.extend(claude_effort_args(model));
    }
    if kind == AgentKind::Antigravity {
        let trusted = antigravity_trusted_folders(&args, access.trusted);
        let settings = antigravity_session_settings(access.permissions, &trusted);
        if !settings.is_empty() {
            args.push(SETTINGS_FLAG.into());
            args.push(serde_json::Value::Object(settings).to_string());
        }
        args.extend(antigravity_effort_args(model));
    }
    if kind == AgentKind::Pi {
        args.extend(pi_effort_args());
    }
    if let Some(model) = model {
        args.push("--model".into());
        args.push(model.into());
    }
    args
}

/// Claude Code's and Antigravity's option for session settings (inline JSON).
const SETTINGS_FLAG: &str = "--settings";

/// The launcher script's language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Posix,
    PowerShell,
}

impl Shell {
    #[must_use]
    pub const fn for_this_os() -> Self {
        if cfg!(windows) {
            Self::PowerShell
        } else {
            Self::Posix
        }
    }

    const fn extension(self) -> &'static str {
        match self {
            Self::Posix => "sh",
            Self::PowerShell => "ps1",
        }
    }
}

/// `gitoodo-agent-<repo slug>-<stamp>.<ext>`.
#[must_use]
pub fn script_file_name(shell: Shell, repo: &str, stamp: &str) -> String {
    let slug: String = repo
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!("gitoodo-agent-{slug}-{stamp}.{}", shell.extension())
}

/// POSIX patterns for credential-like variable names the launcher removes.
const SECRET_PATTERNS: [&str; 6] = [
    "*_API_KEY",
    "*_API_KEY_*",
    "*TOKEN*",
    "*_SECRET",
    "*_PASSWORD",
    "*CREDENTIALS*",
];

/// Exact credential names filtered by both app-internal and system-terminal launches.
pub(crate) const EXACT_CREDENTIAL_NAMES: &[&str] = &["AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY"];

/// Match an ASCII credential name in any letter case in a POSIX `case` pattern.
fn posix_credential_pattern(name: &str) -> String {
    name.chars()
        .map(|ch| {
            if ch.is_ascii_uppercase() {
                format!("[{ch}{}]", ch.to_ascii_lowercase())
            } else {
                ch.to_string()
            }
        })
        .collect()
}

/// Markers an agent leaves for its own child processes; a session the person opens is a fresh
/// top-level session, so it must not inherit them (else it e.g. stops saving its transcript).
pub const SESSION_MARKERS: &[&str] = &[
    "CLAUDECODE",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_SSE_PORT",
    "CLAUDE_CODE_VERSION",
    "CODEX_SANDBOX",
    "CODEX_THREAD_ID",
];

fn sh_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// Shell lines that append `pairs` to the git configuration in the environment, after the
/// entries a `GIT_CONFIG_COUNT` of the terminal already names. Empty without pairs.
fn git_config_lines(shell: Shell, pairs: &[(String, String)]) -> String {
    if pairs.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    match shell {
        Shell::Posix => {
            out.push_str("n=${GIT_CONFIG_COUNT:-0}\n");
            for (key, value) in pairs {
                out.push_str(&format!(
                    "export GIT_CONFIG_KEY_$n={} GIT_CONFIG_VALUE_$n={}; n=$((n+1))\n",
                    sh_quote(key),
                    sh_quote(value)
                ));
            }
            out.push_str("export GIT_CONFIG_COUNT=$n\n");
        }
        Shell::PowerShell => {
            // PowerShell removes a variable set to an empty value, and git refuses a missing
            // `GIT_CONFIG_VALUE_<n>`: the pairs go into `GIT_CONFIG_PARAMETERS` (git's own
            // `-c` list, `'key'='value'` each), where the empty value of the reset survives.
            let quote = |text: &str| format!("'{}'", text.replace('\'', r"'\''"));
            let list: Vec<String> = pairs
                .iter()
                .map(|(key, value)| format!("{}={}", quote(key), quote(value)))
                .collect();
            out.push_str(&format!(
                "$p = {}; if ($env:GIT_CONFIG_PARAMETERS) {{ $p = \"$($env:GIT_CONFIG_PARAMETERS) $p\" }}; \
                 $env:GIT_CONFIG_PARAMETERS = $p\r\n",
                ps_quote(&list.join(" "))
            ));
        }
    }
    out
}

fn ps_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// A window title without control characters and terminal or shell separators.
fn clean_title(title: &str) -> String {
    title
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(
                    c,
                    ';' | '"'
                        | '\''
                        | '`'
                        | '$'
                        | '\\'
                        | '&'
                        | '|'
                        | '>'
                        | '<'
                        | '^'
                        | '%'
                        | '!'
                        | '('
                        | ')'
                )
        })
        .collect()
}

/// The launcher script: sets the window title, removes credential variables, deletes itself,
/// enters `cwd` and replaces itself with the agent. On Windows newlines and double quotes in
/// arguments do not survive native argument passing, so they are flattened there; the inline
/// JSON of `--settings` would not survive that, so it is left out (the person at that terminal
/// answers Claude's one-time bypass confirmation; workers and in-app sessions never see it).
#[must_use]
pub fn script(shell: Shell, title: &str, cwd: &Path, command: &AgentCommand) -> String {
    script_with_git(shell, title, cwd, command, &[])
}

/// [`script`] that also adds `git` as git configuration of the session after the terminal's own
/// (`GIT_CONFIG_COUNT`, `crate::session_git`): the session's `git push` to a forge host with an
/// orchestrator account authenticates as that account. The pairs hold no secret.
#[must_use]
pub fn script_with_git(
    shell: Shell,
    title: &str,
    cwd: &Path,
    command: &AgentCommand,
    git: &[(String, String)],
) -> String {
    let title = clean_title(title);
    let git = git_config_lines(shell, git);
    let markers = SESSION_MARKERS.join("|");
    match shell {
        Shell::Posix => {
            let patterns = SECRET_PATTERNS.join("|");
            let credentials = EXACT_CREDENTIAL_NAMES
                .iter()
                .map(|name| posix_credential_pattern(name))
                .collect::<Vec<_>>()
                .join("|");
            let args: Vec<String> = command.args.iter().map(|a| sh_quote(a)).collect();
            format!(
                "#!/bin/sh\n\
                 # Gitoodo agent session (#433); deletes itself on start.\n\
                 printf '\\033]0;%s\\007' {title}\n\
                 for name in $(env | sed -n 's/^\\([A-Za-z_][A-Za-z0-9_]*\\)=.*/\\1/p'); do\n  \
                 case \"$name\" in {patterns}|{markers}|{credentials}) unset \"$name\" ;; esac\n\
                 done\n\
                 rm -f \"$0\"\n\
                 {git}\
                 cd {cwd} || exit 1\n\
                 exec {program} {args}\n",
                title = sh_quote(&title),
                cwd = sh_quote(&cwd.to_string_lossy()),
                program = sh_quote(&command.program.to_string_lossy()),
                args = args.join(" "),
            )
        }
        Shell::PowerShell => {
            let credentials = EXACT_CREDENTIAL_NAMES.join("|");
            let regex = format!(
                "(_API_KEY|TOKEN|_SECRET|_PASSWORD|CREDENTIALS|^({markers}|{credentials})$)"
            );
            let mut args: Vec<String> = Vec::with_capacity(command.args.len());
            let mut given = command.args.iter();
            while let Some(a) = given.next() {
                if a == SETTINGS_FLAG {
                    given.next();
                    continue;
                }
                args.push(ps_quote(&a.replace(['\r', '\n'], " ").replace('"', "'")));
            }
            format!(
                "# Gitoodo agent session (#433); deletes itself on start.\r\n\
                 $Host.UI.RawUI.WindowTitle = {title}\r\n\
                 Get-ChildItem Env: | Where-Object {{ $_.Name -match '{regex}' }} | \
                 ForEach-Object {{ Remove-Item -LiteralPath \"Env:$($_.Name)\" }}\r\n\
                 Remove-Item -LiteralPath $PSCommandPath -ErrorAction SilentlyContinue\r\n\
                 {git}\
                 Set-Location -LiteralPath {cwd}\r\n\
                 & {program} {args}\r\n",
                title = ps_quote(&title),
                cwd = ps_quote(&cwd.to_string_lossy()),
                program = ps_quote(&command.program.to_string_lossy()),
                args = args.join(" "),
            )
        }
    }
}

/// The system terminal that hosts the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Terminal {
    /// macOS Terminal.app.
    MacTerminal,
    /// iTerm2 on macOS, when installed.
    ITerm,
    /// Windows Terminal (`wt.exe`).
    WindowsTerminal,
    /// A plain console window on Windows without Windows Terminal.
    WindowsConsole,
    /// A Linux terminal emulator by program name.
    Linux(String),
}

/// iTerm when installed, else Terminal.app.
#[must_use]
pub const fn pick_mac(iterm_installed: bool) -> Terminal {
    if iterm_installed {
        Terminal::ITerm
    } else {
        Terminal::MacTerminal
    }
}

/// Linux emulators in order of preference: the Debian/Ubuntu default first, then the desktop
/// defaults, then the common rest.
const LINUX_TERMINALS: [&str; 8] = [
    "x-terminal-emulator",
    "gnome-terminal",
    "konsole",
    "xfce4-terminal",
    "kitty",
    "alacritty",
    "wezterm",
    "xterm",
];

/// The user's `$TERMINAL` when it is one of the known emulators, else the first known one that
/// `installed` reports.
#[must_use]
pub fn pick_linux(preferred: Option<&str>, installed: &dyn Fn(&str) -> bool) -> Option<Terminal> {
    let preferred = preferred
        .and_then(|p| Path::new(p).file_name())
        .and_then(|n| n.to_str())
        .filter(|n| LINUX_TERMINALS.contains(n) && installed(n));
    preferred
        .or_else(|| LINUX_TERMINALS.iter().copied().find(|n| installed(n)))
        .map(|n| Terminal::Linux(n.to_owned()))
}

/// An AppleScript string literal.
fn applescript_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Waits briefly for the first window of a terminal that was just launched.
const FIRST_WINDOW_WAIT: &str = "if not wasRunning then
repeat 30 times
if (count of windows) > 0 then exit repeat
delay 0.1
end repeat
end if";

fn osascript_lines(lines: &[&str]) -> Vec<String> {
    lines
        .iter()
        .flat_map(|line| line.split('\n'))
        .flat_map(|line| ["-e".to_owned(), line.to_owned()])
        .collect()
}

/// The command that opens `terminal` running `script`, titled `title`.
#[must_use]
pub fn terminal_command(terminal: &Terminal, title: &str, script: &Path) -> AgentCommand {
    let title = clean_title(title);
    let path = script.to_string_lossy().into_owned();
    let run = format!("/bin/sh {}", sh_quote(&path));
    let (program, args): (&str, Vec<String>) = match terminal {
        // A terminal that is not running yet opens its own first window on launch; the session
        // goes into that window instead of a second one next to it.
        Terminal::MacTerminal => ("osascript", {
            let run = applescript_string(&run);
            osascript_lines(&[
                "set wasRunning to application \"Terminal\" is running",
                "tell application \"Terminal\"",
                FIRST_WINDOW_WAIT,
                "if (not wasRunning) and (count of windows) > 0 then",
                &format!("do script {run} in window 1"),
                "else",
                &format!("do script {run}"),
                "end if",
                "activate",
                "end tell",
            ])
        }),
        Terminal::ITerm => ("osascript", {
            let run = applescript_string(&run);
            osascript_lines(&[
                "set wasRunning to application \"iTerm\" is running",
                "tell application \"iTerm\"",
                FIRST_WINDOW_WAIT,
                "if (not wasRunning) and (count of windows) > 0 then",
                &format!("tell current session of current window to write text {run}"),
                "else",
                &format!("create window with default profile command {run}"),
                "end if",
                "activate",
                "end tell",
            ])
        }),
        Terminal::WindowsTerminal => (
            "wt.exe",
            vec![
                "-w".into(),
                "new".into(),
                "new-tab".into(),
                "--title".into(),
                title,
                "powershell.exe".into(),
                "-NoLogo".into(),
                "-NoExit".into(),
                "-ExecutionPolicy".into(),
                "Bypass".into(),
                "-File".into(),
                path,
            ],
        ),
        Terminal::WindowsConsole => (
            "cmd.exe",
            vec![
                "/c".into(),
                "start".into(),
                // START takes a fixed empty title. The PowerShell script sets the window title.
                String::new(),
                "powershell.exe".into(),
                "-NoLogo".into(),
                "-NoExit".into(),
                "-ExecutionPolicy".into(),
                "Bypass".into(),
                "-File".into(),
                path,
            ],
        ),
        Terminal::Linux(name) => {
            let args = match name.as_str() {
                "gnome-terminal" => vec![format!("--title={title}"), "--".into()],
                "konsole" => vec![
                    "--new-tab".into(),
                    "-p".into(),
                    format!("tabtitle={title}"),
                    "-e".into(),
                ],
                "xfce4-terminal" => vec![format!("--title={title}"), "-x".into()],
                "kitty" => vec!["--title".into(), title],
                "alacritty" => vec!["--title".into(), title, "-e".into()],
                "wezterm" => vec!["start".into(), "--".into()],
                _ => vec!["-T".into(), title, "-e".into()],
            };
            let mut args = args;
            args.push("/bin/sh".into());
            args.push(path);
            return AgentCommand {
                program: PathBuf::from(name),
                args,
            };
        }
    };
    AgentCommand {
        program: PathBuf::from(program),
        args,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::agent::worker::{
        antigravity_permission_args, antigravity_session_settings, antigravity_trusted_folders,
        claude_denied_tools, claude_permission_args, claude_session_settings, codex_args,
        codex_trust_args, headless_args,
    };

    const PRIMER: &str = "Repository: o/r.\nDo not start any work on your own.";
    /// An unattended Claude session's own settings: no one-time bypass confirmation.
    const SKIP: &str = r#"{"skipDangerousModePermissionPrompt":true}"#;
    const ALL: [AgentKind; 4] = [
        AgentKind::ClaudeCode,
        AgentKind::Gemini,
        AgentKind::Codex,
        AgentKind::Antigravity,
    ];

    /// The default: a repository whose workers run unattended, nothing to trust.
    const UNATTENDED: Access<'static> = Access {
        permissions: WorkerPermissions::Unattended,
        git_dir: None,
        trusted: &[],
    };

    fn command(kind: AgentKind, model: Option<&str>) -> AgentCommand {
        agent_command(
            kind,
            PathBuf::from("/bin/agent"),
            PRIMER,
            model,
            &UNATTENDED,
        )
    }

    #[test]
    fn opencode_and_pi_approve_only_in_unattended_own_sessions() {
        for (kind, flag) in [
            (AgentKind::OpenCode, "--auto"),
            (AgentKind::Pi, "--approve"),
        ] {
            for permissions in [WorkerPermissions::Unattended, WorkerPermissions::Guarded] {
                let access = Access {
                    permissions,
                    ..UNATTENDED
                };
                let program = PathBuf::from(interactive_program(kind));
                for cmd in [
                    agent_command(kind, program.clone(), PRIMER, None, &access),
                    task_command(kind, program.clone(), "task", None, &access),
                ] {
                    assert_eq!(
                        cmd.args.iter().any(|arg| arg == flag),
                        permissions == WorkerPermissions::Unattended
                    );
                }
            }
        }
    }

    #[test]
    fn a_reconnected_session_resumes_its_agent_without_a_first_prompt() {
        const ID: &str = "0f8e4a1c-2b3d-4e5f-8a9b-0c1d2e3f4a5b";
        let claude = command(AgentKind::ClaudeCode, None);
        let resumed = resumed_command(AgentKind::ClaudeCode, claude.clone(), Some(ID));
        assert_eq!(resumed.program, claude.program);
        assert_eq!(&resumed.args[..2], ["--resume", ID]);
        assert_eq!(
            &resumed.args[2..],
            claude.args,
            "options and primer as before"
        );

        let codex = command(AgentKind::Codex, Some("m"));
        let resumed = resumed_command(AgentKind::Codex, codex.clone(), Some(ID));
        let end = codex.args.iter().position(|a| a == "--").unwrap();
        assert_eq!(resumed.args[0], "resume");
        assert_eq!(
            &resumed.args[1..=end],
            &codex.args[..end],
            "the same options"
        );
        assert_eq!(&resumed.args[end + 1..], ["--", ID], "no first prompt");

        // No session to resume: the agent starts afresh with its primer.
        for kind in ALL {
            let fresh = command(kind, None);
            assert_eq!(resumed_command(kind, fresh.clone(), None), fresh);
            assert_eq!(
                resumed_command(kind, fresh.clone(), Some("not an id")),
                fresh
            );
        }
        let gemini = command(AgentKind::Gemini, None);
        assert_eq!(
            resumed_command(AgentKind::Gemini, gemini.clone(), Some(ID)),
            gemini
        );
    }

    /// The arguments before the opening text, without the model.
    fn before_text(args: &[String]) -> &[String] {
        let end = args
            .iter()
            .position(|a| {
                a == "--model" || a == "--append-system-prompt" || a == "--prompt-interactive"
            })
            .or_else(|| args.iter().position(|a| a == "--"))
            .unwrap_or(args.len() - 1);
        &args[..end]
    }

    #[test]
    fn a_task_session_starts_working_at_once_in_every_agent() {
        let task = |kind| {
            task_command(
                kind,
                PathBuf::from("/bin/agent"),
                "TASK",
                Some("m"),
                &UNATTENDED,
            )
        };
        assert_eq!(
            task(AgentKind::ClaudeCode).args,
            [
                "--dangerously-skip-permissions",
                "--settings",
                SKIP,
                "--effort",
                "medium",
                "--model",
                "m",
                "TASK"
            ]
        );
        assert_eq!(
            task(AgentKind::Gemini).args,
            ["--yolo", "--model", "m", "--prompt-interactive", "TASK"]
        );
        let codex = task(AgentKind::Codex).args;
        assert_eq!(codex[codex.len() - 2..], ["--", "TASK"]);
        for kind in ALL {
            let args = task(kind).args;
            assert!(!args.iter().any(|a| a.contains("ready")
                || a == "--append-system-prompt"
                || a == "-p"
                || a == "--print"));
        }
    }

    #[test]
    fn every_agent_runs_interactively_with_the_primer() {
        let claude = command(AgentKind::ClaudeCode, Some("opus"));
        assert_eq!(
            claude.args,
            [
                "--dangerously-skip-permissions",
                "--settings",
                SKIP,
                "--effort",
                "medium",
                "--model",
                "opus",
                "--append-system-prompt",
                PRIMER
            ]
        );
        let gemini = command(AgentKind::Gemini, None);
        assert_eq!(gemini.args[..2], ["--yolo", "--prompt-interactive"]);
        assert!(gemini.args[2].starts_with(PRIMER) && gemini.args[2].contains("ready"));
        let codex = command(AgentKind::Codex, Some("gpt-5-codex"));
        let model = codex.args.iter().position(|a| a == "--model").unwrap();
        assert_eq!(
            codex.args[model..model + 3],
            ["--model", "gpt-5-codex", "--"]
        );
        assert!(codex.args[model + 3].starts_with(PRIMER));
        for kind in ALL {
            let args = command(kind, None).args;
            // Never a headless/print mode.
            for banned in ["-p", "--print", "exec"] {
                assert!(!args.iter().any(|a| a == banned), "{kind:?} got {banned}");
            }
        }
        assert_eq!(interactive_program(AgentKind::Codex), "codex");
    }

    /// A session the person starts runs under the same conditions as a worker of the same
    /// repository: per agent and mode, its permission, sandbox, startup and trust
    /// arguments are exactly the worker's, taken from the worker's own builders.
    #[test]
    fn a_session_starts_with_the_workers_permissions_sandbox_and_trust() {
        let git = Path::new("/c/repo/.git");
        let folders = [PathBuf::from("/wt/s 1"), PathBuf::from("/repo")];
        for permissions in [WorkerPermissions::Unattended, WorkerPermissions::Guarded] {
            let access = Access {
                permissions,
                git_dir: Some(git),
                trusted: &folders,
            };
            let session = |kind| {
                let primed = agent_command(kind, PathBuf::from("a"), "P", Some("m"), &access);
                let task = task_command(kind, PathBuf::from("a"), "T", Some("m"), &access);
                assert_eq!(before_text(&primed.args), before_text(&task.args));
                before_text(&primed.args).to_vec()
            };

            // Claude Code: the worker's permission arguments, session settings and default
            // medium effort, nothing of its hooks or limits.
            let mut worker = claude_permission_args(permissions, Some(git));
            let settings = claude_session_settings(permissions);
            if !settings.is_empty() {
                worker.extend([
                    "--settings".to_owned(),
                    serde_json::Value::Object(settings).to_string(),
                ]);
            }
            worker.extend(claude_effort_args(Some("m")));
            let claude = session(AgentKind::ClaudeCode);
            assert_eq!(claude, worker, "{permissions:?}");
            for denied in claude_denied_tools(false, true) {
                assert!(!claude.contains(&denied), "{denied}");
            }

            // Gemini CLI: the worker's arguments up to its model and prompt.
            let worker =
                headless_args(AgentKind::Gemini, None, "p", permissions, Some(git)).unwrap();
            assert_eq!(session(AgentKind::Gemini), worker[..worker.len() - 2]);

            // Codex: the worker's arguments without its hooks, sub-agent switch and lean setup,
            // then the folder trust a worker gets where it starts, in the same mode.
            let worker = codex_args(None, "p", permissions, Some(git), None, true, None);
            let mut expected = worker[..worker.len() - 2].to_vec();
            expected.extend(codex_trust_args(&worker, &folders));
            assert_eq!(session(AgentKind::Codex), expected, "{permissions:?}");

            // Antigravity: the worker's permission arguments and session settings (trust + mode),
            // without worker hooks.
            let mut worker = antigravity_permission_args(permissions, Some(git));
            let trusted = antigravity_trusted_folders(&worker, &folders);
            let settings = antigravity_session_settings(permissions, &trusted);
            worker.extend([
                "--settings".to_owned(),
                serde_json::Value::Object(settings).to_string(),
            ]);
            assert_eq!(session(AgentKind::Antigravity), worker, "{permissions:?}");
        }
        // Unattended means no prompts and no sandbox in every agent, as for a worker.
        let flags = |kind| before_text(&command(kind, None).args).to_vec();
        assert_eq!(
            flags(AgentKind::ClaudeCode),
            [
                "--dangerously-skip-permissions",
                "--settings",
                SKIP,
                "--effort",
                "medium",
            ]
        );
        assert_eq!(flags(AgentKind::Gemini), ["--yolo"]);
        assert!(
            flags(AgentKind::Codex)
                .iter()
                .any(|a| a == "--dangerously-bypass-approvals-and-sandbox")
        );
        let agy = flags(AgentKind::Antigravity);
        assert_eq!(
            &agy[..4],
            [
                "--dangerously-skip-permissions",
                "--mode",
                "accept-edits",
                "--settings"
            ]
        );
        let agy_settings: serde_json::Value = serde_json::from_str(&agy[4]).unwrap();
        assert_eq!(agy_settings["toolPermission"], "always-proceed");
        assert_eq!(agy_settings["enableTerminalSandbox"], false);
        assert_eq!(agy_settings["allowNonWorkspaceAccess"], true);
        assert_eq!(agy_settings["artifactReviewPolicy"], "always-proceed");
        assert_eq!(&agy[5..], ["--effort", "medium"]);
        for kind in ALL {
            assert!(
                !flags(kind)
                    .iter()
                    .any(|a| a == "--permission-mode" || a == "--sandbox"),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn the_posix_script_strips_credentials_titles_and_quotes() {
        let cmd = agent_command(
            AgentKind::ClaudeCode,
            PathBuf::from("/opt/claude"),
            "it's here",
            None,
            &UNATTENDED,
        );
        let text = script(
            Shell::Posix,
            "Gitoodo: o/r",
            Path::new("/src/my repo"),
            &cmd,
        );
        assert!(text.starts_with("#!/bin/sh\n"));
        assert!(text.contains(
            "*_API_KEY|*_API_KEY_*|*TOKEN*|*_SECRET|*_PASSWORD|*CREDENTIALS*|CLAUDECODE|"
        ));
        assert!(text.contains("printf '\\033]0;%s\\007' 'Gitoodo: o/r'"));
        assert!(text.contains("cd '/src/my repo' || exit 1"));
        assert!(text.contains(
            "exec '/opt/claude' '--dangerously-skip-permissions' '--settings' \
             '{\"skipDangerousModePermissionPrompt\":true}' '--effort' 'medium' \
             '--append-system-prompt' 'it'\\''s here'"
        ));
        let unset = text.find("unset").unwrap();
        assert!(unset < text.find("exec ").unwrap(), "credentials go first");
    }

    fn assert_script_filters_credentials(shell: Shell, interpreter: &str, args: &[&str]) {
        let mut removed = vec![
            "AWS_ACCESS_KEY_ID",
            "AWS_SECRET_ACCESS_KEY",
            "GITOODO_TEST_API_KEY",
            "GITOODO_TEST_API_KEY_BACKUP",
            "GITOODO_TEST_TOKEN_BACKUP",
            "GITOODO_TEST_SECRET",
            "GITOODO_TEST_PASSWORD",
            "GITOODO_TEST_CREDENTIALS_FILE",
            "CLAUDECODE",
        ];
        if shell == Shell::Posix {
            removed.extend(["Aws_Access_Key_Id", "aws_secret_access_key"]);
        }
        let kept = [
            "AWS_REGION",
            "AWS_ACCESS_KEY_ID_LABEL",
            "GITOODO_TEST_SETTING",
        ];
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(script_file_name(shell, "test", "0"));
        let command = AgentCommand {
            program: PathBuf::from(interpreter),
            args: args.iter().map(|arg| (*arg).into()).collect(),
        };
        std::fs::write(&file, script(shell, "test", dir.path(), &command)).unwrap();
        let mut launcher = std::process::Command::new(interpreter);
        if matches!(shell, Shell::PowerShell) {
            launcher.args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ]);
        }
        // The probe prints one entry per line. An inherited multiline value could look
        // like a second variable and make the test report a leak.
        for (name, value) in std::env::vars_os() {
            if value.as_encoded_bytes().contains(&b'\n') {
                launcher.env_remove(name);
            }
        }
        let output = launcher
            .arg(file)
            .envs(removed.iter().chain(&kept).map(|name| (name, "synthetic")))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "launcher exited with {}",
            output.status
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let variables: Vec<_> = stdout
            .lines()
            .filter_map(|line| line.rsplit('\u{7}').next().unwrap_or(line).split_once('='))
            .collect();
        let leaked: Vec<_> = removed
            .iter()
            .filter(|name| variables.iter().any(|(actual, _)| actual == *name))
            .collect();
        assert!(
            leaked.is_empty(),
            "variables inherited by the agent: {leaked:?}"
        );
        for name in kept {
            assert!(variables.contains(&(name, "synthetic")), "missing {name}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_posix_script_filters_credential_variables() {
        assert_script_filters_credentials(Shell::Posix, "/bin/sh", &["-c", "env"]);
    }

    #[cfg(windows)]
    #[test]
    fn the_powershell_script_filters_credential_variables() {
        assert_script_filters_credentials(
            Shell::PowerShell,
            "powershell.exe",
            &[
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Get-ChildItem Env: | ForEach-Object { $_.Name + '=' + $_.Value }",
            ],
        );
    }

    /// The session in the system terminal gets the git configuration that makes its `git push`
    /// authenticate as the orchestrator account, after the terminal's own entries.
    #[cfg(unix)]
    #[test]
    fn the_posix_script_appends_the_session_git_configuration() {
        let dir = tempfile::tempdir().unwrap();
        let cmd = AgentCommand {
            program: PathBuf::from("/bin/sh"),
            args: vec!["-c".into(), "env | grep '^GIT_CONFIG_' | sort".into()],
        };
        let pairs = vec![
            (
                "credential.http://forge.lan:3300.helper".to_owned(),
                String::new(),
            ),
            (
                "credential.http://forge.lan:3300.helper".to_owned(),
                "!'/opt/it's/gitoodo' git-credential".to_owned(),
            ),
        ];
        let text = script_with_git(Shell::Posix, "Gitoodo: o/r", dir.path(), &cmd, &pairs);
        assert!(text.find("GIT_CONFIG_COUNT").unwrap() < text.find("exec ").unwrap());
        let file = dir.path().join("launch.sh");
        std::fs::write(&file, text).unwrap();
        let out = std::process::Command::new("/bin/sh")
            .arg(&file)
            .env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", "core.editor")
            .env("GIT_CONFIG_VALUE_0", "vim")
            .output()
            .unwrap();
        let env = String::from_utf8_lossy(&out.stdout);
        let lines: Vec<&str> = env
            .lines()
            .map(|l| l.rsplit('\u{7}').next().unwrap_or(l))
            .collect();
        assert_eq!(
            lines,
            [
                "GIT_CONFIG_COUNT=3",
                "GIT_CONFIG_KEY_0=core.editor",
                "GIT_CONFIG_KEY_1=credential.http://forge.lan:3300.helper",
                "GIT_CONFIG_KEY_2=credential.http://forge.lan:3300.helper",
                "GIT_CONFIG_VALUE_0=vim",
                "GIT_CONFIG_VALUE_1=",
                "GIT_CONFIG_VALUE_2=!'/opt/it's/gitoodo' git-credential",
            ],
            "{env}"
        );
        // Without pairs the script is the plain one.
        assert_eq!(
            script_with_git(Shell::Posix, "t", dir.path(), &cmd, &[]),
            script(Shell::Posix, "t", dir.path(), &cmd)
        );
    }

    #[test]
    fn the_powershell_script_sets_the_session_git_configuration_as_parameters() {
        let cmd = AgentCommand {
            program: PathBuf::from(r"C:\bin\agent.exe"),
            args: Vec::new(),
        };
        let pairs = vec![
            (
                "credential.https://h.example.helper".to_owned(),
                String::new(),
            ),
            (
                "credential.https://h.example.helper".to_owned(),
                "!'C:/bin/gitoodo.exe' git-credential".to_owned(),
            ),
        ];
        let text = script_with_git(Shell::PowerShell, "t", Path::new(r"C:\src"), &cmd, &pairs);
        assert!(text.contains(
            r#"$p = '''credential.https://h.example.helper''='''' ''credential.https://h.example.helper''=''!''\''''C:/bin/gitoodo.exe''\'''' git-credential'''"#
        ), "{text}");
        assert!(text.find("GIT_CONFIG_PARAMETERS").unwrap() < text.find("& 'C:").unwrap());
    }

    #[test]
    fn the_powershell_script_strips_credentials_and_flattens_arguments() {
        let cmd = agent_command(
            AgentKind::Gemini,
            PathBuf::from(r"C:\npm\gemini.cmd"),
            "line one\nsay \"hi\" it's",
            None,
            &UNATTENDED,
        );
        let text = script(
            Shell::PowerShell,
            "Gitoodo: o/r",
            Path::new(r"C:\src\r"),
            &cmd,
        );
        assert!(text.contains("$Host.UI.RawUI.WindowTitle = 'Gitoodo: o/r'"));
        assert!(
            text.contains("-match '(_API_KEY|TOKEN|_SECRET|_PASSWORD|CREDENTIALS|^(CLAUDECODE|")
        );
        assert!(text.contains(r"Set-Location -LiteralPath 'C:\src\r'"));
        assert!(text.contains(
            r"& 'C:\npm\gemini.cmd' '--yolo' '--prompt-interactive' 'line one say ''hi'' it''s"
        ));
        assert!(
            text.find("Remove-Item -LiteralPath \"Env:").unwrap() < text.find("& 'C:").unwrap()
        );
    }

    /// The inline JSON of `--settings` would not survive the flattening; the person at that
    /// terminal answers Claude's confirmation once instead of a broken start.
    #[test]
    fn the_powershell_script_leaves_out_claudes_session_settings() {
        let cmd = agent_command(
            AgentKind::ClaudeCode,
            PathBuf::from(r"C:\bin\claude.exe"),
            "P",
            None,
            &UNATTENDED,
        );
        assert!(cmd.args.iter().any(|a| a == "--settings"));
        let text = script(Shell::PowerShell, "t", Path::new(r"C:\src\r"), &cmd);
        assert!(text.contains(
            r"& 'C:\bin\claude.exe' '--dangerously-skip-permissions' '--effort' 'medium' '--append-system-prompt' 'P'"
        ));
        assert!(!text.contains("settings"), "{text}");

        let agy = agent_command(
            AgentKind::Antigravity,
            PathBuf::from(r"C:\bin\agy.exe"),
            "P",
            None,
            &UNATTENDED,
        );
        assert!(agy.args.iter().any(|a| a == "--settings"));
        let agy_text = script(Shell::PowerShell, "t", Path::new(r"C:\src\r"), &agy);
        assert!(agy_text.contains(
            r"& 'C:\bin\agy.exe' '--dangerously-skip-permissions' '--mode' 'accept-edits' '--effort' 'medium' '--prompt-interactive'"
        ));
        assert!(!agy_text.contains("settings"), "{agy_text}");
    }

    #[test]
    fn codex_trusts_the_opened_folder_for_this_run_only() {
        let folders = [PathBuf::from("/wt/s 1"), PathBuf::from("/repo")];
        let access = Access {
            trusted: &folders,
            ..UNATTENDED
        };
        let codex = agent_command(AgentKind::Codex, PathBuf::from("codex"), "P", None, &access);
        let projects = codex
            .args
            .iter()
            .position(|a| a.starts_with("projects="))
            .unwrap();
        assert_eq!(codex.args[projects - 1], "-c");
        assert_eq!(
            codex.args[projects],
            r#"projects={"/wt/s 1"={trust_level="trusted"},"/repo"={trust_level="trusted"}}"#
        );
        // Options come before `--`, after which Codex reads only the prompt.
        let dashes = codex.args.iter().position(|a| a == "--").unwrap();
        assert!(dashes > projects);
        let claude = agent_command(
            AgentKind::ClaudeCode,
            PathBuf::from("claude"),
            "P",
            None,
            &access,
        );
        assert!(!claude.args.iter().any(|a| a.starts_with("projects=")));
    }

    #[test]
    fn each_terminal_gets_its_own_open_command() {
        let script = Path::new("/tmp/s.sh");
        let mac = terminal_command(&pick_mac(false), "Gitoodo: o/r", script);
        assert_eq!(mac.program, PathBuf::from("osascript"));
        assert!(
            mac.args
                .contains(&"tell application \"Terminal\"".to_owned())
        );
        assert!(
            mac.args
                .contains(&"do script \"/bin/sh '/tmp/s.sh'\"".to_owned())
        );
        let iterm = terminal_command(&pick_mac(true), "Gitoodo: o/r", script);
        assert!(
            iterm
                .args
                .contains(&"tell application \"iTerm\"".to_owned())
        );
        assert!(
            iterm
                .args
                .iter()
                .any(|a| a.starts_with("create window with default profile command"))
        );

        let ps = Path::new(r"C:\t\s.ps1");
        let wt = terminal_command(&Terminal::WindowsTerminal, "Gitoodo: o/r; x", ps);
        assert_eq!(wt.program, PathBuf::from("wt.exe"));
        assert_eq!(
            wt.args[..5],
            ["-w", "new", "new-tab", "--title", "Gitoodo: o/r x"]
        );
        assert_eq!(wt.args.last().map(String::as_str), Some(r"C:\t\s.ps1"));
        let console = terminal_command(&Terminal::WindowsConsole, "Gitoodo: o/r", ps);
        assert_eq!(console.args[..4], ["/c", "start", "", "powershell.exe"]);
        assert_eq!(console.args.last().map(String::as_str), Some(r"C:\t\s.ps1"));

        let gnome = terminal_command(&Terminal::Linux("gnome-terminal".into()), "T", script);
        assert_eq!(gnome.args, ["--title=T", "--", "/bin/sh", "/tmp/s.sh"]);
        let xterm = terminal_command(&Terminal::Linux("xterm".into()), "T", script);
        assert_eq!(xterm.args, ["-T", "T", "-e", "/bin/sh", "/tmp/s.sh"]);
    }

    #[test]
    fn windows_console_title_is_set_only_by_the_launcher_script() {
        let title = "Gitoodo: Ä &|><^%!() #42";
        let path = Path::new(r"C:\t\s.ps1");
        assert_eq!(clean_title(title), "Gitoodo: Ä  #42");
        assert_eq!(
            terminal_command(&Terminal::WindowsConsole, title, path),
            terminal_command(&Terminal::WindowsConsole, "", path)
        );

        let cwd = Path::new(r"C:\src\r");
        let command = AgentCommand {
            program: PathBuf::from("agent.exe"),
            args: Vec::new(),
        };
        let launcher = script(Shell::PowerShell, title, cwd, &command);
        assert!(launcher.contains("$Host.UI.RawUI.WindowTitle = 'Gitoodo: Ä  #42'\r\n"));
    }

    #[test]
    fn linux_prefers_terminal_env_then_the_known_order() {
        let only = |names: &'static [&'static str]| move |n: &str| names.contains(&n);
        assert_eq!(
            pick_linux(Some("/usr/bin/kitty"), &only(&["kitty", "xterm"])),
            Some(Terminal::Linux("kitty".into()))
        );
        assert_eq!(
            pick_linux(Some("unknown"), &only(&["konsole", "xterm"])),
            Some(Terminal::Linux("konsole".into()))
        );
        assert_eq!(pick_linux(None, &only(&[])), None);
    }

    #[test]
    fn script_names_are_unique_per_repo_and_stamp() {
        assert_eq!(
            script_file_name(Shell::Posix, "o/r.x", "1"),
            "gitoodo-agent-o-r-x-1.sh"
        );
        assert!(script_file_name(Shell::PowerShell, "o/r", "1").ends_with(".ps1"));
    }
}
