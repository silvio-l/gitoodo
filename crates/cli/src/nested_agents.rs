//! Agent sessions a worker starts from its shell (#952): another `claude`, `codex` or `gemini`
//! below the worker's own agent in the process tree. Found, logged as `dispatch.nested_agent`
//! and, unless the repository allows sub-agents, ended.
//!
//! The decision is pure ([`nested`] over a list of [`Proc`] records); only [`list`] and
//! [`end`] touch the operating system. The worker's own agent is the root of its tree and any
//! process of the same agent directly below it (its own helper processes); an agent started
//! through anything else (a shell, a script) is a nested session.

use gitoodo_core::agent::AgentKind;
use std::collections::{BTreeMap, HashSet};
use std::sync::{Mutex, PoisonError};

/// How often the dispatcher and a satellite look at their workers' process trees.
pub const CHECK_EVERY: std::time::Duration = std::time::Duration::from_secs(15);

/// One process: its id, its parent's id and its program name ([`program_name`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
}

/// An agent session found below a worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Nested {
    pub pid: u32,
    pub agent: AgentKind,
}

/// The agent a program name stands for; `None` for every other program.
#[must_use]
pub fn agent_named(name: &str) -> Option<AgentKind> {
    match name {
        "claude" => Some(AgentKind::ClaudeCode),
        "codex" => Some(AgentKind::Codex),
        "agy" => Some(AgentKind::Antigravity),
        "gemini" => Some(AgentKind::Gemini),
        "opencode" => Some(AgentKind::OpenCode),
        "pi" => Some(AgentKind::Pi),
        _ => None,
    }
}

/// Programs that run an agent as a script: the script names the agent.
const INTERPRETERS: [&str; 4] = ["node", "nodejs", "bun", "deno"];

/// The last path component, lower case, without a launcher or script extension.
fn base(token: &str) -> String {
    let last = token.rsplit(['/', '\\']).next().unwrap_or(token);
    let lower = last.to_ascii_lowercase();
    for ext in [".exe", ".cmd", ".bat", ".ps1", ".js", ".mjs", ".cjs"] {
        if let Some(stem) = lower.strip_suffix(ext) {
            return stem.to_owned();
        }
    }
    lower
}

/// The agent an installed package path belongs to (`…/claude-code/cli.js`, `…/gemini-cli/…`,
/// `…/@openai/codex/…`).
fn package_agent(token: &str) -> Option<&'static str> {
    let parts: Vec<String> = token
        .split(['/', '\\'])
        .map(str::to_ascii_lowercase)
        .collect();
    if parts.iter().any(|p| p == "claude-code") {
        return Some("claude");
    }
    if parts.iter().any(|p| p == "gemini-cli") {
        return Some("gemini");
    }
    if parts.iter().any(|p| p == "opencode-ai")
        || parts
            .windows(2)
            .any(|w| w[0] == "@opencode" && w[1] == "cli")
    {
        return Some("opencode");
    }
    if parts.iter().any(|p| p == "pi-coding-agent") {
        return Some("pi");
    }
    parts
        .windows(2)
        .any(|w| w[0] == "@openai" && w[1] == "codex")
        .then_some("codex")
}

/// A versioned install (`…/claude/versions/2.1.0`): the file is named after its version.
fn versioned_claude(token: &str) -> bool {
    let file = base(token);
    let version = !file.is_empty() && file.chars().all(|c| c.is_ascii_digit() || c == '.');
    version
        && token
            .split(['/', '\\'])
            .any(|p| p.eq_ignore_ascii_case("claude"))
}

/// The program name of a process from its command line (`argv[0]` first): the file name of
/// the program, the script's agent for an interpreter (`node …/gemini`), `claude` for a
/// versioned install.
#[must_use]
pub fn program_name(argv: &[String]) -> String {
    let Some(first) = argv.first() else {
        return String::new();
    };
    let name = base(first);
    if INTERPRETERS.contains(&name.as_str()) {
        if let Some(script) = argv.iter().skip(1).find(|a| !a.starts_with('-')) {
            return package_agent(script).map_or_else(|| base(script), str::to_owned);
        }
        return name;
    }
    if versioned_claude(first) {
        return "claude".to_owned();
    }
    name
}

