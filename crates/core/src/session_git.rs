//! Git transport of the processes Gitoodo starts besides its workers: the person's own sessions
//! in the app and in the system terminal (release and stall sessions included) and prompt
//! automations. A plain `git push` there used to authenticate with whatever the machine's git
//! credential helper had stored for the forge host (the macOS keychain, a credential manager),
//! often another login than the orchestrator account chosen for that host (#764).
//!
//! For every forge host with an orchestrator account, such a process gets git configuration in its
//! environment (`GIT_CONFIG_COUNT`, read after every configuration file):
//!
//! - `credential.<origin>.helper=` (empty) clears the helpers configured so far for that host
//!   only, so the system keychain helper is not asked there; every other host keeps the machine's
//!   own helpers.
//! - `credential.<origin>.helper=!'<gitoodo>' git-credential` adds Gitoodo's own helper, which
//!   answers with the orchestrator account's login and token, read from the system store at the
//!   moment git asks ([`answer`]).
//!
//! The token is never part of the environment, an argument, a file or a log line: only the helper
//! path and the host are. Without an orchestrator account for a host nothing changes for it.
//! Workers do not get this: they deliver with `gitoodo worker push` (`crate::worker_pr`).

use crate::model::ForgeKind;
use crate::orchestration::acting::host_key;
use crate::orchestration::config::Config;
use crate::store::settings::AccountConfig;
use std::path::Path;

/// The CLI subcommand git runs as credential helper (`gitoodo git-credential get`).
pub const HELPER_SUBCOMMAND: &str = "git-credential";

/// Most bytes of a credential request the helper reads.
pub const MAX_REQUEST: usize = 16 * 1024;

/// The origin git talks to for an account at `base_url` (`scheme://host[:port]`, lower case, no
/// path): `https://github.com` for an account stored with the GitHub API origin. `None` for
/// anything but a plain http(s) address.
#[must_use]
pub fn git_origin(base_url: &str) -> Option<String> {
    let url = url::Url::parse(base_url.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let host = url.host_str()?.to_ascii_lowercase();
    let host = if host == "api.github.com" {
        "github.com".to_owned()
    } else {
        host
    };
    Some(match url.port() {
        Some(port) => format!("{}://{host}:{port}", url.scheme()),
        None => format!("{}://{host}", url.scheme()),
    })
}

/// One forge host whose git transport goes through the orchestrator account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route<'a> {
    /// [`git_origin`] of the host.
    pub origin: String,
    pub account: &'a AccountConfig,
}

/// Every forge host with an orchestrator account that is still connected (same origin as the
/// host it was chosen for), each origin once.
#[must_use]
pub fn routes<'a>(config: &Config, accounts: &'a [AccountConfig]) -> Vec<Route<'a>> {
    let mut out: Vec<Route<'a>> = Vec::new();
    for (key, id) in &config.orchestrator_accounts {
        let Some(account) = accounts
            .iter()
            .find(|a| &a.id == id && host_key(&a.base_url) == *key)
        else {
            continue;
        };
        let Some(origin) = git_origin(&account.base_url) else {
            continue;
        };
        if !out.iter().any(|r| r.origin == origin) {
            out.push(Route { origin, account });
        }
    }
    out
}

/// The `credential.helper` value that runs `cli` as git's helper. Git runs it through the shell
/// with the action appended (`… git-credential get`), so the path is single-quoted; on Windows
/// with forward slashes, which git's shell and Windows both understand. `None` for an empty path
/// or one with a line break.
#[must_use]
pub fn helper_value(cli: &Path) -> Option<String> {
    let text = cli.to_string_lossy();
    if text.is_empty() || text.contains(['\n', '\r', '\0']) {
        return None;
    }
    let text = if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.into_owned()
    };
    Some(format!(
        "!'{}' {HELPER_SUBCOMMAND}",
        text.replace('\'', r"'\''")
    ))
}

/// The git configuration pairs for `origins`: per origin the reset of the helper list and
/// Gitoodo's helper. Empty without origins or a usable helper path.
#[must_use]
pub fn config_pairs(origins: &[String], cli: &Path) -> Vec<(String, String)> {
    let Some(helper) = helper_value(cli) else {
        return Vec::new();
    };
    origins
        .iter()
        .flat_map(|origin| {
            let key = format!("credential.{origin}.helper");
            [(key.clone(), String::new()), (key, helper.clone())]
        })
        .collect()
}

