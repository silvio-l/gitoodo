//! Check installed agent tools once a day on the machine that runs them.
use gitoodo_core::agent::{AgentKind, detect};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

const DAY: Duration = Duration::from_secs(86400);
const HOUR: Duration = Duration::from_secs(3600);

fn recent(path: &Path, interval: Duration) -> bool {
    path.metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < interval)
}

/// Record that something happened now in the modification time of `path`. Set it explicitly:
/// rewriting an already empty file leaves the time unchanged on Windows (#3012).
fn mark(path: &Path) -> std::io::Result<()> {
    std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?
        .set_modified(std::time::SystemTime::now())
}

/// Run `update` unless it succeeded within the last day, was tried within the last hour,
/// the agent is busy or another process is at it. Returns its result if it ran.
async fn once_a_day(
    stamp: &Path,
    busy: impl Fn() -> bool,
    update: impl Future<Output = bool>,
) -> Option<bool> {
    let attempt = stamp.with_extension("attempt");
    let done = || recent(stamp, DAY) || recent(&attempt, HOUR);
    if done() {
        return None;
    }
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(stamp.with_extension("lock"))
        .ok()?;
    if lock.try_lock().is_err() || done() || busy() {
        return None;
    }
    mark(&attempt).ok()?;
    let ok = update.await;
    if ok {
        let _ = mark(stamp);
    }
    Some(ok)
}

/// A Homebrew symlink resolves under its Cellar or Caskroom. The path identifies both
/// the owning Homebrew installation and the installed channel (e.g. claude-code@latest).
fn brew_owner(real: &Path) -> Option<(PathBuf, String)> {
    for package in real.ancestors() {
        let Some(store) = package.parent() else {
            continue;
        };
        if store.ends_with("Cellar") || store.ends_with("Caskroom") {
            let brew = store.parent()?.join("bin/brew");
            return Some((brew, package.file_name()?.to_str()?.to_owned()));
        }
    }
    None
}

