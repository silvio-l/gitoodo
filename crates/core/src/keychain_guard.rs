//! Workers never open a keychain, password or other authentication dialog on the user's computer
//! (#1607). Workers run in the desktop session (login keychain, desktop checks), where macOS
//! answers a call that needs a locked keychain with a password dialog nobody at Gitoodo answers:
//! a signing keychain in the search list asked its owner for a password they did not know.
//!
//! Three layers, see `docs/orchestrator/keychains.md`:
//! - [`protect`]: the worker's environment. Builds sign ad-hoc (an Xcode override file through
//!   `XCODE_XCCONFIG_FILE`, `APPLE_SIGNING_IDENTITY=-` for app bundlers), git never asks
//!   (`GCM_INTERACTIVE=never`, `GIT_TERMINAL_PROMPT=0`), and on macOS `security` and `codesign`
//!   come first on `PATH` as small scripts that call `gitoodo keychain-guard`.
//! - [`plan_security`] and [`plan_codesign`]: what the guard does with a call. An operation that
//!   would need a locked keychain is refused with a reason, searches skip locked keychains, a real
//!   signing identity is taken only from an unlocked keychain.
//! - [`run`]: the guard runs the system tool and stops it when a new keychain dialog appears
//!   while it waits (an access prompt of an unlocked keychain the plan cannot foresee).
//!
//! Nothing here changes a keychain, its settings or the search list.
use std::path::{Path, PathBuf};

/// The hidden subcommand the scripts call: `gitoodo keychain-guard <tool> [args…]`.
pub const COMMAND: &str = "keychain-guard";

/// The system tools the guard stands in front of.
pub const TOOLS: &[&str] = &["security", "codesign"];

/// Xcode reads build settings from this file on top of every target's (highest precedence below
/// the command line).
pub const XCCONFIG_ENV: &str = "XCODE_XCCONFIG_FILE";

/// The override for worker builds: sign to run locally, without a team, profile or identity
/// search, so no keychain is opened.
pub const XCCONFIG: &str = "// Written by Gitoodo for its workers (#1607): worker builds sign ad-hoc; signing with a real\n\
// identity belongs to the release process. Applies only to builds a worker starts.\n\
CODE_SIGN_IDENTITY = -\n\
CODE_SIGN_STYLE = Manual\n\
DEVELOPMENT_TEAM =\n\
PROVISIONING_PROFILE_SPECIFIER =\n\
PROVISIONING_PROFILE =\n";