/// The environment that adds `pairs` as git configuration after what is already set: the
/// existing `GIT_CONFIG_COUNT` entries (read through `existing`) are carried over, so a person's
/// own command-line configuration stays. Empty without pairs.
#[must_use]
pub fn config_env(
    existing: impl Fn(&str) -> Option<String>,
    pairs: &[(String, String)],
) -> Vec<(String, String)> {
    if pairs.is_empty() {
        return Vec::new();
    }
    let mut env = Vec::new();
    let count = existing("GIT_CONFIG_COUNT")
        .and_then(|n| n.trim().parse::<usize>().ok())
        .unwrap_or(0)
        .min(1000);
    for i in 0..count {
        for name in [
            format!("GIT_CONFIG_KEY_{i}"),
            format!("GIT_CONFIG_VALUE_{i}"),
        ] {
            if let Some(value) = existing(&name) {
                env.push((name, value));
            }
        }
    }
    for (offset, (key, value)) in pairs.iter().enumerate() {
        env.push((format!("GIT_CONFIG_KEY_{}", count + offset), key.clone()));
        env.push((
            format!("GIT_CONFIG_VALUE_{}", count + offset),
            value.clone(),
        ));
    }
    env.push((
        "GIT_CONFIG_COUNT".to_owned(),
        (count + pairs.len()).to_string(),
    ));
    env
}

/// The environment of a session or automation started now: [`config_env`] for every host of
/// [`routes`], with `cli` (the token-reading `gitoodo`) as helper. Empty when no host has an
/// orchestrator account, so the process keeps the machine's own git credentials.
#[must_use]
pub fn session_env(
    config: &Config,
    accounts: &[AccountConfig],
    cli: &Path,
    existing: impl Fn(&str) -> Option<String>,
) -> Vec<(String, String)> {
    let origins: Vec<String> = routes(config, accounts)
        .into_iter()
        .map(|r| r.origin)
        .collect();
    config_env(existing, &config_pairs(&origins, cli))
}

/// Sets the entries of `extra` in `env`, replacing a variable of the same name.
pub fn merge_into(env: &mut Vec<(String, String)>, extra: Vec<(String, String)>) {
    for (name, value) in extra {
        env.retain(|(k, _)| *k != name);
        env.push((name, value));
    }
}

/// The origin a git credential request (`protocol=…`, `host=…` lines) asks for, normalised like
/// [`git_origin`]. `None` for anything but http(s) or without a host.
#[must_use]
pub fn requested_origin(request: &str) -> Option<String> {
    let mut protocol = None;
    let mut host = None;
    for line in request.lines() {
        if line.is_empty() {
            break;
        }
        match line.split_once('=') {
            Some(("protocol", value)) => protocol = Some(value.trim()),
            Some(("host", value)) => host = Some(value.trim()),
            _ => {}
        }
    }
    let (protocol, host) = (protocol?, host?);
    if host.is_empty() || host.contains(['/', '@']) {
        return None;
    }
    git_origin(&format!("{protocol}://{host}"))
}

/// The git user name that goes with a token on each forge.
#[must_use]
pub fn username(kind: ForgeKind, login: &str) -> String {
    crate::worker_pr::push_username(kind, login)
}

/// The account the helper answers with for `request`: the orchestrator account of the requested
/// host, `None` for every other host.
#[must_use]
pub fn answer<'a>(request: &str, routes: &[Route<'a>]) -> Option<&'a AccountConfig> {
    let asked = requested_origin(request)?;
    routes.iter().find(|r| r.origin == asked).map(|r| r.account)
}

/// The helper's reply to git: user name and token, nothing else.
#[must_use]
pub fn reply(user: &str, token: &str) -> String {
    format!("username={user}\npassword={token}\n")
}

/// The login a git credential store of this machine holds for `origin` besides the orchestrator
/// account's `login` (compared without case), never a secret. `None` when none is stored, it is
/// the same login, or it cannot be told without asking the person (no prompt is ever shown).
///
/// macOS: the keychain's internet password for that host as git stores it, read without its
/// secret (`security find-internet-password` without `-g`). Elsewhere: the machine's own git
/// credential helpers (`git credential fill`), without a prompt; only the user name is kept.
pub async fn other_stored_login(origin: &str, login: &str) -> Option<String> {
    let stored = stored_login(origin).await?;
    (!stored.is_empty() && !stored.eq_ignore_ascii_case(login)).then_some(stored)
}

/// How long one look at the machine's credential store may take.
const STORE_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

