//! `gitoodo account add|token|list|remove` (#1208): forge accounts without the app, for a
//! server without a desktop. The token comes on stdin only (never as an argument, so it stays
//! out of the shell history and the process list), is checked against the forge and then kept
//! in the system keyring or, where none answers (headless Linux), as a systemd credential that
//! both services load ([`gitoodo_core::service_credentials`]).

use gitoodo_core::model::ForgeKind;
use gitoodo_core::secrets::{KeyringStore, SecretStore, ServiceEnvStore, Token};
#[cfg(unix)]
use gitoodo_core::service_credentials::store as store_credential;
use gitoodo_core::store::settings::{AccountConfig, Settings, load_settings, save_settings};
use std::io::Write as _;
use std::process::ExitCode;
use zeroize::Zeroizing;

/// Where a token is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    /// The system keyring (macOS Keychain, Windows Credential Manager, Secret Service).
    Keyring,
    /// A systemd credential for the services (Linux).
    Credential,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AccountCommand {
    Add {
        kind: ForgeKind,
        url: String,
        label: Option<String>,
        id: Option<String>,
        keep: Option<Keep>,
    },
    Token {
        account: String,
        keep: Option<Keep>,
    },
    List,
    Remove {
        account: String,
    },
}

const USAGE: &str = "usage: gitoodo account add --forge forgejo|gitea|github|gitlab --url <url> \
                     --token-stdin [--label <name>] [--id <id>] [--store keyring|credential]\n\
                     \x20      gitoodo account token <account> --token-stdin [--store keyring|credential]\n\
                     \x20      gitoodo account list\n\
                     \x20      gitoodo account remove <account>";

pub(crate) fn parse_kind(word: &str) -> Result<ForgeKind, String> {
    match word.to_ascii_lowercase().as_str() {
        "forgejo" | "gitea" => Ok(ForgeKind::Gitea),
        "github" => Ok(ForgeKind::GitHub),
        "gitlab" => Ok(ForgeKind::GitLab),
        other => Err(format!(
            "unknown forge {other}; one of forgejo, gitea, github, gitlab"
        )),
    }
}

fn parse_keep(word: &str) -> Result<Keep, String> {
    match word {
        "keyring" => Ok(Keep::Keyring),
        "credential" => Ok(Keep::Credential),
        other => Err(format!("unknown store {other}; one of keyring, credential")),
    }
}