/// Use npm only if this executable belongs to the package. On Windows npm puts its
/// shims beside node_modules, on Unix the launcher links into the installed package.
fn npm_owner(program: &Path, real: &Path, package: &str) -> Option<PathBuf> {
    let home = detect::home_dir()?;
    let managed = home.join(".local/share/gitoodo/assistants");
    let modules = if cfg!(windows) {
        Path::new("node_modules")
    } else {
        Path::new("lib/node_modules")
    };
    let relative = modules.join(package);
    if program.parent() == Some(home.join(".local/bin").as_path())
        && std::fs::metadata(program).is_ok_and(|m| m.len() < 4096)
        && std::fs::read_to_string(program).is_ok_and(|s| s.contains("Managed by Gitoodo"))
        && managed.join(&relative).join("package.json").is_file()
    {
        return Some(managed);
    }
    for prefix in real.ancestors() {
        let root = prefix.join(&relative);
        if root.join("package.json").is_file()
            && (real.starts_with(root)
                || (cfg!(windows)
                    && real.parent() == Some(prefix)
                    && real
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd"))))
        {
            // npm on Windows recurses indefinitely on a verbatim prefix (the result of
            // canonicalize). Its global shim lives directly in the original package prefix.
            if cfg!(windows) && real.parent() == Some(prefix) {
                return program.parent().map(Path::to_owned);
            }
            return Some(prefix.to_owned());
        }
    }
    None
}

fn upgrade_command(kind: AgentKind, program: &Path, dirs: &[PathBuf]) -> Option<Command> {
    let real = program.canonicalize().ok()?;
    if let Some((brew, package)) = brew_owner(&real)
        && matches!(
            package.split('@').next().unwrap_or_default(),
            "claude-code"
                | "codex"
                | "gemini-cli"
                | "antigravity-cli"
                | "opencode"
                | "pi"
                | "pi-coding-agent"
        )
    {
        let mut cmd = Command::new(brew);
        cmd.args(["upgrade", &package]);
        return Some(cmd);
    }
    if cfg!(windows)
        && kind == AgentKind::ClaudeCode
        && real
            .to_string_lossy()
            .to_ascii_lowercase()
            .contains(r"\winget\packages\anthropic.claudecode_")
    {
        let mut cmd = Command::new(detect::detect_program_in("winget", dirs)?);
        cmd.args([
            "upgrade",
            "--id",
            "Anthropic.ClaudeCode",
            "--exact",
            "--disable-interactivity",
        ]);
        return Some(cmd);
    }
    let npm_package = match kind {
        AgentKind::Codex => Some("@openai/codex"),
        AgentKind::ClaudeCode => Some("@anthropic-ai/claude-code"),
        AgentKind::Gemini => Some("@google/gemini-cli"),
        _ => None,
    };
    if let Some(package) = npm_package
        && let Some(prefix) = npm_owner(program, &real, package)
    {
        let mut cmd = Command::new(detect::detect_program_in("npm", dirs)?);
        cmd.args(["install", "--global", "--prefix"])
            .arg(prefix)
            .arg(format!("{package}@latest"));
        return Some(cmd);
    }
    let mut cmd = Command::new(program);
    match kind {
        AgentKind::Pi => {
            cmd.args(["update", "--all", "--no-approve"]);
        }
        AgentKind::ClaudeCode | AgentKind::Codex | AgentKind::Antigravity => {
            cmd.arg("update");
        }
        AgentKind::OpenCode => {
            cmd.arg("upgrade");
        }
        AgentKind::Gemini | AgentKind::Acp => return None,
    }
    Some(cmd)
}

async fn update(kind: AgentKind, program: &Path, dirs: &[PathBuf]) -> bool {
    let Some(mut cmd) = upgrade_command(kind, program, dirs) else {
        return false;
    };
    gitoodo_core::agent::env::apply(&mut cmd, detect::launch_env(program, dirs));
    let Ok(home) = gitoodo_core::paths::state_dir() else {
        return false;
    };
    cmd.current_dir(&home)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let success = matches!(tokio::time::timeout(Duration::from_secs(900), cmd.status()).await, Ok(Ok(code)) if code.success());
    if success
        && kind == AgentKind::Pi
        && program
            .canonicalize()
            .ok()
            .is_some_and(|p| brew_owner(&p).is_some())
    {
        let mut extensions = Command::new(program);
        gitoodo_core::agent::env::apply(&mut extensions, detect::launch_env(program, dirs));
        extensions
            .args(["update", "--extensions", "--no-approve"])
            .current_dir(home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        return matches!(tokio::time::timeout(Duration::from_secs(900),extensions.status()).await,Ok(Ok(code)) if code.success());
    }
    success
}

/// Set by test harnesses that start Gitoodo as a separate process (#2557): the daily agent
/// update stays off, so a test neither updates the agent tools of the machine running it nor
/// finds an `agent-updates` folder in the state folder it checks.
pub const TEST_OFF_ENV: &str = "GITOODO_TEST_NO_AGENT_UPDATES";

pub async fn watch(busy: impl Fn(AgentKind) -> bool) {
    if std::env::var_os(TEST_OFF_ENV).is_some() {
        return;
    }
    let Ok(state) = gitoodo_core::paths::state_dir() else {
        return;
    };
    let folder = state.join("agent-updates");
    if std::fs::create_dir_all(&folder).is_err() {
        return;
    }
    loop {
        let dirs = detect::search_dirs();
        for kind in AgentKind::ALL {
            if kind == AgentKind::Acp || busy(kind) {
                continue;
            }
            let Some(program) = detect::detect_program_in(kind.program(), &dirs) else {
                continue;
            };
            let stamp = folder.join(kind.id());
            let run = update(kind, &program, &dirs);
            if let Some(ok) = once_a_day(&stamp, || busy(kind), run).await {
                tracing::info!(
                    event = "agent.update",
                    agent = kind.id(),
                    success = ok,
                    "scheduled agent update finished"
                );
            }
        }
        tokio::time::sleep(Duration::from_secs(300)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    #[tokio::test]
    async fn updates_once_a_day_over_old_empty_stamps() {
        let folder = tempfile::tempdir().unwrap();
        let stamp = folder.path().join("claude-code");
        let attempt = stamp.with_extension("attempt");
        let old = SystemTime::now() - 4 * DAY;
        for path in [&stamp, &attempt] {
            let file = std::fs::File::create(path).unwrap();
            file.set_modified(old).unwrap();
        }
        let idle = || false;
        assert_eq!(once_a_day(&stamp, idle, async { true }).await, Some(true));
        assert!(recent(&stamp, DAY), "the success stamp stayed old");
        assert!(recent(&attempt, HOUR), "the attempt stamp stayed old");
        assert_eq!(once_a_day(&stamp, idle, async { true }).await, None);
    }

    #[test]
    fn keeps_the_brew_prefix_and_channel() {
        let real = Path::new("/opt/homebrew/Caskroom/claude-code@latest/3.0/claude");
        assert_eq!(
            brew_owner(real),
            Some((
                PathBuf::from("/opt/homebrew/bin/brew"),
                "claude-code@latest".into()
            ))
        );
        assert_eq!(brew_owner(Path::new("/Users/test/.local/bin/claude")), None);
    }
}
