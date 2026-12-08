//! Which login an agent uses on this machine, as a fingerprint that names no account.
//!
//! Usage limits belong to a login, not to a machine: two machines signed in to the same account
//! share their five-hour and weekly windows. When a worker machine cannot read its own figures
//! yet, the dispatcher takes those of another machine with the same fingerprint instead of
//! waiting. The fingerprint is the first 12 hex digits of the SHA-256 of the ids that together
//! name whose limits apply, as the agent keeps them in its own config:
//!
//! - Claude Code: `oauthAccount.accountUuid` and `oauthAccount.organizationUuid` in
//!   `.claude.json` (one person in two organizations has two sets of limits).
//! - Codex: `tokens.account_id` in `auth.json` is the workspace, shared by every seat of a team;
//!   the person comes from the user id in the payload of `tokens.id_token`, read in memory only.
//!   Without a user id there is no fingerprint, so two seats are never taken for one.
//! - Gemini CLI: the `active` account in `~/.gemini/google_accounts.json` (it reports no usage;
//!   the fingerprint only tells whether a worker machine uses the same account, #1274).
//! - Antigravity: the account address in its keyring item (`agent::antigravity_login`), read
//!   in memory only.
//!
//! The settings show a fingerprint only as its [`tag`]: four hex digits to tell two accounts
//! apart, never enough to find one.
//!
//! No token, no address and no id itself leaves the file. The fingerprint only goes from a
//! satellite to its dispatcher; the status the app reads never carries it.
//!
//! Whether an agent is installed but nobody is signed in, on the agent's own word, so a machine
//! never gets a worker that would only stop at a sign-in screen: [`claude_signed_out`] (Claude
//! Code's `auth status`), [`gemini_signed_out`] (its login file); Codex tells it through its
//! app server (`codex_usage::fetch`, `account/read`).

use base64::Engine as _;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

use super::AgentKind;

/// The fingerprint of `agent`'s login here; `None` when it is not signed in, keeps no account
/// id or reports no usage (Gemini CLI).
#[must_use]
pub fn fingerprint(agent: AgentKind) -> Option<String> {
    match agent {
        AgentKind::ClaudeCode => claude(&super::claude_trust::config_file()?),
        AgentKind::Codex => codex(&codex_home()?),
        AgentKind::Gemini => gemini(&super::detect::home_dir()?.join(".gemini")),
        AgentKind::Antigravity => super::antigravity_login::fingerprint(),
        AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp => None,
    }
}

/// The fingerprint of the Gemini CLI home `home` (`~/.gemini`): its active Google account.
#[must_use]
pub fn gemini(home: &Path) -> Option<String> {
    let value = read(&home.join("google_accounts.json"))?;
    hash(value.get("active")?.as_str()?, "gemini")
}

/// The short form of a login fingerprint the settings show ("·3f2a"): tells two accounts apart
/// at a glance, names none.
#[must_use]
pub fn tag(fingerprint: &str) -> String {
    fingerprint.chars().take(4).collect()
}

fn codex_home() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CODEX_HOME").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    super::detect::home_dir().map(|h| h.join(".codex"))
}

/// The fingerprint of the Claude Code config file `file`: account and organization.
#[must_use]
pub fn claude(file: &Path) -> Option<String> {
    let value = read(file)?;
    let account = value.get("oauthAccount")?;
    let org = account
        .get("organizationUuid")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    hash(account.get("accountUuid")?.as_str()?, org)
}

/// The fingerprint of the Codex home `home`: workspace and user.
#[must_use]
pub fn codex(home: &Path) -> Option<String> {
    let value = read(&home.join("auth.json"))?;
    let tokens = value.get("tokens")?;
    let user = codex_user(tokens.get("id_token")?.as_str()?)?;
    hash(tokens.get("account_id")?.as_str()?, &user)
}