/// # Errors
/// Unknown words, a missing value, or a token given any other way than `--token-stdin`.
pub fn parse(words: &[&str]) -> Result<AccountCommand, String> {
    let (sub, rest) = words.split_first().ok_or(USAGE)?;
    let mut positional = Vec::new();
    let (mut kind, mut url, mut label, mut id, mut keep) = (None, None, None, None, None);
    let mut token_stdin = false;
    let mut flags = rest.iter();
    while let Some(word) = flags.next() {
        let mut value = |name: &str| {
            flags
                .next()
                .map(|v| (*v).to_owned())
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match *word {
            "--forge" => kind = Some(parse_kind(&value("--forge")?)?),
            "--url" => url = Some(value("--url")?),
            "--label" => label = Some(value("--label")?),
            "--id" => id = Some(value("--id")?),
            "--store" => keep = Some(parse_keep(&value("--store")?)?),
            "--token-stdin" => token_stdin = true,
            "--token" => {
                return Err(
                    "the token never goes on the command line; pipe it in with --token-stdin"
                        .to_owned(),
                );
            }
            other if other.starts_with("--") => return Err(format!("unknown option {other}")),
            other => positional.push(other.to_owned()),
        }
    }
    let needs_token = || {
        if token_stdin {
            Ok(())
        } else {
            Err("the token comes on stdin: add --token-stdin".to_owned())
        }
    };
    match (*sub, positional.as_slice()) {
        ("add", []) => {
            needs_token()?;
            Ok(AccountCommand::Add {
                kind: kind.ok_or("account add needs --forge")?,
                url: url.ok_or("account add needs --url")?,
                label,
                id,
                keep,
            })
        }
        ("token", [account]) => {
            needs_token()?;
            Ok(AccountCommand::Token {
                account: account.clone(),
                keep,
            })
        }
        ("list", []) => Ok(AccountCommand::List),
        ("remove", [account]) => Ok(AccountCommand::Remove {
            account: account.clone(),
        }),
        _ => Err(USAGE.to_owned()),
    }
}

fn line(text: &str) {
    let _ = writeln!(std::io::stdout(), "{text}");
}

/// Whether this is a machine without the app's desktop: Linux without a graphical session. The
/// hints then name the command line instead of the app (#1208).
pub(crate) fn headless() -> bool {
    cfg!(target_os = "linux")
        && ["DISPLAY", "WAYLAND_DISPLAY"]
            .iter()
            .all(|key| std::env::var_os(key).is_none_or(|v| v.is_empty()))
}

/// Accounts, tokens and repositories are set up by a person: a worker session (its issue in
/// `GITOODO_ISSUE`) is refused, so a worker never connects an account or switches a repo on.
///
/// # Errors
/// `issue` names a worker's issue.
pub(crate) fn refuse_in_worker(issue: Option<&str>) -> Result<(), String> {
    match issue {
        Some(issue) if !issue.trim().is_empty() => Err(
            "refused inside a worker session: accounts, tokens and repositories are set up by a \
             person, in the app or a terminal of their own"
                .to_owned(),
        ),
        _ => Ok(()),
    }
}

pub async fn run(command: AccountCommand) -> ExitCode {
    let issue = gitoodo_core::work_key::read_env_key();
    if let Err(e) = refuse_in_worker(issue.as_deref()) {
        let _ = writeln!(std::io::stderr(), "{e}");
        return ExitCode::FAILURE;
    }
    let result = match command {
        AccountCommand::Add {
            kind,
            url,
            label,
            id,
            keep,
        } => add(kind, &url, label.as_deref(), id.as_deref(), keep).await,
        AccountCommand::Token { account, keep } => replace(&account, keep).await,
        AccountCommand::List => list(),
        AccountCommand::Remove { account } => remove(&account),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "gitoodo: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Reads the token from stdin: hidden typing on a terminal, else the whole input. Surrounding
/// whitespace is dropped; the buffer is wiped when dropped.
fn read_token() -> Result<Zeroizing<String>, String> {
    use std::io::{IsTerminal as _, Read as _};
    let mut text = Zeroizing::new(String::new());
    if std::io::stdin().is_terminal() {
        let _ = write!(std::io::stderr(), "token (input hidden): ");
        let _ = std::io::stderr().flush();
        read_hidden_line(&mut text)?;
        let _ = writeln!(std::io::stderr());
    } else {
        std::io::stdin()
            .take(64 * 1024)
            .read_to_string(&mut text)
            .map_err(|e| format!("reading the token from stdin: {e}"))?;
    }
    let token = Zeroizing::new(text.trim().to_owned());
    if token.is_empty() {
        return Err("no token on stdin".to_owned());
    }
    Ok(token)
}

#[cfg(unix)]
fn read_hidden_line(text: &mut String) -> Result<(), String> {
    use nix::sys::termios::{LocalFlags, SetArg, tcgetattr, tcsetattr};
    let stdin = std::io::stdin();
    let saved = tcgetattr(&stdin).map_err(|e| e.to_string())?;
    let mut quiet = saved.clone();
    quiet.local_flags.remove(LocalFlags::ECHO);
    quiet.local_flags.insert(LocalFlags::ECHONL);
    tcsetattr(&stdin, SetArg::TCSANOW, &quiet).map_err(|e| e.to_string())?;
    let read = stdin.read_line(text);
    let _ = tcsetattr(&stdin, SetArg::TCSANOW, &saved);
    read.map(|_| ())
        .map_err(|e| format!("reading the token: {e}"))
}

#[cfg(not(unix))]
fn read_hidden_line(_: &mut String) -> Result<(), String> {
    Err("type the token through a pipe: … | gitoodo account … --token-stdin".to_owned())
}

/// The account `reference` names: its id, else the one account with that label or login.
pub(crate) fn find<'a>(
    settings: &'a Settings,
    reference: &str,
) -> Result<&'a AccountConfig, String> {
    if let Some(account) = settings.accounts.iter().find(|a| a.id == reference) {
        return Ok(account);
    }
    let matches: Vec<&AccountConfig> = settings
        .accounts
        .iter()
        .filter(|a| {
            a.label.eq_ignore_ascii_case(reference) || a.login.eq_ignore_ascii_case(reference)
        })
        .collect();
    match matches.as_slice() {
        [one] => Ok(one),
        [] => Err(format!(
            "no account {reference}; `gitoodo account list` shows the accounts"
        )),
        _ => Err(format!(
            "{reference} names several accounts; use the id from `gitoodo account list`"
        )),
    }
}

/// An id `--id` may set: letters, digits, `-`, `_`, `.`, at most 64 characters.
fn check_id(id: &str) -> Result<(), String> {
    let ok = !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "account id {id}: letters, digits, '-', '_' and '.' only, at most 64 characters"
        ))
    }
}