/// Environment of every worker: no credential dialog or terminal prompt from git, and app
/// bundlers sign ad-hoc.
pub const QUIET_ENV: &[(&str, &str)] = &[
    ("GCM_INTERACTIVE", "never"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("APPLE_SIGNING_IDENTITY", "-"),
];

/// Where the guard's scripts and the Xcode override live: `<state>/worker-guard`.
#[must_use]
pub fn dir_in(state: &Path) -> PathBuf {
    state.join("worker-guard")
}

/// Adds the guard to a worker's environment `env`: [`QUIET_ENV`] always; on macOS with `place`
/// (the `gitoodo` program and the guard's folder) also the scripts first on `PATH` and the Xcode
/// override. `path` is the worker's `PATH` when `env` has none. Without the folder (it could not
/// be written) the worker still gets the environment; the reason is logged.
pub fn protect(
    env: &mut Vec<(String, String)>,
    place: Option<(&Path, &Path)>,
    path: Option<&std::ffi::OsStr>,
) {
    for (key, value) in QUIET_ENV {
        set(env, key, value);
    }
    let Some((exe, dir)) = place.filter(|_| cfg!(target_os = "macos")) else {
        return;
    };
    if let Err(error) = install(exe, dir) {
        tracing::warn!(event = "keychain_guard.install_failed", error = %error, "the keychain guard for workers could not be written; workers run without it");
        return;
    }
    set(
        env,
        XCCONFIG_ENV,
        &dir.join("worker.xcconfig").to_string_lossy(),
    );
    let current = env
        .iter()
        .find(|(k, _)| k == "PATH")
        .map(|(_, v)| v.clone())
        .or_else(|| path.map(|p| p.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "/usr/bin:/bin:/usr/sbin:/sbin".to_owned());
    set(env, "PATH", &path_with(dir, &current));
}

fn set(env: &mut Vec<(String, String)>, key: &str, value: &str) {
    env.retain(|(k, _)| k != key);
    env.push((key.to_owned(), value.to_owned()));
}

/// `dir` first on `path`, once.
#[must_use]
pub fn path_with(dir: &Path, path: &str) -> String {
    let first = dir.to_string_lossy();
    let rest: Vec<&str> = path
        .split(':')
        .filter(|p| !p.is_empty() && *p != first)
        .collect();
    std::iter::once(first.as_ref())
        .chain(rest)
        .collect::<Vec<_>>()
        .join(":")
}

/// The script that stands in for `tool`.
#[must_use]
pub fn script(exe: &Path, tool: &str) -> String {
    let quoted = exe.to_string_lossy().replace('\'', r"'\''");
    format!(
        "#!/bin/sh\n# Gitoodo keychain guard (#1607): no keychain dialog from a worker.\nexec '{quoted}' {COMMAND} {tool} \"$@\"\n"
    )
}

/// Writes the scripts and the Xcode override into `dir` (only what changed, each file replaced
/// at once, so a running worker never reads half a file).
///
/// # Errors
/// The folder or a file cannot be written.
pub fn install(exe: &Path, dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for tool in TOOLS {
        write_if_changed(&dir.join(tool), &script(exe, tool), true)?;
    }
    write_if_changed(&dir.join("worker.xcconfig"), XCCONFIG, false)
}

fn write_if_changed(file: &Path, text: &str, executable: bool) -> Result<(), String> {
    if std::fs::read_to_string(file).is_ok_and(|now| now == text) {
        return Ok(());
    }
    let tmp = file.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    #[cfg(unix)]
    if executable {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("{}: {e}", tmp.display()))?;
    }
    #[cfg(not(unix))]
    let _ = executable;
    std::fs::rename(&tmp, file).map_err(|e| format!("{}: {e}", file.display()))
}

/// What the guard does with one call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// Run the system tool with these arguments.
    Run(Vec<String>),
    /// Do not run it: the reason for the worker.
    Refuse(String),
    /// `codesign args` with a real identity while a keychain of the search list is locked: sign
    /// with the identity from the first of `unlocked` that has it.
    FindIdentity {
        identity: String,
        unlocked: Vec<PathBuf>,
        args: Vec<String>,
    },
}

/// The keychains a call can reach, read without opening any of them.
#[derive(Debug, Clone, Default)]
pub struct Keychains {
    /// The search list in its order.
    pub search: Vec<PathBuf>,
    pub default: Option<PathBuf>,
    /// The user's home, for keychain names without a folder.
    pub home: Option<PathBuf>,
    /// The working directory, for relative paths.
    pub cwd: PathBuf,
}

impl Keychains {
    /// The file a keychain argument names: a path as given (relative to the working directory),
    /// a bare name in the user's keychain folder.
    #[must_use]
    pub fn resolve(&self, name: &str) -> PathBuf {
        let path = Path::new(name);
        if path.is_absolute() {
            path.to_path_buf()
        } else if name.contains('/') || self.cwd.join(name).exists() {
            self.cwd.join(name)
        } else {
            self.home.as_ref().map_or_else(
                || self.cwd.join(name),
                |home| home.join("Library/Keychains").join(name),
            )
        }
    }
}