async fn stored_login(origin: &str) -> Option<String> {
    let url = url::Url::parse(origin).ok()?;
    let host = url.host_str()?.to_owned();
    let output = if cfg!(target_os = "macos") {
        let mut command = tokio::process::Command::new("/usr/bin/security");
        command
            .args(["find-internet-password", "-s", &host])
            .args([
                "-r",
                if url.scheme() == "https" {
                    "htps"
                } else {
                    "http"
                },
            ])
            .args(["-t", "dflt"]);
        if let Some(port) = url.port() {
            command.args(["-P", &port.to_string()]);
        }
        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true);
        tokio::time::timeout(STORE_WAIT, command.output())
            .await
            .ok()?
            .ok()?
    } else {
        fill_output(&url).await?
    };
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    if cfg!(target_os = "macos") {
        keychain_account(&text)
    } else {
        fill_username(&text)
    }
}

/// `git credential fill` for `url` with the machine's own helpers and no prompt of any kind.
async fn fill_output(url: &url::Url) -> Option<std::process::Output> {
    use tokio::io::AsyncWriteExt as _;
    let mut command = tokio::process::Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key.to_str().is_some_and(|name| {
            name.starts_with(crate::secrets::SERVICE_TOKEN_ENV_PREFIX)
                || name.starts_with("GITOODO_ASKPASS_")
        }) {
            command.env_remove(&key);
        }
    }
    command
        .args(["-c", "credential.interactive=false", "credential", "fill"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env_remove("GIT_ASKPASS")
        .env_remove("SSH_ASKPASS")
        .env_remove("GIT_CONFIG_COUNT")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    let mut child = command.spawn().ok()?;
    let request = format!(
        "protocol={}\nhost={}\n\n",
        url.scheme(),
        url.port().map_or_else(
            || url.host_str().unwrap_or_default().to_owned(),
            |port| format!("{}:{port}", url.host_str().unwrap_or_default()),
        )
    );
    let mut stdin = child.stdin.take()?;
    stdin.write_all(request.as_bytes()).await.ok()?;
    drop(stdin);
    tokio::time::timeout(STORE_WAIT, child.wait_with_output())
        .await
        .ok()?
        .ok()
}

/// The `acct` attribute of `security find-internet-password` output.
#[must_use]
pub fn keychain_account(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("\"acct\"<blob>=")?;
        let value = rest.strip_prefix('"')?.strip_suffix('"')?;
        (!value.is_empty()).then(|| value.to_owned())
    })
}