/// A fresh id `acc-<time>-<n>`, as the app makes them.
fn new_id(settings: &Settings) -> String {
    let nanos = time::OffsetDateTime::now_utc().unix_timestamp_nanos();
    (0u32..)
        .map(|n| format!("acc-{nanos:x}-{n:x}"))
        .find(|id| !taken(settings, id))
        .unwrap_or_default()
}

/// Whether `id` or its credential or variable name is already another account's.
fn taken(settings: &Settings, id: &str) -> bool {
    use gitoodo_core::secrets::{service_credential_name, service_token_env};
    settings.accounts.iter().any(|a| {
        a.id == id
            || service_credential_name(&a.id) == service_credential_name(id)
            || service_token_env(&a.id) == service_token_env(id)
    })
}

/// What the forge says about a token: whose it is and which scopes it lacks.
struct Checked {
    login: String,
    missing: Vec<gitoodo_core::forge::scopes::MissingScope>,
}

async fn check(kind: ForgeKind, url: &str, token: &str) -> Result<Checked, String> {
    let adapter = gitoodo_core::forge::audited_adapter_for(kind, url, token, "account")
        .map_err(|e| format!("{url}: {e}"))?;
    let user = adapter
        .current_user()
        .await
        .map_err(|e| format!("the forge refused the token: {e}"))?;
    let mut scopes = adapter.missing_scopes().await.map_err(|e| e.to_string())?;
    for scope in adapter.missing_extra_scopes().await.unwrap_or_default() {
        if !scopes.contains(&scope) {
            scopes.push(scope);
        }
    }
    Ok(Checked {
        login: user.login,
        missing: gitoodo_core::forge::scopes::classify_all(kind, &scopes),
    })
}

fn report_scopes(missing: &[gitoodo_core::forge::scopes::MissingScope]) {
    use gitoodo_core::forge::scopes::ScopeNeed;
    for scope in missing {
        let need = match scope.need {
            ScopeNeed::Required => "required, the account cannot sync without it",
            ScopeNeed::Optional => "optional",
        };
        line(&format!(
            "warning: the token lacks scope {} ({need})",
            scope.scope
        ));
    }
}

/// The store to keep the token in: the one asked for, else the keyring where it answers without
/// a dialog, else (Linux) a service credential.
fn choose(keep: Option<Keep>, store: &ServiceEnvStore<KeyringStore>) -> Result<Keep, String> {
    match keep {
        Some(Keep::Credential) if !cfg!(unix) => {
            Err("--store credential needs systemd (Linux)".to_owned())
        }
        Some(Keep::Keyring) if !store.keyring_usable() => Err(
            "the system keyring does not answer without a dialog here; use --store credential"
                .to_owned(),
        ),
        Some(keep) => Ok(keep),
        None if store.keyring_usable() => Ok(Keep::Keyring),
        None if cfg!(target_os = "linux") => Ok(Keep::Credential),
        None => Err("no system keyring answers; tokens cannot be kept here".to_owned()),
    }
}