/// The user id in the payload of Codex's `id_token` (a JWT): the ChatGPT user id, else the
/// subject. The signature is not checked: the token is only read to tell logins apart.
fn codex_user(id_token: &str) -> Option<String> {
    let payload = id_token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .ok()?;
    let claims: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let auth = claims.get("https://api.openai.com/auth");
    ["chatgpt_user_id", "user_id"]
        .iter()
        .find_map(|k| auth?.get(*k)?.as_str())
        .or_else(|| claims.get("sub")?.as_str())
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

fn read(file: &Path) -> Option<serde_json::Value> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

/// The fingerprint of `id` within `scope` (organization, user); none without an id.
/// The fingerprint of the Antigravity account with the address `email` (its keyring item).
#[must_use]
pub fn antigravity_account(email: &str) -> Option<String> {
    hash(&email.trim().to_ascii_lowercase(), "antigravity")
}

/// The fingerprint of the Claude Code account `account` in organization `org`, as [`claude`]
/// makes it from `.claude.json`; for the ids in Claude Code's credential store.
#[must_use]
pub fn claude_account(account: &str, org: &str) -> Option<String> {
    hash(account, org)
}

fn hash(id: &str, scope: &str) -> Option<String> {
    let id = id.trim();
    if id.is_empty() {
        return None;
    }
    let mut digest = Sha256::new();
    digest.update(id.as_bytes());
    digest.update([0]);
    digest.update(scope.trim().as_bytes());
    Some(
        digest
            .finalize()
            .iter()
            .take(6)
            .map(|b| format!("{b:02x}"))
            .collect(),
    )
}

/// Whether the output of `claude auth status` (JSON) says nobody is signed in. Only an explicit
/// `"loggedIn": false` counts: an older Claude Code that prints text, or any other answer, is
/// unknown and never holds a worker back.
#[must_use]
pub fn claude_status_signed_out(stdout: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(stdout)
        .ok()
        .and_then(|v| v.get("loggedIn").and_then(serde_json::Value::as_bool))
        == Some(false)
}

/// Asks Claude Code (`program auth status`, bounded, in the environment a worker gets) whether
/// anybody is signed in here; `true` only when it says nobody is. Its output (account, address)
/// stays in this function and is wiped. A failure to run it is unknown (`false`).
pub async fn claude_signed_out(program: &Path) -> bool {
    let mut command = tokio::process::Command::new(program);
    command
        .args(["auth", "status"])
        // Never the caller's folder (a daemon inherits wherever it was started).
        .current_dir(std::env::temp_dir())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    super::env::apply(&mut command, super::env::from_process());
    let Ok(Ok(output)) =
        tokio::time::timeout(std::time::Duration::from_secs(30), command.output()).await
    else {
        return false;
    };
    let stdout = zeroize::Zeroizing::new(output.stdout);
    claude_status_signed_out(&stdout)
}

/// Whether Gemini CLI is installed here but its login file is missing (`gemini` signs in).
#[must_use]
pub fn gemini_signed_out() -> bool {
    matches!(
        super::acp::readiness_for(
            AgentKind::Gemini,
            super::acp::worker_binary(AgentKind::Gemini),
            &super::detect::search_dirs(),
            super::detect::home_dir().as_deref(),
            |_| None,
        ),
        super::acp::AgentReadiness::NotLoggedIn { .. }
    )
}

/// Sign-in screens of Gemini CLI, squashed (no whitespace, lower case): its code flow, its
/// headless refusal, the missing auth method and its chooser. Gemini CLI 0.69 shows the code
/// flow for a missing, expired and revoked login alike, before any model call.
pub const GEMINI_SIGN_IN: [&str; 6] = [
    "pleasevisitthefollowingurltoauthorizetheapplication",
    "entertheauthorizationcode",
    "manualauthorizationisrequired",
    "pleasesetanauthmethod",
    "howwouldyouliketoauthenticateforthisproject",
    "failedtosignin",
];

/// Whether `text` (terminal output) shows one of [`GEMINI_SIGN_IN`].
#[must_use]
pub fn gemini_sign_in_screen(text: &str) -> bool {
    let squashed: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    GEMINI_SIGN_IN.iter().any(|s| squashed.contains(s))
}

/// Asks Gemini CLI itself whether its sign-in works here, without a model call: it starts in
/// its agent mode (`--acp`, `--experimental-acp` before 0.33.0, [`super::capability`]) with
/// nothing on its input, no browser (`NO_BROWSER=true`) and the environment a worker gets. A working sign-in starts and ends at
/// the end of input within seconds; a missing, expired or revoked one shows its code prompt
/// ([`GEMINI_SIGN_IN`]) and waits. `true` only on that screen; no answer within 15 seconds or a
/// failure to start is unknown (`false`). The output stays in this function.
pub async fn gemini_check(program: &Path) -> bool {
    use tokio::io::AsyncReadExt as _;
    if gemini_signed_out() {
        return true;
    }
    let mut command = tokio::process::Command::new(program);
    command
        .arg(super::capability::gemini_acp_flag_of(program))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    super::env::apply(&mut command, super::env::from_process());
    for var in ["DISPLAY", "WAYLAND_DISPLAY", "MIR_SOCKET", "BROWSER"] {
        command.env_remove(var);
    }
    command.env("NO_BROWSER", "true");
    let Ok(mut child) = command.spawn() else {
        return false;
    };
    let (Some(mut out), Some(mut err)) = (child.stdout.take(), child.stderr.take()) else {
        return false;
    };
    let read = async {
        let mut seen = zeroize::Zeroizing::new(Vec::<u8>::new());
        let (mut a, mut b) = ([0u8; 4096], [0u8; 4096]);
        let (mut out_open, mut err_open) = (true, true);
        while out_open || err_open {
            let chunk = tokio::select! {
                r = out.read(&mut a), if out_open => {
                    let n = r.unwrap_or(0);
                    out_open = n > 0;
                    &a[..n]
                }
                r = err.read(&mut b), if err_open => {
                    let n = r.unwrap_or(0);
                    err_open = n > 0;
                    &b[..n]
                }
            };
            seen.extend_from_slice(chunk);
            if seen.len() > 64 * 1024 {
                let cut = seen.len() - 32 * 1024;
                seen.drain(..cut);
            }
            if gemini_sign_in_screen(&String::from_utf8_lossy(&seen)) {
                return true;
            }
        }
        false
    };
    let signed_out = tokio::time::timeout(std::time::Duration::from_secs(15), read)
        .await
        .unwrap_or(false);
    let _ = child.start_kill();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), child.wait()).await;
    signed_out
}

