//! What the installed agent at a path can do, read from the agent itself: its `--version` and
//! its `--help`. An agent's options change between versions; a start with an option the
//! installed version does not know fails before it begins. So the host that starts an agent
//! asks it first and leaves out what it does not list ([`without_unknown_flags`]), and falls
//! back to the version the option came with where the help could not be read.
//!
//! Both answers are read once per program file: the cache key is the path with the file's
//! size and modification time, so an update of the agent (a new file) is read again on its
//! next start, without a restart of the service. A program that cannot be read (a bare name,
//! a missing file) is read once per path. Reading waits [`PROBE_WAIT`] at most; a slow or
//! failing agent counts as unreadable (`None`), and every caller then starts it as before.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

/// How long `<agent> --version` or `<agent> --help` may take before it counts as unreadable.
pub const PROBE_WAIT: Duration = Duration::from_secs(5);

/// The first Gemini CLI version with `--acp` (0.33.0); before it only `--experimental-acp`
/// started its agent mode, which later versions still take as a deprecated alias.
pub const GEMINI_ACP_MIN: (u64, u64, u64) = (0, 33, 0);

/// Gemini CLI's agent-mode switch in its current and its earlier spelling.
pub const GEMINI_ACP: &str = "--acp";
pub const GEMINI_EXPERIMENTAL_ACP: &str = "--experimental-acp";

/// The options Gitoodo adds to a Codex start that the installed version may not know, each with
/// the number of values that follow it. Left out where `codex --help` does not list them.
pub const CODEX_OPTIONAL_FLAGS: [(&str, usize); 2] =
    [("--dangerously-bypass-hook-trust", 0), ("--enable", 1)];

/// The options Gitoodo adds to an Antigravity start that the installed version may not know.
pub const ANTIGRAVITY_OPTIONAL_FLAGS: [(&str, usize); 1] = [("--add-dir", 1)];

type Key = (PathBuf, Option<(SystemTime, u64)>);

#[derive(Default, Clone)]
struct Seen {
    version: Option<Option<String>>,
    help: Option<Option<String>>,
}

fn cache() -> &'static Mutex<HashMap<Key, Seen>> {
    static CACHE: std::sync::OnceLock<Mutex<HashMap<Key, Seen>>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn key(program: &Path) -> Key {
    let stamp = std::fs::metadata(program)
        .ok()
        .and_then(|m| Some((m.modified().ok()?, m.len())));
    (program.to_path_buf(), stamp)
}

/// The `--version` output of the agent at `program`, read once per program file.
#[must_use]
pub fn version(program: &Path) -> Option<String> {
    let key = key(program);
    if let Some(seen) = lookup(&key).and_then(|s| s.version) {
        return seen;
    }
    let output = run(program, "--version");
    let shown = output.as_deref().map_or("unknown", str::trim);
    tracing::info!(event = "worker.agent_version", program = %program.display(), version = shown, "read the agent's version");
    store(key, |seen| seen.version = Some(output.clone()));
    output
}

/// The `--help` output of the agent at `program`, read once per program file; `None` when it
/// could not be read or lists no options at all (an odd wrapper, a stub), so nothing is ever
/// left out because of an unreadable help.
#[must_use]
pub fn help(program: &Path) -> Option<String> {
    let key = key(program);
    if let Some(seen) = lookup(&key).and_then(|s| s.help) {
        return seen;
    }
    let output = run(program, "--help").filter(|text| lists_options(text));
    tracing::info!(event = "worker.agent_help", program = %program.display(), readable = output.is_some(), "read the agent's options");
    store(key, |seen| seen.help = Some(output.clone()));
    output
}

fn lookup(key: &Key) -> Option<Seen> {
    cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(key)
        .cloned()
}

fn store(key: Key, update: impl FnOnce(&mut Seen)) {
    let mut cache = cache().lock().unwrap_or_else(PoisonError::into_inner);
    update(cache.entry(key).or_default());
}