/// The agent sessions below `root` (the worker's own agent process, `own`) in `procs`. The
/// root and processes of `own` directly below it are the worker itself; below any other process
/// an agent program counts, and only the topmost one of a branch (its own helpers are part of
/// it). Robust against a broken listing: every process is visited once.
#[must_use]
pub fn nested(procs: &[Proc], root: u32, own: AgentKind) -> Vec<Nested> {
    let mut children: BTreeMap<u32, Vec<&Proc>> = BTreeMap::new();
    for proc in procs {
        if proc.pid != proc.ppid {
            children.entry(proc.ppid).or_default().push(proc);
        }
    }
    /// Where a process of the tree stands.
    #[derive(Clone, Copy)]
    enum Chain {
        /// Below an ACP worker (`gitoodo acp-run`, #1821) before its agent: the first agent
        /// program, behind any sandbox wrapper, is the worker's own.
        Any,
        /// Still inside the worker's own agent.
        Own(AgentKind),
        /// Below another program.
        Out,
    }
    let mut found = Vec::new();
    let mut seen = HashSet::from([root]);
    let wrapped_worker = matches!(own, AgentKind::Gemini | AgentKind::OpenCode | AgentKind::Pi)
        && procs.iter().any(|p| p.pid == root && p.name == "gitoodo");
    let start = if own == AgentKind::Acp || wrapped_worker {
        Chain::Any
    } else {
        Chain::Own(own)
    };
    let mut stack = vec![(root, start)];
    while let Some((pid, chain)) = stack.pop() {
        for child in children.get(&pid).into_iter().flatten() {
            if !seen.insert(child.pid) {
                continue;
            }
            match (agent_named(&child.name), chain) {
                (Some(agent), Chain::Any) => stack.push((child.pid, Chain::Own(agent))),
                (Some(agent), Chain::Own(mine)) if agent == mine => {
                    stack.push((child.pid, Chain::Own(agent)));
                }
                (Some(agent), _) => found.push(Nested {
                    pid: child.pid,
                    agent,
                }),
                (None, Chain::Any) => stack.push((child.pid, Chain::Any)),
                (None, _) => stack.push((child.pid, Chain::Out)),
            }
        }
    }
    found.sort_by_key(|n| n.pid);
    found
}

/// A worker whose tree is checked.
#[derive(Debug, Clone)]
pub struct Root {
    /// The issue key, for the log.
    pub issue: String,
    pub run_id: String,
    pub pid: u32,
    pub agent: AgentKind,
    /// The repository allows sub-agents: a nested session is only logged.
    pub allowed: bool,
}

/// What one check found: the session, its worker and whether it is to be ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub issue: String,
    pub run_id: String,
    pub nested: Nested,
    pub end: bool,
    /// First time this session was seen (logged once; ended every round it is still there).
    pub new: bool,
}

/// Sessions already logged, so a tolerated one is not logged every round.
#[derive(Default)]
pub struct Watch {
    seen: Mutex<HashSet<(String, u32)>>,
}

impl Watch {
    /// The findings of `roots` in `procs`. Forgets sessions that are gone.
    pub fn sweep(&self, roots: &[Root], procs: &[Proc]) -> Vec<Finding> {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let mut now = HashSet::new();
        let mut out = Vec::new();
        for root in roots {
            for found in nested(procs, root.pid, root.agent) {
                let key = (root.issue.clone(), found.pid);
                let new = !seen.contains(&key);
                now.insert(key);
                out.push(Finding {
                    issue: root.issue.clone(),
                    run_id: root.run_id.clone(),
                    nested: found,
                    end: !root.allowed,
                    new,
                });
            }
        }
        *seen = now;
        out
    }