/// What `agy models` tells about Antigravity's login here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AntigravityLogin {
    /// Signed in: the models its account offers (may be empty on an unexpected answer).
    Ready(Vec<super::catalog::ListedModel>),
    /// Nobody is signed in (or the login no longer works).
    SignedOut,
    /// The CLI did not answer in time or could not be started.
    Unknown,
}

/// Antigravity's answers without a working login, squashed like [`GEMINI_SIGN_IN`]: `agy models`
/// ("Please sign in to view available models"), `agy -p` ("Authentication required. Please visit
/// the URL to log in") and its start screen ("You are currently not signed in").
pub const ANTIGRAVITY_SIGN_IN: [&str; 4] = [
    "pleasesignin",
    "authenticationrequired",
    "youarecurrentlynotsignedin",
    "secretkeyringislocked",
];

/// Whether `text` (output of `agy`) says nobody is signed in.
#[must_use]
pub fn antigravity_sign_in_screen(text: &str) -> bool {
    let squashed: String = text
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    ANTIGRAVITY_SIGN_IN.iter().any(|s| squashed.contains(s))
}

/// The verdict on one run of `agy models`: its sign-in answer is [`AntigravityLogin::SignedOut`],
/// a list of models is [`AntigravityLogin::Ready`], anything else unknown.
#[must_use]
pub fn antigravity_verdict(stdout: &str, stderr: &str) -> AntigravityLogin {
    if antigravity_sign_in_screen(stdout) || antigravity_sign_in_screen(stderr) {
        return AntigravityLogin::SignedOut;
    }
    let models = super::catalog::parse_antigravity_models(stdout);
    if models.is_empty() {
        AntigravityLogin::Unknown
    } else {
        AntigravityLogin::Ready(models)
    }
}