/// The `username=` line of `git credential fill` output; the rest (the secret) is dropped.
#[must_use]
pub fn fill_username(text: &str) -> Option<String> {
    text.lines()
        .find_map(|line| line.strip_prefix("username="))
        .map(str::to_owned)
        .filter(|u| !u.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: &str, kind: ForgeKind, base_url: &str, login: &str) -> AccountConfig {
        AccountConfig {
            id: id.into(),
            kind,
            label: id.into(),
            base_url: base_url.into(),
            login: login.into(),
        }
    }

    fn setup() -> (Config, Vec<AccountConfig>) {
        let accounts = vec![
            account("own", ForgeKind::Gitea, "http://forge.lan:3300", "person"),
            account(
                "bot",
                ForgeKind::Gitea,
                "http://forge.lan:3300/",
                "gitoodo-worker",
            ),
            account("gh", ForgeKind::GitHub, "https://api.github.com", "person"),
        ];
        let mut config = Config::default();
        config.set_orchestrator_account("http://forge.lan:3300", Some(&accounts[1]), &accounts);
        (config, accounts)
    }

    fn env_map(env: &[(String, String)]) -> std::collections::BTreeMap<String, String> {
        env.iter().cloned().collect()
    }

    #[test]
    fn origins_are_plain_lower_case_http_origins() {
        assert_eq!(
            git_origin("http://Forge.LAN:3300/").as_deref(),
            Some("http://forge.lan:3300")
        );
        assert_eq!(
            git_origin("https://git.example.org/sub/").as_deref(),
            Some("https://git.example.org")
        );
        assert_eq!(
            git_origin("https://api.github.com").as_deref(),
            Some("https://github.com")
        );
        assert_eq!(git_origin("ssh://git@host/x"), None);
        assert_eq!(git_origin("https://user:pw@host"), None);
    }

    /// The environment scopes the helper to the orchestrator account's host, resets the machine's
    /// helpers only there and carries no token.
    #[cfg(unix)]
    #[test]
    fn the_session_environment_answers_only_for_the_orchestrator_host() {
        let (config, accounts) = setup();
        let env = session_env(&config, &accounts, Path::new("/opt/My App/gitoodo"), |_| {
            None
        });
        let map = env_map(&env);
        assert_eq!(map["GIT_CONFIG_COUNT"], "2");
        assert_eq!(
            map["GIT_CONFIG_KEY_0"],
            "credential.http://forge.lan:3300.helper"
        );
        assert_eq!(map["GIT_CONFIG_VALUE_0"], "");
        assert_eq!(
            map["GIT_CONFIG_KEY_1"],
            "credential.http://forge.lan:3300.helper"
        );
        assert_eq!(
            map["GIT_CONFIG_VALUE_1"],
            "!'/opt/My App/gitoodo' git-credential"
        );
        assert!(
            !env.iter()
                .any(|(k, v)| k.contains("github") || v.contains("github")),
            "a host without orchestrator account keeps its own helpers: {env:?}"
        );
    }

    #[test]
    fn without_an_orchestrator_account_nothing_changes() {
        let (_, accounts) = setup();
        assert!(
            session_env(
                &Config::default(),
                &accounts,
                Path::new("/bin/gitoodo"),
                |_| None
            )
            .is_empty()
        );
        // A chosen account that is gone or moved to another host counts as none.
        let mut config = Config::default();
        config
            .orchestrator_accounts
            .insert("http://forge.lan:3300".into(), "missing".into());
        assert!(session_env(&config, &accounts, Path::new("/bin/gitoodo"), |_| None).is_empty());
    }

    #[test]
    fn existing_command_line_configuration_is_kept_in_front() {
        let existing = |name: &str| match name {
            "GIT_CONFIG_COUNT" => Some("1".to_owned()),
            "GIT_CONFIG_KEY_0" => Some("core.editor".to_owned()),
            "GIT_CONFIG_VALUE_0" => Some("vim".to_owned()),
            _ => None,
        };
        let env = config_env(existing, &[("a.b".into(), "c".into())]);
        let map = env_map(&env);
        assert_eq!(map["GIT_CONFIG_COUNT"], "2");
        assert_eq!(map["GIT_CONFIG_KEY_0"], "core.editor");
        assert_eq!(map["GIT_CONFIG_VALUE_0"], "vim");
        assert_eq!(map["GIT_CONFIG_KEY_1"], "a.b");
        assert_eq!(map["GIT_CONFIG_VALUE_1"], "c");
    }

    #[cfg(unix)]
    #[test]
    fn a_quote_in_the_helper_path_stays_inside_the_shell_word() {
        assert_eq!(
            helper_value(Path::new("/tmp/it's/gitoodo")).as_deref(),
            Some(r"!'/tmp/it'\''s/gitoodo' git-credential")
        );
        assert_eq!(helper_value(Path::new("")), None);
        assert_eq!(helper_value(Path::new("/a\nb")), None);
    }

    #[test]
    fn the_helper_answers_for_the_orchestrator_host_and_nothing_else() {
        let (config, accounts) = setup();
        let routes = routes(&config, &accounts);
        let ours = answer(
            "protocol=http\nhost=FORGE.lan:3300\npath=o/r.git\n\n",
            &routes,
        );
        assert_eq!(ours.map(|a| a.login.as_str()), Some("gitoodo-worker"));
        for other in [
            "protocol=http\nhost=forge.lan\n",
            "protocol=https\nhost=forge.lan:3300\n",
            "protocol=http\nhost=other.lan:3300\n",
            "protocol=https\nhost=github.com\n",
            "host=forge.lan:3300\n",
            "protocol=http\nhost=evil@forge.lan:3300\n",
            "",
        ] {
            assert!(answer(other, &routes).is_none(), "{other:?}");
        }
        assert_eq!(reply("u", "t"), "username=u\npassword=t\n");
    }

    #[test]
    fn stored_logins_are_read_without_their_secret() {
        let keychain = "keychain: \"/Users/a/Library/Keychains/login.keychain-db\"\n\
            attributes:\n    \"acct\"<blob>=\"claude-code-agent\"\n    \"srvr\"<blob>=\"forge.lan\"\n";
        assert_eq!(
            keychain_account(keychain).as_deref(),
            Some("claude-code-agent")
        );
        assert_eq!(keychain_account("attributes:\n"), None);
        assert_eq!(
            fill_username("protocol=http\nhost=x\nusername=other\npassword=secret\n").as_deref(),
            Some("other")
        );
        assert_eq!(fill_username("password=secret\n"), None);
    }
}
