//! Who the orchestrator acts as, per forge host (#764). The choice lives in `orchestration.json`
//! (`orchestrator_accounts`); the resolution and the forge check live in the core
//! (`gitoodo_core::orchestration::acting`, `gitoodo_core::forge::rights::check_worker`). A new
//! worker account is added through the normal `add_account` flow, so its token only ever goes to
//! the system store.

use crate::accounts::{Accounts, map_forge};
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::{CONFIG_WRITE, orchestration};
use crate::sync::SyncHub;
use gitoodo_core::forge::rights::{self, WorkerCheck};
use gitoodo_core::model::ForgeKind;
use gitoodo_core::orchestration::acting::{host_key, write_account};
use gitoodo_core::orchestration::config::Config;
use gitoodo_core::store::AccountConfig;
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

/// An account as the worker-account views show it (no token).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccountRef {
    pub id: String,
    pub label: String,
    pub login: String,
}

impl From<&AccountConfig> for AccountRef {
    fn from(a: &AccountConfig) -> Self {
        Self {
            id: a.id.clone(),
            label: a.label.clone(),
            login: a.login.clone(),
        }
    }
}

/// One forge host the user works with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkerHost {
    /// Key of the host (`https://codeberg.org`).
    pub host: String,
    /// The origin as entered for the user's account (deep links start here).
    pub base_url: String,
    pub kind: ForgeKind,
    /// The user's own accounts on this host (the repos were added under them).
    pub people: Vec<AccountRef>,
    /// The activated repositories on this host, full names.
    pub repos: Vec<String>,
    /// The account the orchestrator writes with now.
    pub acting: AccountRef,
    /// It writes with the user's own account (no separate worker account chosen).
    pub personal: bool,
    /// Accounts on this host that could be chosen (same forge kind and origin).
    pub candidates: Vec<AccountRef>,
}

/// Every host in use plus whether the one-time recommendation is due.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorkerOverview {
    pub hosts: Vec<WorkerHost>,
    /// Existing install with activated repos that still acts as the person: show the one-time
    /// hint recommending a separate worker account.
    pub hint: bool,
}

/// The hosts of the user's own accounts: those with activated repos, else all of them.
pub(crate) fn overview(config: &Config, accounts: &[AccountConfig]) -> WorkerOverview {
    let people: Vec<&AccountConfig> = accounts
        .iter()
        .filter(|a| !config.worker_only(&a.id))
        .collect();
    let with_repos: Vec<&AccountConfig> = people
        .iter()
        .copied()
        .filter(|a| config.repos.iter().any(|r| r.account_id == a.id))
        .collect();
    let in_use = if with_repos.is_empty() {
        people
    } else {
        with_repos
    };
    let mut hosts: Vec<WorkerHost> = Vec::new();
    for account in in_use {
        let key = host_key(&account.base_url);
        let repos = config
            .repos
            .iter()
            .filter(|r| r.account_id == account.id)
            .map(|r| r.full_name.clone());
        if let Some(host) = hosts
            .iter_mut()
            .find(|h| h.host == key && h.kind == account.kind)
        {
            host.people.push(account.into());
            host.repos.extend(repos);
            continue;
        }
        let acting = write_account(config, accounts, &account.id).unwrap_or(account);
        hosts.push(WorkerHost {
            host: key.clone(),
            base_url: account.base_url.clone(),
            kind: account.kind,
            people: vec![account.into()],
            repos: repos.collect(),
            acting: acting.into(),
            personal: acting.id == account.id,
            candidates: accounts
                .iter()
                .filter(|a| a.kind == account.kind && host_key(&a.base_url) == key)
                .map(AccountRef::from)
                .collect(),
        });
    }
    let hint = !config.orchestrator_hint_done
        && !config.repos.is_empty()
        && hosts.iter().any(|h| h.personal);
    WorkerOverview { hosts, hint }
}

/// The worker accounts per forge host in use.
#[tauri::command]
pub fn worker_accounts(state: State<'_, AppState>) -> Result<WorkerOverview, CmdError> {
    let config = orchestration(&state)?;
    Ok(overview(&config, &state.snapshot().accounts))
}

/// Chooses who the orchestrator acts as on the forge host `host`: `account` (an account on that
/// host), or `None` for the user's own account. Also ends the one-time hint. A pure worker
/// account stops being synced as a source of repos.
#[tauri::command]
pub fn set_worker_account(
    app: AppHandle,
    state: State<'_, AppState>,
    host: String,
    account: Option<String>,
) -> Result<WorkerOverview, CmdError> {
    choose_worker(&app, &state, &host, account.as_deref())
}

/// [`set_worker_account`] for callers in Rust (the automatic setup registers its account here).
pub(crate) fn choose_worker(
    app: &AppHandle,
    state: &AppState,
    host: &str,
    account: Option<&str>,
) -> Result<WorkerOverview, CmdError> {
    let accounts = state.snapshot().accounts;
    let chosen = match account {
        Some(id) => Some(
            accounts
                .iter()
                .find(|a| a.id == id && host_key(&a.base_url) == host_key(host))
                .ok_or(CmdError::UnknownAccount)?,
        ),
        None => None,
    };
    let config = {
        let _guard = CONFIG_WRITE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut config = orchestration(state)?;
        config.set_orchestrator_account(host, chosen, &accounts);
        config.save(state.dir()).map_err(CmdError::Store)?;
        config
    };
    tracing::info!(
        event = "worker_account_set",
        host = gitoodo_core::logging::host_of(host),
        separate = chosen.is_some_and(|c| !config.repos.iter().any(|r| r.account_id == c.id)),
        "orchestrator account chosen"
    );
    let hub = app.state::<SyncHub>();
    for a in accounts.iter().filter(|a| config.worker_only(&a.id)) {
        hub.forget(app, &a.id);
    }
    Ok(overview(&config, &accounts))
}