/// The environment of a background run of `agy` (a check, the usage query): a worker's
/// (`agent::env`), without a display or browser, so a missing login never opens a sign-in page.
/// Signed out, `agy -p` starts a browser sign-in and calls `open` through `PATH`; on macOS that
/// needs no display, so an `open` that refuses comes first in `PATH`.
pub fn antigravity_quiet_env(command: &mut tokio::process::Command) {
    #[cfg(target_os = "macos")]
    let stub = crate::paths::state_dir()
        .ok()
        .and_then(|state| no_browser_dir(&state).ok());
    #[cfg(not(target_os = "macos"))]
    let stub: Option<std::path::PathBuf> = None;
    super::env::apply(
        command,
        quiet_vars(super::env::from_process(), stub.as_deref()),
    );
}

/// `vars` without a display or browser, with `stub` (if any) first in `PATH`.
fn quiet_vars(
    vars: Vec<(std::ffi::OsString, std::ffi::OsString)>,
    stub: Option<&Path>,
) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let mut vars: Vec<_> = vars
        .into_iter()
        .filter(|(k, _)| {
            !["DISPLAY", "WAYLAND_DISPLAY", "MIR_SOCKET", "BROWSER"]
                .contains(&k.to_str().unwrap_or(""))
        })
        .collect();
    if let Some(stub) = stub {
        let rest = vars
            .iter()
            .position(|(k, _)| k == "PATH")
            .map(|i| vars.remove(i).1);
        let dirs =
            std::iter::once(stub.to_path_buf()).chain(rest.iter().flat_map(std::env::split_paths));
        if let Ok(path) = std::env::join_paths(dirs) {
            vars.push(("PATH".into(), path));
        }
    }
    vars
}

/// A folder under `state` holding an `open` that opens nothing and fails, written once.
#[cfg(any(target_os = "macos", all(test, unix)))]
fn no_browser_dir(state: &Path) -> std::io::Result<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    const SCRIPT: &str =
        "#!/bin/sh\n# Gitoodo: background runs of agy never open a browser.\nexit 1\n";
    let dir = state.join("no-browser");
    let open = dir.join("open");
    if std::fs::read_to_string(&open).ok().as_deref() != Some(SCRIPT) {
        std::fs::create_dir_all(&dir)?;
        let temp = dir.join("open.tmp");
        std::fs::write(&temp, SCRIPT)?;
        std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o755))?;
        std::fs::rename(&temp, &open)?;
    }
    Ok(dir)
}

/// Asks Antigravity itself (`agy models`, bounded, without a model call, in the environment a
/// worker gets) whether its login works here. A working login lists the account's models, which
/// become the settings' list ([`super::catalog::set_antigravity_models`]). Nothing of the login
/// is read by Gitoodo: the CLI reads its own keyring entry.
pub async fn antigravity_check(program: &Path) -> AntigravityLogin {
    let mut command = tokio::process::Command::new(program);
    command
        .arg("models")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    antigravity_quiet_env(&mut command);
    let Ok(Ok(output)) =
        tokio::time::timeout(std::time::Duration::from_secs(30), command.output()).await
    else {
        return AntigravityLogin::Unknown;
    };
    let verdict = antigravity_verdict(
        &String::from_utf8_lossy(&output.stdout),
        &String::from_utf8_lossy(&output.stderr),
    );
    if let AntigravityLogin::Ready(models) = &verdict {
        super::catalog::set_antigravity_models(models.clone(), None);
    }
    verdict
}

/// Whether Gemini CLI's settings (`~/.gemini/settings.json`) choose the personal Google login
/// (`security.auth.selectedType` `oauth-personal`, older builds `selectedAuthType`): Google
/// serves Gemini CLI only with an API key since 2026-06-18, a subscription runs on Antigravity.
#[must_use]
pub fn gemini_subscription_login(home: &Path) -> bool {
    let Some(settings) = read(&home.join(".gemini").join("settings.json")) else {
        return false;
    };
    let selected = settings
        .pointer("/security/auth/selectedType")
        .or_else(|| settings.get("selectedAuthType"))
        .and_then(serde_json::Value::as_str);
    let api_key = std::env::var_os("GEMINI_API_KEY").is_some_and(|k| !k.is_empty());
    selected == Some("oauth-personal") && !api_key
}