/// Keeps `token` for `account_id` in `keep` and returns what was done.
fn keep_token(
    keep: Keep,
    store: &ServiceEnvStore<impl SecretStore>,
    account_id: &str,
    token: &str,
    store_credential: impl FnOnce(&str, &str) -> Result<Vec<String>, String>,
) -> Result<Vec<String>, String> {
    match keep {
        Keep::Keyring => {
            store
                .set(account_id, &Token::new(token))
                .map_err(|e| e.to_string())?;
            // A credential kept earlier would win over the keyring; it goes.
            let mut notes = vec!["token kept in the system keyring".to_owned()];
            notes.extend(gitoodo_core::service_credentials::forget(account_id).unwrap_or_default());
            Ok(notes)
        }
        Keep::Credential => {
            let mut notes = store_credential(account_id, token)?;
            if store.keyring_usable() {
                match forget_token(Keep::Keyring, store, account_id) {
                    Ok(removed) => notes.extend(removed),
                    Err(error) => notes.push(format!(
                        "warning: could not remove the old token from the system keyring: {error}"
                    )),
                }
            }
            Ok(notes)
        }
    }
}

#[cfg(not(unix))]
fn store_credential(_: &str, _: &str) -> Result<Vec<String>, String> {
    Err("--store credential needs systemd (Linux)".to_owned())
}

fn config_dir() -> Result<std::path::PathBuf, String> {
    gitoodo_core::paths::config_dir().map_err(|e| e.to_string())
}

async fn add(
    kind: ForgeKind,
    url: &str,
    label: Option<&str>,
    id: Option<&str>,
    keep: Option<Keep>,
) -> Result<(), String> {
    let dir = config_dir()?;
    let settings = load_settings(&dir).map_err(|e| e.to_string())?.settings;
    if let Some(id) = id {
        check_id(id)?;
        if taken(&settings, id) {
            return Err(format!(
                "account id {id} is taken (or maps to the same token name)"
            ));
        }
    }
    let store = ServiceEnvStore::new(KeyringStore::new());
    let keep = choose(keep, &store)?;
    let token = read_token()?;
    let url = gitoodo_core::forge::resolve::resolve_base_url(url)
        .await
        .map_err(|e| format!("{url}: {e}"))?;
    let url = url.trim_end_matches('/').to_owned();
    let checked = check(kind, &url, &token).await?;
    if settings.accounts.iter().any(|a| {
        a.kind == kind && a.base_url.eq_ignore_ascii_case(&url) && a.login == checked.login
    }) {
        return Err(format!(
            "{} on {url} is already an account; replace its token with `gitoodo account token`",
            checked.login
        ));
    }
    let id = id.map_or_else(|| new_id(&settings), str::to_owned);
    let notes = keep_token(keep, &store, &id, &token, store_credential)?;
    let account = AccountConfig {
        id: id.clone(),
        kind,
        label: label
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map_or_else(|| checked.login.clone(), str::to_owned),
        base_url: url.clone(),
        login: checked.login.clone(),
    };
    // Read again right before writing, so a change made meanwhile is kept.
    let mut settings = load_settings(&dir).map_err(|e| e.to_string())?.settings;
    settings.accounts.push(account);
    if let Err(e) = save_settings(&dir, &settings) {
        let _ = forget_token(keep, &store, &id);
        return Err(e.to_string());
    }
    tracing::info!(
        target: gitoodo_core::logging::AUDIT_TARGET,
        event = "account_added",
        account = %id,
        host = gitoodo_core::logging::host_of(&url),
        forge = kind.log_name(),
        "account added from the command line"
    );
    line(&format!("account {id} added: {} on {url}", checked.login));
    for note in notes {
        line(&note);
    }
    report_scopes(&checked.missing);
    line(&format!(
        "next: `gitoodo repo list {id}`, then `gitoodo repo activate {id} <owner/repo> --backlog …`"
    ));
    Ok(())
}