/// The other login a git credential store of this machine holds for the forge host `host` (the
/// keychain entry git uses there), when the host has an orchestrator account with another login:
/// the sessions Gitoodo starts push as the orchestrator account (`gitoodo_core::session_git`),
/// while the person's own terminal still uses that stored login. Only the login, never a secret;
/// the store is read without a prompt and never changed.
#[tauri::command]
pub async fn worker_stored_git_login(
    state: State<'_, AppState>,
    host: String,
) -> Result<Option<String>, CmdError> {
    let config = orchestration(&state)?;
    let accounts = state.snapshot().accounts;
    let Some((origin, login)) = gitoodo_core::session_git::routes(&config, &accounts)
        .into_iter()
        .find(|r| host_key(&r.account.base_url) == host_key(&host))
        .map(|r| (r.origin, r.account.login.clone()))
    else {
        return Ok(None);
    };
    Ok(gitoodo_core::session_git::other_stored_login(&origin, &login).await)
}

/// Ends the one-time hint without changing anything.
#[tauri::command]
pub fn dismiss_worker_hint(state: State<'_, AppState>) -> Result<(), CmdError> {
    let _guard = CONFIG_WRITE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut config = orchestration(&state)?;
    config.orchestrator_hint_done = true;
    config.save(state.dir()).map_err(CmdError::Store)
}

/// The user's own accounts on the host of `worker` (same forge kind), without `worker` itself.
pub(crate) fn host_people(
    state: &AppState,
    kind: ForgeKind,
    base_url: &str,
    except: Option<&str>,
) -> Result<Vec<AccountConfig>, CmdError> {
    let key = host_key(base_url);
    let config = orchestration(state)?;
    Ok(state
        .snapshot()
        .accounts
        .into_iter()
        .filter(|a| {
            Some(a.id.as_str()) != except
                && a.kind == kind
                && host_key(&a.base_url) == key
                && !config.worker_only(&a.id)
        })
        .collect())
}

/// The repositories a worker account on the host of `people` must reach, each with the own
/// account it belongs to: the activated ones, else (during the onboarding, before anything is
/// activated) the ones the user picked to read.
pub(crate) async fn host_repos(
    accounts: &Accounts,
    state: &AppState,
    people: &[AccountConfig],
) -> Result<Vec<(String, String)>, CmdError> {
    let config = orchestration(state)?;
    let mut repos: Vec<(String, String)> = config
        .repos
        .iter()
        .filter(|r| people.iter().any(|a| a.id == r.account_id))
        .map(|r| (r.account_id.clone(), r.full_name.clone()))
        .collect();
    if repos.is_empty() {
        let disabled = state.snapshot().disabled_repos;
        for person in people {
            let adapter = adapter_of(accounts, state, &person.id)?;
            for repo in adapter.list_repos().await.map_err(map_forge)? {
                let off = disabled
                    .iter()
                    .any(|d| d.account_id == person.id && d.full_name == repo.full_name);
                if !off && !repos.iter().any(|(_, name)| *name == repo.full_name) {
                    repos.push((person.id.clone(), repo.full_name));
                }
            }
        }
    }
    Ok(repos)
}

/// Checks the stored token of `account` as worker account: its login, missing scopes and write
/// access to every activated repo on its host.
#[tauri::command]
pub async fn check_worker_account(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
) -> Result<WorkerCheck, CmdError> {
    let worker = state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .ok_or(CmdError::UnknownAccount)?;
    let people = host_people(&state, worker.kind, &worker.base_url, Some(&worker.id))?;
    let repos: Vec<String> = host_repos(&accounts, &state, &people)
        .await?
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    let adapter = adapter_of(&accounts, &state, &account)?;
    rights::check_worker(adapter.as_ref(), worker.kind, &repos)
        .await
        .map_err(map_forge)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: &str, base: &str, login: &str) -> AccountConfig {
        AccountConfig {
            id: id.into(),
            kind: ForgeKind::Gitea,
            label: login.into(),
            base_url: base.into(),
            login: login.into(),
        }
    }

    fn with_repo(account: &str) -> Config {
        let mut config = Config::default();
        config.repos.push(
            serde_json::from_value(serde_json::json!({"account_id": account, "full_name": "o/r"}))
                .unwrap(),
        );
        config
    }

    #[test]
    fn hosts_show_who_acts_and_the_hint_until_a_choice() {
        let accounts = [
            account("me", "https://code.example", "alice"),
            account("bot", "https://code.example", "alice-bot"),
        ];
        let mut config = with_repo("me");
        let view = overview(&config, &accounts);
        assert!(view.hint);
        assert_eq!(view.hosts.len(), 2 - 1);
        assert!(view.hosts[0].personal);
        assert_eq!(view.hosts[0].acting.login, "alice");
        assert_eq!(view.hosts[0].repos, ["o/r"]);
        assert_eq!(view.hosts[0].candidates.len(), 2);

        config.set_orchestrator_account("https://code.example", Some(&accounts[1]), &accounts);
        let view = overview(&config, &accounts);
        assert!(!view.hint);
        assert!(!view.hosts[0].personal);
        assert_eq!(view.hosts[0].acting.login, "alice-bot");
        // The worker account is no host of its own and no person.
        assert_eq!(view.hosts[0].people.len(), 1);
    }

    #[test]
    fn a_fresh_install_without_repos_gets_no_hint() {
        let accounts = [account("me", "https://code.example", "alice")];
        let view = overview(&Config::default(), &accounts);
        assert!(!view.hint);
        assert_eq!(view.hosts.len(), 1);
    }
}