#[cfg(test)]
mod tests {
    /// Claude Code 2.x prints JSON; signed out it says `"loggedIn": false` (and exits with 1).
    #[test]
    fn only_claudes_own_no_is_signed_out() {
        assert!(super::claude_status_signed_out(
            br#"{"loggedIn": false, "authMethod": "none", "apiProvider": "firstParty"}"#
        ));
        for unknown in [
            &br#"{"loggedIn": true, "authMethod": "claude.ai"}"#[..],
            b"Logged in as someone",
            b"",
            br#"{"authMethod": "none"}"#,
        ] {
            assert!(!super::claude_status_signed_out(unknown));
        }
    }

    use super::*;

    #[test]
    fn gemini_names_its_active_account_only_by_fingerprint() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(gemini(dir.path()), None);
        std::fs::write(
            dir.path().join("google_accounts.json"),
            r#"{"active":"a@example.org","old":["b@example.org"]}"#,
        )
        .unwrap();
        let first = gemini(dir.path()).unwrap();
        assert_eq!(first.len(), 12);
        assert!(!first.contains('@'));
        std::fs::write(
            dir.path().join("google_accounts.json"),
            r#"{"active":"b@example.org","old":["a@example.org"]}"#,
        )
        .unwrap();
        let second = gemini(dir.path()).unwrap();
        assert_ne!(first, second, "another account, another fingerprint");
        assert_eq!(tag(&second).len(), 4);
        assert!(second.starts_with(&tag(&second)));
    }

    /// Gemini CLI 0.69's screens for a missing, expired or revoked sign-in (seen on Linux with
    /// fake credentials), each one counts; ordinary start output does not.
    #[test]
    fn gemini_sign_in_screens() {
        for screen in [
            "\u{1b}[2JPlease visit the following URL to authorize the application:\n\nhttps://x\n",
            "\u{1b}[1G\u{1b}[0JEnter the authorization code: ",
            "Manual authorization is required but the current session is non-interactive.",
            "Please set an Auth method in your settings.json or specify one of the following",
            "How would you like to authenticate for this project?",
        ] {
            assert!(gemini_sign_in_screen(screen), "{screen}");
        }
        assert!(!gemini_sign_in_screen(
            r#"{"jsonrpc":"2.0","id":1,"result":{}}"#
        ));
    }

    /// A fake Gemini CLI at its code prompt is signed out; one that starts and ends at the end
    /// of its input is not; neither makes a model call (#1259).
    #[cfg(unix)]
    #[tokio::test]
    async fn gemini_check_reads_the_cli_itself() {
        use std::os::unix::fs::PermissionsExt;
        if gemini_signed_out() {
            // Gemini CLI is installed here without a login file: the file check answers first.
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let make = |name: &str, body: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let dead = make(
            "dead",
            "[ \"$NO_BROWSER\" = true ] || exit 9\nprintf 'Please visit the following URL to authorize the application:\\n\\nhttps://accounts.example/x\\n\\nEnter the authorization code: '\nsleep 30",
        );
        let alive = make("alive", "cat >/dev/null\nexit 0");
        let start = std::time::Instant::now();
        assert!(gemini_check(&dead).await);
        assert!(!gemini_check(&alive).await);
        assert!(!gemini_check(Path::new("/nonexistent/gemini")).await);
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
    }

    fn claude_with(dir: &Path, account: &str, org: &str) -> Option<String> {
        let file = dir.join(".claude.json");
        let config = serde_json::json!({"oauthAccount": {
            "accountUuid": account, "organizationUuid": org, "emailAddress": "a@b"}});
        std::fs::write(&file, config.to_string()).unwrap();
        claude(&file)
    }

    /// An `id_token` with `claims` as payload (header and signature are not read).
    fn id_token(claims: &serde_json::Value) -> String {
        let payload =
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(claims.to_string().as_bytes());
        format!("eyJhbGciOiJub25lIn0.{payload}.sig")
    }

    fn codex_with(dir: &Path, account: &str, claims: &serde_json::Value) -> Option<String> {
        let auth = serde_json::json!({"tokens": {
            "account_id": account, "id_token": id_token(claims), "access_token": "x"}});
        std::fs::write(dir.join("auth.json"), auth.to_string()).unwrap();
        codex(dir)
    }

    fn user(id: &str) -> serde_json::Value {
        serde_json::json!({"sub": "auth0|s", "https://api.openai.com/auth": {"chatgpt_user_id": id}})
    }

    #[test]
    fn the_same_login_gives_the_same_fingerprint_and_names_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let print = claude_with(dir.path(), "abc-123", "org-1").unwrap();
        assert_eq!(print.len(), 12);
        assert!(!print.contains("abc"));
        assert_eq!(
            claude_with(dir.path(), "abc-123", "org-1"),
            Some(print.clone())
        );
        let codex_print = codex_with(dir.path(), "ws-1", &user("user-1")).unwrap();
        assert_eq!(
            codex_with(dir.path(), "ws-1", &user("user-1")),
            Some(codex_print)
        );
    }

    /// One person in another organization, or another seat of the same Codex workspace, has
    /// limits of its own: another fingerprint.
    #[test]
    fn another_organization_or_seat_gives_another_fingerprint() {
        let dir = tempfile::tempdir().unwrap();
        assert_ne!(
            claude_with(dir.path(), "abc-123", "org-1"),
            claude_with(dir.path(), "abc-123", "org-2")
        );
        assert_ne!(
            codex_with(dir.path(), "ws-1", &user("user-1")),
            codex_with(dir.path(), "ws-1", &user("user-2"))
        );
        // The subject stands in for an older token without the ChatGPT user id.
        let by_sub = |sub: &str| serde_json::json!({"sub": sub});
        assert_ne!(
            codex_with(dir.path(), "ws-1", &by_sub("auth0|a")),
            codex_with(dir.path(), "ws-1", &by_sub("auth0|b"))
        );
        // Without a user id there is none: a shared workspace id alone never matches.
        assert_eq!(codex_with(dir.path(), "ws-1", &serde_json::json!({})), None);
    }

    #[test]
    fn no_account_no_fingerprint() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(codex(dir.path()), None);
        std::fs::write(
            dir.path().join("auth.json"),
            r#"{"tokens":{"account_id":"ws-1","id_token":"not-a-jwt"}}"#,
        )
        .unwrap();
        assert_eq!(codex(dir.path()), None);
        assert_eq!(claude_with(dir.path(), " ", "org-1"), None);
        let file = dir.path().join(".claude.json");
        std::fs::write(&file, "{").unwrap();
        assert_eq!(claude(&file), None);
    }

    /// Signed out, `agy -p` opens its sign-in page with `open` from `PATH`; a background run
    /// finds Gitoodo's refusing `open` first, so nothing reaches the browser.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_background_agy_cannot_open_a_browser() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let stub = no_browser_dir(dir.path()).unwrap();
        assert_eq!(no_browser_dir(dir.path()).unwrap(), stub);
        let agy = dir.path().join("agy");
        std::fs::write(
            &agy,
            "#!/bin/sh\ncommand -v open\nopen https://example.invalid/ && echo opened || echo refused\n",
        )
        .unwrap();
        std::fs::set_permissions(&agy, std::fs::Permissions::from_mode(0o755)).unwrap();
        let vars = vec![
            ("PATH".into(), "/usr/bin:/bin".into()),
            ("HOME".into(), "/h".into()),
            ("BROWSER".into(), "x".into()),
        ];
        let vars = quiet_vars(vars, Some(&stub));
        assert!(!vars.iter().any(|(k, _)| k == "BROWSER"));
        let mut command = tokio::process::Command::new(&agy);
        command.env_clear().envs(vars);
        let out = command.output().await.unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            format!("{}\nrefused\n", stub.join("open").display())
        );
    }

    /// On macOS the check and the usage query get that `open` from the real environment.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_quiet_environment_puts_the_refusing_open_first() {
        let mut command = tokio::process::Command::new("agy");
        antigravity_quiet_env(&mut command);
        let path = command
            .as_std()
            .get_envs()
            .find(|(k, _)| *k == "PATH")
            .and_then(|(_, v)| v)
            .map(std::ffi::OsStr::to_os_string)
            .unwrap();
        let first = std::env::split_paths(&path).next().unwrap();
        assert!(first.join("open").is_file(), "{}", first.display());
        assert!(first.ends_with("no-browser"));
    }
}