async fn replace(reference: &str, keep: Option<Keep>) -> Result<(), String> {
    let dir = config_dir()?;
    let settings = load_settings(&dir).map_err(|e| e.to_string())?.settings;
    let account = find(&settings, reference)?.clone();
    let store = ServiceEnvStore::new(KeyringStore::new());
    let keep = match keep {
        Some(keep) => Some(keep),
        // A token kept as a credential stays one.
        None if gitoodo_core::service_credentials::present(&account.id) => Some(Keep::Credential),
        None => None,
    };
    let keep = choose(keep, &store)?;
    let token = read_token()?;
    let checked = check(account.kind, &account.base_url, &token).await?;
    if !checked.login.eq_ignore_ascii_case(&account.login) {
        return Err(format!(
            "the token belongs to {}, the account to {}; nothing changed",
            checked.login, account.login
        ));
    }
    for note in keep_token(keep, &store, &account.id, &token, store_credential)? {
        line(&note);
    }
    tracing::info!(
        target: gitoodo_core::logging::AUDIT_TARGET,
        event = "token_replaced",
        account = %account.id,
        "token replaced from the command line"
    );
    line(&format!("token of account {} replaced", account.id));
    report_scopes(&checked.missing);
    poll_now().await;
    Ok(())
}

fn forget_token(
    keep: Keep,
    store: &ServiceEnvStore<impl SecretStore>,
    account_id: &str,
) -> Result<Vec<String>, String> {
    match keep {
        Keep::Keyring => store
            .delete(account_id)
            .map(|()| vec!["token removed from the system keyring".to_owned()])
            .map_err(|e| e.to_string()),
        Keep::Credential => gitoodo_core::service_credentials::forget(account_id),
    }
}

fn list() -> Result<(), String> {
    let dir = config_dir()?;
    let settings = load_settings(&dir).map_err(|e| e.to_string())?.settings;
    if settings.accounts.is_empty() {
        line("no accounts; add one with `gitoodo account add --forge … --url … --token-stdin`");
        return Ok(());
    }
    for account in &settings.accounts {
        let kept = if gitoodo_core::service_credentials::present(&account.id) {
            "systemd credential"
        } else {
            "keyring or service environment"
        };
        line(&format!(
            "{}  {} on {} ({}, {}; token: {kept})",
            account.id,
            account.login,
            account.base_url,
            account.label,
            match account.kind {
                ForgeKind::Gitea => "forgejo/gitea",
                ForgeKind::GitHub => "github",
                ForgeKind::GitLab => "gitlab",
            }
        ));
    }
    Ok(())
}

fn remove(reference: &str) -> Result<(), String> {
    let dir = config_dir()?;
    let settings = load_settings(&dir).map_err(|e| e.to_string())?.settings;
    let id = find(&settings, reference)?.id.clone();
    let store = ServiceEnvStore::new(KeyringStore::new());
    let mut notes = gitoodo_core::service_credentials::forget(&id)?;
    if store.keyring_usable() {
        notes.extend(forget_token(Keep::Keyring, &store, &id)?);
    }
    let mut settings = load_settings(&dir).map_err(|e| e.to_string())?.settings;
    settings.accounts.retain(|a| a.id != id);
    settings.disabled_repos.retain(|r| r.account_id != id);
    settings.status_mapping.remove(&id);
    save_settings(&dir, &settings).map_err(|e| e.to_string())?;
    tracing::info!(
        target: gitoodo_core::logging::AUDIT_TARGET,
        event = "account_removed",
        account = %id,
        "account removed from the command line"
    );
    line(&format!("account {id} removed"));
    for note in notes {
        line(&note);
    }
    Ok(())
}