fn is_keychain_name(arg: &str) -> bool {
    !arg.starts_with('-') && (arg.ends_with(".keychain") || arg.ends_with(".keychain-db"))
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// The reason for a refused call that would need the locked keychain `path`.
#[must_use]
pub fn locked_reason(tool: &str, what: &str, path: &Path) -> String {
    format!(
        "gitoodo: `{tool} {what}` was not run: it needs the keychain \"{}\", which is locked, and \
         unlocking it would open a password dialog on this computer that nobody answers. Workers \
         never unlock keychains or answer dialogs. Build unsigned or ad-hoc (`codesign -s -`; \
         Xcode builds of workers already sign ad-hoc); signing with a real identity belongs to \
         the release process. If the task cannot be done without it, say so in your result or \
         ask with `gitoodo ask`.",
        file_name(path)
    )
}

/// The reason for a call that always asks a person (an administrator or password dialog).
#[must_use]
pub fn prompt_reason(what: &str) -> String {
    format!(
        "gitoodo: `security {what}` was not run: it asks for a password or an administrator in a \
         dialog on this computer, and nobody answers it there. Workers never change keychains, \
         trust settings or authorization rights; if the task needs that, say so in your result \
         or ask with `gitoodo ask`."
    )
}

/// The reason for a command stopped while a keychain dialog waited.
#[must_use]
pub fn stopped_reason(tool: &str) -> String {
    format!(
        "gitoodo: `{tool}` was stopped: it waited for a keychain dialog on this computer, which \
         nobody answers. Signing needs a keychain the worker may not open: build unsigned or \
         ad-hoc (`codesign -s -`) and say in your result that signing was left out; signing with \
         a real identity belongs to the release process."
    )
}

/// `security` subcommands that never need an unlocked keychain or a person.
const SECURITY_PASS: &[&str] = &[
    "help",
    "list-keychains",
    "list",
    "default-keychain",
    "login-keychain",
    "delete-keychain",
    "lock-keychain",
    "find-certificate",
    "find-identity",
    "find-key",
    "verify-cert",
    "error",
    "leaks",
    "smartcards",
    "list-smartcards",
    "dump-trust-settings",
    "trust-settings-export",
];

/// `security` subcommands that ask a person (administrator rights or a password dialog).
const SECURITY_PROMPT: &[&str] = &[
    "add-trusted-cert",
    "remove-trusted-cert",
    "trust-settings-import",
    "user-trust-settings-enable",
    "execute-with-privileges",
    "set-keychain-password",
    "authorize",
];

/// Searches that take the keychains to search as trailing arguments: locked ones are left out.
const SECURITY_SEARCH: &[&str] = &[
    "find-generic-password",
    "find-internet-password",
    "delete-generic-password",
    "delete-internet-password",
    "dump-keychain",
];

/// Calls whose target is the default keychain when none is named.
const SECURITY_DEFAULT: &[&str] = &[
    "add-generic-password",
    "add-internet-password",
    "add-certificates",
    "import",
    "show-keychain-info",
    "set-keychain-settings",
];

/// The subcommand of a `security` call and its arguments, after the global options.
fn security_command(args: &[String]) -> Result<Option<(&str, &[String])>, String> {
    let mut i = 0;
    while let Some(arg) = args.get(i) {
        match arg.as_str() {
            "-i" => return Err(prompt_reason("-i")),
            "-p" => i += 2,
            a if a.starts_with('-') => i += 1,
            sub => return Ok(Some((sub, &args[i + 1..]))),
        }
    }
    Ok(None)
}

/// What the guard does with `security args` (pure): `locked` tells whether a keychain file is
/// locked; it is asked only for the keychains the call can reach.
#[must_use]
pub fn plan_security(args: &[String], kc: &Keychains, locked: &dyn Fn(&Path) -> bool) -> Plan {
    let (sub, rest) = match security_command(args) {
        Ok(Some(found)) => found,
        Ok(None) => return Plan::Run(args.to_vec()),
        Err(reason) => return Plan::Refuse(reason),
    };
    let has = |flag: &str| rest.iter().any(|a| a == flag);
    if SECURITY_PASS.contains(&sub) {
        return Plan::Run(args.to_vec());
    }
    if SECURITY_PROMPT.contains(&sub)
        || (sub == "authorizationdb" && rest.first().is_none_or(|a| a != "read"))
        // Without `-p` these read the password from the terminal or a dialog.
        || (matches!(sub, "unlock-keychain" | "create-keychain") && !has("-p"))
        // `-P`: create-keychain, import and export take a password through a dialog.
        || has("-P")
    {
        return Plan::Refuse(prompt_reason(sub));
    }
    if matches!(
        sub,
        "unlock-keychain" | "create-keychain" | "authorizationdb"
    ) {
        return Plan::Run(args.to_vec());
    }
    let named: Vec<PathBuf> = rest
        .iter()
        .filter(|a| is_keychain_name(a))
        .map(|a| kc.resolve(a))
        .collect();
    if let Some(path) = named.iter().find(|p| locked(p)) {
        return Plan::Refuse(locked_reason("security", sub, path));
    }
    if !named.is_empty() {
        return Plan::Run(args.to_vec());
    }
    plan_unnamed(sub, args, kc, locked)
}

/// [`plan_security`] for a call that names no keychain.
fn plan_unnamed(
    sub: &str,
    args: &[String],
    kc: &Keychains,
    locked: &dyn Fn(&Path) -> bool,
) -> Plan {
    if SECURITY_DEFAULT.contains(&sub) {
        return match kc.default.as_ref().filter(|d| locked(d)) {
            Some(path) => Plan::Refuse(locked_reason("security", sub, path)),
            None => Plan::Run(args.to_vec()),
        };
    }
    let (closed, open): (Vec<&PathBuf>, Vec<&PathBuf>) = kc.search.iter().partition(|p| locked(p));
    let default_closed = kc.default.as_ref().filter(|d| locked(d));
    if closed.is_empty() && default_closed.is_none() {
        return Plan::Run(args.to_vec());
    }
    if SECURITY_SEARCH.contains(&sub) && !open.is_empty() {
        let mut out = args.to_vec();
        out.extend(open.iter().map(|p| p.to_string_lossy().into_owned()));
        return Plan::Run(out);
    }
    let path = closed.first().copied().or(default_closed);
    path.map_or_else(
        || Plan::Run(args.to_vec()),
        |p| Plan::Refuse(locked_reason("security", sub, p)),
    )
}

/// The identity a `codesign` call signs with (`-s`, `--sign`, also in `-fs`), and the keychain
/// it names with `--keychain`.
fn codesign_target(args: &[String]) -> (Option<&str>, Option<&str>) {
    let mut identity = None;
    let mut keychain = None;
    let mut i = 0;
    while let Some(arg) = args.get(i) {
        let next = args.get(i + 1).map(String::as_str);
        match arg.as_str() {
            "--sign" | "-s" => identity = next,
            "--keychain" => keychain = next,
            a if a.starts_with("--sign=") => identity = a.strip_prefix("--sign="),
            a if a.starts_with("--keychain=") => keychain = a.strip_prefix("--keychain="),
            // A cluster of short flags whose last one is `s`: `-fs ID`.
            a if a.len() > 2 && a.starts_with('-') && !a.starts_with("--") && a.ends_with('s') => {
                identity = next;
            }
            _ => {}
        }
        i += 1;
    }
    (identity, keychain)
}

/// What the guard does with `codesign args` (pure).
#[must_use]
pub fn plan_codesign(args: &[String], kc: &Keychains, locked: &dyn Fn(&Path) -> bool) -> Plan {
    let (identity, keychain) = codesign_target(args);
    let Some(identity) = identity.filter(|i| *i != "-") else {
        return Plan::Run(args.to_vec());
    };
    if let Some(name) = keychain {
        let path = kc.resolve(name);
        return if locked(&path) {
            Plan::Refuse(locked_reason("codesign", "--sign", &path))
        } else {
            Plan::Run(args.to_vec())
        };
    }
    let (closed, open): (Vec<&PathBuf>, Vec<&PathBuf>) = kc.search.iter().partition(|p| locked(p));
    if closed.is_empty() {
        return Plan::Run(args.to_vec());
    }
    Plan::FindIdentity {
        identity: identity.to_owned(),
        unlocked: open.into_iter().cloned().collect(),
        args: args.to_vec(),
    }
}

/// The quoted paths of `security list-keychains` or `default-keychain` output.
#[must_use]
pub fn parse_keychain_list(text: &str) -> Vec<PathBuf> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            line.strip_prefix('"')
                .and_then(|l| l.strip_suffix('"'))
                .map(PathBuf::from)
        })
        .collect()
}