/// Whether a help text names any long option at all.
fn lists_options(text: &str) -> bool {
    text.split(|c: char| c.is_whitespace() || c == ',' || c == '[')
        .any(|word| word.len() > 2 && word.starts_with("--"))
}

/// Whether the help text lists `flag` as an option: the flag as a whole word, followed by
/// nothing, a space, `=`, `,`, `]`, `<` or `[` (`--enable <FEATURE>`, `--model=<m>`), never as
/// the end of a longer flag (`--acp` is not in `--experimental-acp`).
#[must_use]
pub fn lists_flag(help: &str, flag: &str) -> bool {
    help.match_indices(flag).any(|(at, _)| {
        let before = help[..at].chars().next_back();
        let after = help[at + flag.len()..].chars().next();
        let starts = before.is_none_or(|c| !(c.is_alphanumeric() || c == '-' || c == '_'));
        let ends = after.is_none_or(|c| !(c.is_alphanumeric() || c == '-' || c == '_'));
        starts && ends
    })
}

/// `args` without the options of `optional` (each with the number of values after it) that the
/// help text does not list. `None` (unreadable help) leaves every option in place, as before.
#[must_use]
pub fn without_unknown_flags(
    args: &[String],
    help: Option<&str>,
    optional: &[(&str, usize)],
) -> Vec<String> {
    let Some(help) = help else {
        return args.to_vec();
    };
    let unknown: Vec<(&str, usize)> = optional
        .iter()
        .copied()
        .filter(|(flag, _)| !lists_flag(help, flag))
        .collect();
    let mut out = Vec::with_capacity(args.len());
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--" {
            out.extend_from_slice(&args[i..]);
            break;
        }
        if let Some((flag, values)) = unknown.iter().find(|(flag, _)| {
            arg == *flag || arg.strip_prefix(flag).is_some_and(|r| r.starts_with('='))
        }) {
            tracing::info!(
                event = "worker.flag_left_out",
                flag,
                "the installed agent does not list this option; it starts without it"
            );
            i += if arg == *flag { 1 + values } else { 1 };
            continue;
        }
        out.push(args[i].clone());
        i += 1;
    }
    out
}

/// The agent-mode switch the installed Gemini CLI takes: `--acp` where its help lists it, or,
/// with an unreadable help, where its version is [`GEMINI_ACP_MIN`] or later; otherwise (an
/// older or unknown version) `--experimental-acp`, which every version with an agent mode takes.
#[must_use]
pub fn gemini_acp_flag(help: Option<&str>, version: Option<&str>) -> &'static str {
    let takes = match help {
        Some(help) => lists_flag(help, GEMINI_ACP),
        None => version
            .and_then(super::worker::codex_version)
            .is_some_and(|v| v >= GEMINI_ACP_MIN),
    };
    if takes {
        GEMINI_ACP
    } else {
        GEMINI_EXPERIMENTAL_ACP
    }
}

/// [`gemini_acp_flag`] for the Gemini CLI at `program`: its help first, its version only when
/// the help could not be read. On a multi-threaded async runtime the first read of a program
/// moves its thread out of the runtime while it waits ([`blocking`]).
#[must_use]
pub fn gemini_acp_flag_of(program: &Path) -> &'static str {
    blocking(|| {
        let help = help(program);
        let version = if help.is_none() {
            version(program)
        } else {
            None
        };
        gemini_acp_flag(help.as_deref(), version.as_deref())
    })
}

/// Runs `read` (which may wait for an agent process) so it never stalls the other tasks of a
/// multi-threaded async runtime; elsewhere it simply runs.
pub fn blocking<T>(read: impl FnOnce() -> T) -> T {
    match tokio::runtime::Handle::try_current() {
        Ok(handle) if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => {
            tokio::task::block_in_place(read)
        }
        _ => read(),
    }
}

/// `args` with Gemini CLI's agent-mode switch spelled as `flag` (the first one before a `--`).
#[must_use]
pub fn with_gemini_acp_flag(args: &[String], flag: &str) -> Vec<String> {
    let mut out = args.to_vec();
    if let Some(at) = out
        .iter()
        .take_while(|a| *a != "--")
        .position(|a| a == GEMINI_EXPERIMENTAL_ACP || a == GEMINI_ACP)
    {
        flag.clone_into(&mut out[at]);
    }
    out
}