/// Asks a running classifier to poll now, so a new token or repository counts at once. Silent
/// when none answers.
pub(crate) async fn poll_now() {
    use gitoodo_core::service_rpc::{self as client, Request};
    if let Ok(socket) = gitoodo_core::paths::socket_path() {
        let _ = client::request_at(&socket, &Request::Poll).await;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_worker_session_is_refused() {
        assert!(super::refuse_in_worker(Some("acc/o/r#1")).is_err());
        assert!(super::refuse_in_worker(Some("")).is_ok());
        assert!(super::refuse_in_worker(None).is_ok());
    }

    use super::*;

    #[test]
    fn keeping_a_credential_removes_the_keyring_token_and_reports_it() {
        use gitoodo_core::secrets::{KeyringProbe, KeyringStatus, MemoryStore, ServiceSources};

        struct NoServiceSources;
        impl ServiceSources for NoServiceSources {
            fn env(&self, _: &str) -> Option<String> {
                None
            }
            fn has_env_tokens(&self) -> bool {
                false
            }
            fn has_credentials_dir(&self) -> bool {
                false
            }
            fn credential(&self, _: &str) -> Option<String> {
                None
            }
        }

        struct UnlockedKeyring;
        impl KeyringProbe for UnlockedKeyring {
            fn status(&self) -> KeyringStatus {
                KeyringStatus::Unlocked
            }
        }

        let store =
            ServiceEnvStore::with_parts(MemoryStore::new(), NoServiceSources, UnlockedKeyring);
        let account_id = "acc-1";
        store.set(account_id, &Token::new("old token")).unwrap();
        let notes = keep_token(
            Keep::Credential,
            &store,
            account_id,
            "new token",
            |id, token| {
                assert_eq!(id, account_id);
                assert_eq!(token, "new token");
                assert!(store.get(account_id).unwrap().is_some());
                Ok(vec!["credential saved".to_owned()])
            },
        )
        .unwrap();

        assert_eq!(
            (store.get(account_id).unwrap().is_none(), notes),
            (
                true,
                vec![
                    "credential saved".to_owned(),
                    "token removed from the system keyring".to_owned()
                ]
            )
        );
    }

    #[test]
    fn add_takes_the_token_from_stdin_only() {
        let parsed = parse(&[
            "add",
            "--forge",
            "forgejo",
            "--url",
            "https://git.example",
            "--token-stdin",
        ])
        .unwrap();
        assert_eq!(
            parsed,
            AccountCommand::Add {
                kind: ForgeKind::Gitea,
                url: "https://git.example".into(),
                label: None,
                id: None,
                keep: None,
            }
        );
        assert!(parse(&["add", "--forge", "github", "--url", "x"]).is_err());
        let refused = parse(&["add", "--forge", "github", "--url", "x", "--token", "t"]);
        assert!(refused.unwrap_err().contains("--token-stdin"));
        assert!(parse(&["add", "--forge", "svn", "--url", "x", "--token-stdin"]).is_err());
    }

    #[test]
    fn token_list_and_remove_name_one_account() {
        assert_eq!(
            parse(&["token", "nas", "--token-stdin", "--store", "credential"]).unwrap(),
            AccountCommand::Token {
                account: "nas".into(),
                keep: Some(Keep::Credential),
            }
        );
        assert_eq!(parse(&["list"]).unwrap(), AccountCommand::List);
        assert_eq!(
            parse(&["remove", "nas"]).unwrap(),
            AccountCommand::Remove {
                account: "nas".into()
            }
        );
        assert!(parse(&["remove"]).is_err());
        assert!(parse(&["token", "nas"]).is_err());
    }

    fn account(id: &str, label: &str, login: &str) -> AccountConfig {
        AccountConfig {
            id: id.into(),
            kind: ForgeKind::Gitea,
            label: label.into(),
            base_url: "https://git.example".into(),
            login: login.into(),
        }
    }

    #[test]
    fn an_account_is_found_by_id_label_or_login() {
        let settings = Settings {
            accounts: vec![
                account("acc-1", "NAS", "silvio"),
                account("acc-2", "Work", "worker"),
                account("acc-3", "Other", "worker"),
            ],
            ..Settings::default()
        };
        assert_eq!(find(&settings, "acc-2").unwrap().id, "acc-2");
        assert_eq!(find(&settings, "nas").unwrap().id, "acc-1");
        assert_eq!(find(&settings, "silvio").unwrap().id, "acc-1");
        assert!(find(&settings, "worker").unwrap_err().contains("several"));
        assert!(find(&settings, "none").is_err());
    }

    #[test]
    fn ids_stay_unique_down_to_their_token_names() {
        let settings = Settings {
            accounts: vec![account("gitea-nas.1", "NAS", "silvio")],
            ..Settings::default()
        };
        assert!(taken(&settings, "gitea-nas.1"));
        assert!(taken(&settings, "gitea_nas-1"));
        assert!(!taken(&settings, "nas"));
        assert!(check_id("nas.1").is_ok());
        assert!(check_id("a b").is_err());
        assert!(check_id("").is_err());
        assert!(new_id(&settings).starts_with("acc-"));
    }
}