    /// Lists the processes, logs what is new and ends what is not allowed. Blocking (runs a
    /// process listing); nothing happens without roots.
    pub fn check(&self, roots: &[Root]) {
        if roots.is_empty() {
            return;
        }
        let Some(procs) = list() else {
            return;
        };
        for finding in self.sweep(roots, &procs) {
            let ended = finding.end && end(finding.nested.pid);
            if finding.new || ended {
                tracing::warn!(
                    event = "dispatch.nested_agent",
                    issue = %finding.issue,
                    run_id = %finding.run_id,
                    agent = finding.nested.agent.program(),
                    pid = finding.nested.pid,
                    ended,
                    "a worker started another agent session"
                );
            }
        }
    }
}

/// Parses `ps -A -o pid=,ppid=,args=`.
#[must_use]
#[cfg_attr(
    all(windows, not(test)),
    expect(dead_code, reason = "the listing of the other systems")
)]
pub fn parse_ps(text: &str) -> Vec<Proc> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let pid = parts.next()?.parse().ok()?;
            let ppid = parts.next()?.parse().ok()?;
            let argv: Vec<String> = parts.map(str::to_owned).collect();
            Some(Proc {
                pid,
                ppid,
                name: program_name(&argv),
            })
        })
        .collect()
}

/// A Windows command line split like the C runtime does for the common cases (quotes group).
#[cfg_attr(
    not(any(windows, test)),
    expect(dead_code, reason = "the listing of Windows")
)]
fn split_command_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut current));
                    any = false;
                }
            }
            c => {
                current.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(current);
    }
    out
}

/// Parses the tab-separated `ProcessId, ParentProcessId, Name, CommandLine` lines of
/// `WINDOWS_LIST`; without a command line the image name stands for it.
#[must_use]
#[cfg_attr(
    not(any(windows, test)),
    expect(dead_code, reason = "the listing of Windows")
)]
pub fn parse_windows(text: &str) -> Vec<Proc> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.trim_end_matches('\r').splitn(4, '\t');
            let pid = parts.next()?.trim().parse().ok()?;
            let ppid = parts.next()?.trim().parse().ok()?;
            let image = parts.next().unwrap_or_default().trim();
            let mut argv = split_command_line(parts.next().unwrap_or_default());
            if argv.is_empty() {
                argv.push(image.to_owned());
            }
            Some(Proc {
                pid,
                ppid,
                name: program_name(&argv),
            })
        })
        .collect()
}

/// The PowerShell listing [`parse_windows`] reads.
#[cfg(windows)]
const WINDOWS_LIST: &str = "Get-CimInstance Win32_Process | ForEach-Object { \
     ($_.ProcessId, $_.ParentProcessId, $_.Name, $_.CommandLine) -join [char]9 }";

/// The processes of this machine; `None` when they cannot be listed (the check is skipped).
#[must_use]
pub fn list() -> Option<Vec<Proc>> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", WINDOWS_LIST])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            // CREATE_NO_WINDOW
            .creation_flags(0x0800_0000)
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| parse_windows(&String::from_utf8_lossy(&out.stdout)))
    }
    #[cfg(not(windows))]
    {
        let out = std::process::Command::new("ps")
            .args(["-A", "-o", "pid=,ppid=,args="])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
            .ok()?;
        out.status
            .success()
            .then(|| parse_ps(&String::from_utf8_lossy(&out.stdout)))
    }
}