/// `<program> <arg>`: its standard output (or its error output when that is empty), or `None`
/// when it fails, does not end within [`PROBE_WAIT`] or prints nothing.
fn run(program: &Path, arg: &str) -> Option<String> {
    let mut child = std::process::Command::new(program)
        .arg(arg)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .ok()?;
    // Read both pipes while it runs: a long help fills a pipe and would block its writer.
    let reader = |pipe: Option<Box<dyn Read + Send>>| {
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            let _ = send.send(bytes);
        });
        receive
    };
    let out = reader(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let err = reader(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let started = std::time::Instant::now();
    let success = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Err(_) => return None,
            Ok(None) if started.elapsed() >= PROBE_WAIT => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    if !success {
        return None;
    }
    // A process the agent left behind may hold the pipe open; never wait for it past the bound.
    let left = PROBE_WAIT.saturating_sub(started.elapsed()) + Duration::from_millis(200);
    let out = out.recv_timeout(left).unwrap_or_default();
    let text = if out.iter().all(u8::is_ascii_whitespace) {
        err.recv_timeout(Duration::from_millis(200))
            .unwrap_or_default()
    } else {
        out
    };
    let text = String::from_utf8_lossy(&text).into_owned();
    (!text.trim().is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gemini CLI 0.33.0's help as its option parser prints it (shortened).
    const GEMINI_HELP_NEW: &str = "Usage: gemini [options] [command]\n\nGemini CLI - Defaults to interactive mode. Use -p/--prompt for non-interactive (headless) mode.\n\nCommands:\n  gemini mcp  Manage MCP servers\n\nOptions:\n  -d, --debug               Run in debug mode (open debug console with F12)\n                                                      [boolean] [default: false]\n  -m, --model               Model                                       [string]\n      --acp                 Starts the agent in ACP mode               [boolean]\n      --experimental-acp    Starts the agent in ACP mode (deprecated, use --acp\n                            instead)                                   [boolean]\n  -v, --version             Show version number                        [boolean]\n  -h, --help                Show help                                  [boolean]\n";

    /// Gemini CLI 0.32.1: only the earlier spelling.
    const GEMINI_HELP_OLD: &str = "Options:\n  -m, --model               Model                                       [string]\n      --experimental-acp    Starts the agent in ACP mode               [boolean]\n  -h, --help                Show help                                  [boolean]\n";

    /// `codex --help` of codex-cli 0.172.0 (shortened).
    const CODEX_HELP: &str = "Codex CLI\n\nUsage: codex [OPTIONS] [PROMPT]\n\nOptions:\n  -c, --config <key=value>\n          Override a configuration value\n      --enable <FEATURE>\n          Enable a feature (repeatable). Equivalent to `-c features.<name>=true`\n      --dangerously-bypass-approvals-and-sandbox\n          Skip all confirmation prompts and execute commands without sandboxing\n      --dangerously-bypass-hook-trust\n          Run configured hooks without reviewing them first\n      --no-daemon\n          Do not start the background daemon\n  -h, --help\n          Print help (see a summary with '-h')\n";

    #[test]
    fn a_flag_counts_only_as_a_whole_option() {
        assert!(lists_flag(GEMINI_HELP_NEW, "--acp"));
        assert!(!lists_flag(GEMINI_HELP_OLD, "--acp"));
        assert!(lists_flag(GEMINI_HELP_OLD, "--experimental-acp"));
        assert!(lists_flag(CODEX_HELP, "--enable"));
        assert!(lists_flag(CODEX_HELP, "--dangerously-bypass-hook-trust"));
        assert!(!lists_flag(CODEX_HELP, "--dangerously-bypass"));
        assert!(lists_options(CODEX_HELP));
        assert!(!lists_options("codex-cli 0.172.0\n"));
    }

    #[test]
    fn gemini_takes_acp_where_it_lists_it_or_from_its_version() {
        assert_eq!(gemini_acp_flag(Some(GEMINI_HELP_NEW), None), "--acp");
        // The help decides over the version.
        assert_eq!(
            gemini_acp_flag(Some(GEMINI_HELP_OLD), Some("0.40.0")),
            "--experimental-acp"
        );
        assert_eq!(gemini_acp_flag(None, Some("0.33.0\n")), "--acp");
        assert_eq!(gemini_acp_flag(None, Some("0.71.1")), "--acp");
        assert_eq!(gemini_acp_flag(None, Some("0.32.1")), "--experimental-acp");
        assert_eq!(gemini_acp_flag(None, None), "--experimental-acp");
        assert_eq!(gemini_acp_flag(None, Some("nightly")), "--experimental-acp");
    }

    #[test]
    fn the_acp_switch_is_respelled_before_the_prompt_only() {
        let args: Vec<String> = ["@marker@", "--experimental-acp", "--model", "m", "p"]
            .map(str::to_owned)
            .into();
        let out = with_gemini_acp_flag(&args, "--acp");
        assert_eq!(out, ["@marker@", "--acp", "--model", "m", "p"]);
        let prompt: Vec<String> = ["--", "--experimental-acp"].map(str::to_owned).into();
        assert_eq!(with_gemini_acp_flag(&prompt, "--acp"), prompt);
    }

    #[test]
    fn options_the_agent_does_not_list_are_left_out() {
        let args: Vec<String> = [
            "--enable",
            "hooks",
            "--dangerously-bypass-hook-trust",
            "-c",
            "x=1",
            "--",
            "--enable",
        ]
        .map(str::to_owned)
        .into();
        // Listed: kept.
        assert_eq!(
            without_unknown_flags(&args, Some(CODEX_HELP), &CODEX_OPTIONAL_FLAGS),
            args
        );
        // Unreadable help: kept.
        assert_eq!(
            without_unknown_flags(&args, None, &CODEX_OPTIONAL_FLAGS),
            args
        );
        // An older Codex without both: left out with their values, the prompt untouched.
        let old = "Options:\n  -c, --config <key=value>\n  -h, --help\n";
        assert_eq!(
            without_unknown_flags(&args, Some(old), &CODEX_OPTIONAL_FLAGS),
            ["-c", "x=1", "--", "--enable"]
        );
        let joined: Vec<String> = ["--enable=hooks", "p"].map(str::to_owned).into();
        assert_eq!(
            without_unknown_flags(&joined, Some(old), &CODEX_OPTIONAL_FLAGS),
            ["p"]
        );
    }

    #[cfg(unix)]
    #[test]
    fn answers_are_read_once_per_program_file_and_again_after_an_update() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let count = dir.path().join("count");
        let program = dir.path().join("gemini");
        let write = |version: &str| {
            std::fs::write(
                &program,
                format!(
                    "#!/bin/sh\necho x >> '{}'\nif [ \"$1\" = --help ]; then echo 'Options:'; echo '  --experimental-acp  ACP'; else echo '{version}'; fi\n",
                    count.display()
                ),
            )
            .unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        write("0.32.1");
        assert_eq!(version(&program).as_deref(), Some("0.32.1\n"));
        assert_eq!(version(&program).as_deref(), Some("0.32.1\n"));
        assert!(help(&program).is_some_and(|h| lists_flag(&h, "--experimental-acp")));
        assert!(help(&program).is_some());
        let runs = || std::fs::read_to_string(&count).unwrap().lines().count();
        assert_eq!(runs(), 2);
        // An update is a new file: read again (the length differs).
        write("0.33.10");
        assert_eq!(version(&program).as_deref(), Some("0.33.10\n"));
        assert_eq!(runs(), 3);
        assert_eq!(version(&dir.path().join("missing")), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_failing_or_silent_agent_is_unreadable() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("agent");
        std::fs::write(&program, "#!/bin/sh\necho 'bad option' >&2\nexit 2\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(help(&program), None);
        assert_eq!(gemini_acp_flag_of(&program), "--experimental-acp");
    }
}
