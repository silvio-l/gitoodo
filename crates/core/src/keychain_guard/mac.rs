//! The guard on macOS: reads the keychains without opening one, plans the call, runs the system
//! tool and stops it when a new keychain dialog appears while it waits.
use super::{
    Keychains, Plan, lists_identity, parse_keychain_list, plan_codesign, plan_security,
    stopped_reason, with_keychain,
};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

const SECURITY: &str = "/usr/bin/security";
const CODESIGN: &str = "/usr/bin/codesign";
/// The system process that shows keychain and authorization dialogs.
const DIALOG_PROCESS: &str = "SecurityAgent";
/// How long a call may run before the guard looks for a dialog it waits for.
const GRACE: Duration = Duration::from_secs(3);

fn say(text: &str) {
    use std::io::Write;
    let mut err = std::io::stderr().lock();
    let _ = writeln!(err, "{text}");
}

/// `gitoodo keychain-guard <security|codesign> [args…]`: the exit code of the tool, 1 for a
/// refused or stopped call, 2 for a wrong call of the guard itself.
#[must_use]
pub fn run(args: &[String]) -> i32 {
    let Some((tool, rest)) = args.split_first() else {
        say("usage: gitoodo keychain-guard security|codesign [args…]");
        return 2;
    };
    let program = match tool.as_str() {
        "security" => SECURITY,
        "codesign" => CODESIGN,
        _ => {
            say("usage: gitoodo keychain-guard security|codesign [args…]");
            return 2;
        }
    };
    let kc = keychains();
    let plan = if program == SECURITY {
        plan_security(rest, &kc, &is_locked)
    } else {
        plan_codesign(rest, &kc, &is_locked)
    };
    match resolve(plan, tool) {
        Ok(args) => watch(program, tool, &args),
        Err(reason) => {
            say(&reason);
            1
        }
    }
}

/// The arguments to run the tool with, or the reason it is not run. A [`Plan::FindIdentity`]
/// signs with the unlocked keychain that has the identity; only a locked one having it refuses.
fn resolve(plan: Plan, tool: &str) -> Result<Vec<String>, String> {
    let (identity, unlocked, args) = match plan {
        Plan::Run(args) => return Ok(args),
        Plan::Refuse(reason) => return Err(reason),
        Plan::FindIdentity {
            identity,
            unlocked,
            args,
        } => (identity, unlocked, args),
    };
    for keychain in &unlocked {
        let listed = Command::new(SECURITY)
            .args(["find-identity", "-p", "codesigning"])
            .arg(keychain)
            .stderr(Stdio::null())
            .output();
        if listed.is_ok_and(|o| lists_identity(&String::from_utf8_lossy(&o.stdout), &identity)) {
            return Ok(with_keychain(keychain, &args));
        }
    }
    Err(format!(
        "gitoodo: `{tool} --sign` was not run: the identity \"{identity}\" is in no unlocked \
         keychain, and a locked keychain would open a password dialog on this computer that \
         nobody answers. Workers never unlock keychains. Sign ad-hoc (`codesign -s -`); signing \
         with a real identity belongs to the release process. If the task cannot be done without \
         it, say so in your result or ask with `gitoodo ask`."
    ))
}

/// The search list and default keychain as `security` reports them (neither call opens a
/// keychain).
fn keychains() -> Keychains {
    let list = |args: &[&str]| {
        Command::new(SECURITY)
            .args(args)
            .stderr(Stdio::null())
            .output()
            .map(|o| parse_keychain_list(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or_default()
    };
    Keychains {
        search: list(&["list-keychains"]),
        default: list(&["default-keychain"]).into_iter().next(),
        home: std::env::var_os("HOME").map(PathBuf::from),
        cwd: std::env::current_dir().unwrap_or_default(),
    }
}

/// Whether the keychain file `path` is locked, asked with user interaction switched off for this
/// process: a locked keychain answers "interaction not allowed" instead of opening a dialog, an
/// unlocked one stays as it is. A missing file is not locked (the tool reports it); anything that
/// cannot be asked counts as locked, so the guard never sends a call there.
fn is_locked(path: &Path) -> bool {
    use security_framework::os::macos::keychain::SecKeychain;
    if !path.exists() {
        return false;
    }
    let Ok(_quiet) = SecKeychain::disable_user_interaction() else {
        return true;
    };
    SecKeychain::open(path).map_or(true, |mut keychain| keychain.unlock(None).is_err())
}

/// The keychain dialog processes running right now.
fn dialog_processes() -> Vec<String> {
    Command::new("/usr/bin/pgrep")
        .args(["-x", DIALOG_PROCESS])
        .stderr(Stdio::null())
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .split_whitespace()
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// Runs `program args` with this process's terminal. When a dialog process appears that was not
/// there at the start (one already running may belong to someone else), the call waits for a
/// person: the guard ends it and closes that dialog process, whose dialog would otherwise stay
/// on the screen after its caller is gone (macOS starts it again for the next request).
fn watch(program: &str, tool: &str, args: &[String]) -> i32 {
    let before = !dialog_processes().is_empty();
    let mut child = match Command::new(program).args(args).spawn() {
        Ok(child) => child,
        Err(error) => {
            say(&format!("gitoodo keychain-guard: {program}: {error}"));
            return 127;
        }
    };
    let start = Instant::now();
    let mut looked = start;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return code(status),
            Ok(None) => {}
            Err(_) => return 1,
        }
        let now = Instant::now();
        if !before
            && now.duration_since(start) >= GRACE
            && now.duration_since(looked) >= Duration::from_secs(1)
        {
            looked = now;
            let shown = dialog_processes();
            if !shown.is_empty() {
                let _ = child.kill();
                let _ = child.wait();
                for pid in &shown {
                    let _ = Command::new("/bin/kill")
                        .args(["-KILL", pid])
                        .stderr(Stdio::null())
                        .status();
                }
                tracing::warn!(
                    event = "keychain_guard.stopped",
                    tool,
                    "a worker's command waited for a keychain dialog; the command and the dialog were closed"
                );
                say(&stopped_reason(tool));
                return 1;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn code(status: ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;
    status
        .code()
        .or_else(|| status.signal().map(|s| 128 + s))
        .unwrap_or(1)
}