/// Ends the process `pid` (and on Windows its children); `true` when the signal was delivered.
#[must_use]
pub fn end(pid: u32) -> bool {
    #[cfg(unix)]
    {
        let Ok(pid) = i32::try_from(pid) else {
            return false;
        };
        nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(pid),
            nix::sys::signal::Signal::SIGTERM,
        )
        .is_ok()
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            // CREATE_NO_WINDOW
            .creation_flags(0x0800_0000)
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, ppid: u32, name: &str) -> Proc {
        Proc {
            pid,
            ppid,
            name: name.to_owned(),
        }
    }

    fn argv(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    /// A Claude Code worker (100) with its own helper, a shell and a build.
    fn tree() -> Vec<Proc> {
        vec![
            p(1, 0, "launchd"),
            p(50, 1, "gitoodo"),
            p(100, 50, "claude"),
            p(101, 100, "claude"),
            p(102, 100, "zsh"),
            p(103, 102, "cargo"),
            p(104, 100, "node"),
            // Unrelated: agents of the user, outside the worker's tree.
            p(200, 1, "claude"),
            p(201, 200, "zsh"),
            p(202, 201, "codex"),
        ]
    }

    #[test]
    fn the_workers_own_agent_and_unrelated_processes_do_not_count() {
        assert!(nested(&tree(), 100, AgentKind::ClaudeCode).is_empty());
    }

    #[test]
    fn a_direct_child_agent_of_another_kind_counts() {
        let mut procs = tree();
        procs.push(p(110, 100, "codex"));
        assert_eq!(
            nested(&procs, 100, AgentKind::ClaudeCode),
            [Nested {
                pid: 110,
                agent: AgentKind::Codex
            }]
        );
    }

    #[test]
    fn an_agent_started_from_the_shell_counts_once_with_its_helpers() {
        let mut procs = tree();
        // Grandchild through the shell, same agent as the worker, with a helper of its own.
        procs.push(p(120, 102, "claude"));
        procs.push(p(121, 120, "claude"));
        procs.push(p(122, 120, "zsh"));
        // Deeper: a script in the build starts gemini.
        procs.push(p(130, 103, "sh"));
        procs.push(p(131, 130, "gemini"));
        assert_eq!(
            nested(&procs, 100, AgentKind::ClaudeCode),
            [
                Nested {
                    pid: 120,
                    agent: AgentKind::ClaudeCode
                },
                Nested {
                    pid: 131,
                    agent: AgentKind::Gemini
                },
            ]
        );
        // From the other worker's point of view, its nested codex counts.
        assert_eq!(
            nested(&procs, 200, AgentKind::ClaudeCode),
            [Nested {
                pid: 202,
                agent: AgentKind::Codex
            }]
        );
    }

    /// An ACP worker (#1821): `gitoodo acp-run` (300) starts the agent, here behind a sandbox
    /// wrapper; that first agent is the worker's own, another one below it counts.
    #[test]
    fn the_acp_workers_own_agent_behind_a_wrapper_does_not_count() {
        let procs = vec![
            p(300, 1, "gitoodo"),
            p(301, 300, "bwrap"),
            p(302, 301, "opencode"),
            p(303, 302, "opencode"),
            p(304, 302, "zsh"),
            p(305, 304, "pi"),
        ];
        assert_eq!(
            nested(&procs, 300, AgentKind::Acp),
            [Nested {
                pid: 305,
                agent: AgentKind::Pi
            }]
        );
        // An OpenCode worker of its own: its helpers are part of it.
        assert!(nested(&procs[2..4], 302, AgentKind::OpenCode).is_empty());
    }

    #[test]
    fn the_pi_workers_own_agent_behind_a_windows_cmd_shim_does_not_count() {
        let procs = vec![
            p(400, 1, "gitoodo"),
            p(401, 400, "cmd"),
            p(402, 401, "pi"),
            p(403, 402, "pi"),
            p(404, 402, "cmd"),
            p(405, 404, "pi"),
        ];
        assert_eq!(
            nested(&procs, 400, AgentKind::Pi),
            [Nested {
                pid: 405,
                agent: AgentKind::Pi
            }]
        );
    }

    #[test]
    fn a_broken_listing_ends() {
        let procs = vec![p(10, 11, "sh"), p(11, 10, "sh"), p(12, 12, "codex")];
        assert!(nested(&procs, 10, AgentKind::Codex).is_empty());
        assert!(nested(&[], 10, AgentKind::Codex).is_empty());
    }

    #[test]
    fn program_names_from_command_lines() {
        let cases = [
            (
                "/Users/u/.local/bin/claude --dangerously-skip-permissions",
                "claude",
            ),
            ("claude bg-pty-host --bg-pty-host /tmp/x.sock", "claude"),
            (
                "/Users/u/.local/share/claude/versions/2.1.326 --resume",
                "claude",
            ),
            ("/opt/homebrew/bin/codex --no-daemon", "codex"),
            ("codex-code-mode-host --listen grpc", "codex-code-mode-host"),
            ("node /opt/homebrew/bin/gemini -p hi", "gemini"),
            (
                "node --no-warnings /usr/lib/node_modules/@google/gemini-cli/dist/index.js",
                "gemini",
            ),
            (
                "node /usr/lib/node_modules/@anthropic-ai/claude-code/cli.js",
                "claude",
            ),
            (
                "node /usr/lib/node_modules/@openai/codex/bin/codex.js",
                "codex",
            ),
            ("node /srv/app/server.js", "server"),
            ("/usr/bin/2.0 --x", "2.0"),
            ("/bin/zsh -c claude", "zsh"),
        ];
        for (line, want) in cases {
            assert_eq!(program_name(&argv(line)), want, "{line}");
        }
        assert_eq!(program_name(&[]), "");
        for (name, agent) in [
            ("claude", Some(AgentKind::ClaudeCode)),
            ("codex", Some(AgentKind::Codex)),
            ("gemini", Some(AgentKind::Gemini)),
            ("agy", Some(AgentKind::Antigravity)),
            ("zsh", None),
        ] {
            assert_eq!(agent_named(name), agent);
        }
    }

    #[test]
    fn listings_of_both_systems_parse() {
        let ps = "  1     0 /sbin/launchd\n 100    50 /Users/u/.local/bin/claude --x\n\
                  102 100 /bin/zsh -c codex exec\nbad line\n";
        assert_eq!(
            parse_ps(ps),
            [p(1, 0, "launchd"), p(100, 50, "claude"), p(102, 100, "zsh")]
        );
        let win = "4\t0\tSystem\t\r\n\
                   900\t4\tclaude.exe\t\"C:\\Program Files\\Claude\\claude.exe\" --x\r\n\
                   901\t900\tnode.exe\t\"C:\\nodejs\\node.exe\" \"C:\\Users\\u\\AppData\\Roaming\\npm\\node_modules\\@google\\gemini-cli\\dist\\index.js\"\r\n\
                   902\t900\tcmd.exe\tC:\\Windows\\system32\\cmd.exe /c codex.cmd\r\n";
        assert_eq!(
            parse_windows(win),
            [
                p(4, 0, "system"),
                p(900, 4, "claude"),
                p(901, 900, "gemini"),
                p(902, 900, "cmd"),
            ]
        );
    }

    #[test]
    fn a_tolerated_session_is_logged_once_and_one_not_allowed_is_ended_each_round() {
        let mut procs = tree();
        procs.push(p(120, 102, "codex"));
        let root = |allowed| Root {
            issue: "a/o/r#1".into(),
            run_id: "r-1".into(),
            pid: 100,
            agent: AgentKind::ClaudeCode,
            allowed,
        };
        let watch = Watch::default();
        let first = watch.sweep(&[root(true)], &procs);
        assert_eq!(first.len(), 1);
        assert!(first[0].new && !first[0].end);
        let again = watch.sweep(&[root(true)], &procs);
        assert!(!again[0].new, "logged once");
        let strict = Watch::default();
        for round in 0..2 {
            let found = strict.sweep(&[root(false)], &procs);
            assert_eq!(found.len(), 1);
            assert!(found[0].end, "round {round}");
            assert_eq!(found[0].nested.pid, 120);
        }
        // Gone: forgotten, so a new session with a reused pid is logged again.
        assert!(watch.sweep(&[root(true)], &tree()).is_empty());
        assert!(watch.sweep(&[root(true)], &procs)[0].new);
    }
}