/// Whether `security find-identity` output lists `identity` (its SHA-1 or a part of its name).
#[must_use]
pub fn lists_identity(text: &str, identity: &str) -> bool {
    let hash = identity.len() == 40 && identity.chars().all(|c| c.is_ascii_hexdigit());
    text.lines().any(|line| {
        let mut words = line.split_whitespace().skip(1);
        let sha = words.next().unwrap_or_default();
        if hash {
            return sha.eq_ignore_ascii_case(identity);
        }
        line.split_once('"')
            .and_then(|(_, rest)| rest.rsplit_once('"'))
            .is_some_and(|(name, _)| name.contains(identity))
    })
}

/// `--keychain path` in front of `args`.
#[must_use]
pub fn with_keychain(path: &Path, args: &[String]) -> Vec<String> {
    let mut out = vec!["--keychain".to_owned(), path.to_string_lossy().into_owned()];
    out.extend_from_slice(args);
    out
}

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::run;

/// `gitoodo keychain-guard`: only macOS has the scripts.
#[cfg(not(target_os = "macos"))]
#[must_use]
pub fn run(_args: &[String]) -> i32 {
    let _ = std::io::Write::write_all(
        &mut std::io::stderr(),
        b"gitoodo keychain-guard: only on macOS\n",
    );
    2
}

#[cfg(test)]
mod tests;
