//! `gitoodo host runner <name> plan|install|status|remove`: a remote machine as CI runner of a
//! repository or its owner (`gitoodo_core::ci_runner`). `plan` and `install` without `--yes`
//! only show the preview; nothing is installed without `--yes`.

use gitoodo_core::ci_runner::{self, CiRunnerError, Forge};
use gitoodo_core::forge::runner_api::{RunnerApi, RunnerScope};
use gitoodo_core::orchestration::config::{Config, HostConfig};
use gitoodo_core::satellite_host::Tools;
use gitoodo_core::secrets::{KeyringStore, SecretStore, ServiceEnvStore};
use gitoodo_core::store::settings::{AccountConfig, load_settings};

const USAGE: &str = "usage: gitoodo host runner <name> plan|install|status|remove [--repo <owner/name>] [--owner [<owner>]] [--account <id>] [--yes]";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Plan,
    Install,
    Status,
    Remove,
}

#[derive(Debug, PartialEq, Eq)]
pub struct RunnerCommand {
    pub host: String,
    pub action: Action,
    /// `--repo owner/name`.
    pub repo: Option<String>,
    /// `--owner` (`Some("")`: the owner of `--repo`).
    pub owner: Option<String>,
    pub account: Option<String>,
    pub yes: bool,
}

/// Parses the words after `host runner`.
///
/// # Errors
/// Unknown action or option, or a missing value.
pub fn parse(words: &[&str]) -> Result<RunnerCommand, String> {
    let [host, action, rest @ ..] = words else {
        return Err(USAGE.into());
    };
    let action = match *action {
        "plan" => Action::Plan,
        "install" => Action::Install,
        "status" => Action::Status,
        "remove" => Action::Remove,
        _ => return Err(USAGE.into()),
    };
    let mut command = RunnerCommand {
        host: (*host).to_owned(),
        action,
        repo: None,
        owner: None,
        account: None,
        yes: false,
    };
    let mut i = 0;
    while i < rest.len() {
        let next = rest.get(i + 1).filter(|w| !w.starts_with("--"));
        match rest[i] {
            "--repo" => {
                let value = next.ok_or_else(|| USAGE.to_owned())?;
                if !value.contains('/') {
                    return Err("--repo takes owner/name".into());
                }
                command.repo = Some((*value).to_owned());
                i += 1;
            }
            "--owner" => {
                command.owner = Some(next.map_or_else(String::new, |v| (*v).to_owned()));
                if next.is_some() {
                    i += 1;
                }
            }
            "--account" => {
                command.account = Some((*next.ok_or_else(|| USAGE.to_owned())?).to_owned());
                i += 1;
            }
            "--yes" => command.yes = true,
            _ => return Err(USAGE.into()),
        }
        i += 1;
    }
    Ok(command)
}

/// The scope the options name (pure).
///
/// # Errors
/// Neither `--repo` nor `--owner <owner>`.
pub fn scope_of(command: &RunnerCommand) -> Result<RunnerScope, String> {
    match (&command.repo, &command.owner) {
        (_, Some(owner)) if !owner.is_empty() => Ok(RunnerScope::Owner {
            owner: owner.clone(),
        }),
        (Some(repo), Some(_)) => Ok(RunnerScope::Owner {
            owner: repo.rsplit_once('/').map_or("", |(o, _)| o).to_owned(),
        }),
        (Some(repo), None) => Ok(RunnerScope::Repo {
            full_name: repo.clone(),
        }),
        (None, _) => Err(
            "name the repository with --repo <owner/name> (and --owner for its whole owner)".into(),
        ),
    }
}

fn message(err: CiRunnerError) -> String {
    err.message
}

fn account<'a>(
    config: &Config,
    accounts: &'a [AccountConfig],
    command: &RunnerCommand,
    configured: Option<&str>,
) -> Result<&'a AccountConfig, String> {
    let given = command.account.as_deref().or(configured);
    crate::version_cmd::account_of(
        config,
        accounts,
        command.repo.as_deref().unwrap_or_default(),
        given,
    )
}

fn api_of(account: &AccountConfig) -> Result<RunnerApi, String> {
    let store = ServiceEnvStore::new(KeyringStore::new());
    let token = store
        .get(&account.id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("no token for account {}", account.id))?;
    RunnerApi::new(account.kind, &account.base_url, token.expose()).map_err(|e| e.to_string())
}

fn host_of<'a>(config: &'a Config, name: &str) -> Result<&'a HostConfig, String> {
    config
        .hosts
        .iter()
        .find(|h| h.name == name)
        .ok_or_else(|| format!("unknown host {name}"))
}

/// Keeps `runner` as the machine's CI runner in a freshly loaded configuration.
fn save(
    dir: &std::path::Path,
    name: &str,
    runner: Option<ci_runner::CiRunnerConfig>,
) -> Result<(), String> {
    let mut config = Config::load(dir)?;
    let host = config
        .hosts
        .iter_mut()
        .find(|h| h.name == name)
        .ok_or_else(|| format!("unknown host {name}"))?;
    host.ci_runner = runner;
    config.save(dir)
}

pub async fn run(command: &RunnerCommand) -> Result<(), String> {
    let dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let config = Config::load(&dir)?;
    let settings = load_settings(&dir).map_err(|e| e.to_string())?.settings;
    let host = host_of(&config, &command.host)?.clone();
    let tools = Tools::from_env();
    let configured = host.ci_runner.as_ref().map(|c| c.account.clone());
    match command.action {
        Action::Plan | Action::Install => {
            let scope = scope_of(command)?;
            let account = account(&config, &settings.accounts, command, None)?;
            let api = api_of(account)?;
            let forge = Forge {
                account: &account.id,
                kind: account.kind,
                base_url: &account.base_url,
                api: &api,
            };
            let (plan, _) = ci_runner::plan(&tools, &host, &forge, &scope)
                .await
                .map_err(message)?;
            crate::out(&ci_runner::preview_text(&plan));
            if let Some(err) = ci_runner::conflict(host.ci_runner.as_ref(), &plan) {
                return Err(err.message);
            }
            if command.action == Action::Plan || !command.yes {
                let named = match &scope {
                    RunnerScope::Repo { full_name } => format!("--repo {full_name}"),
                    RunnerScope::Owner { owner } => format!("--owner {owner}"),
                };
                crate::out(&format!(
                    "Nothing was installed. To install: gitoodo host runner {} install {named} --account {} --yes",
                    host.name, account.id
                ));
                return if command.action == Action::Install {
                    Err("not confirmed: add --yes to install".into())
                } else {
                    Ok(())
                };
            }
            let done = ci_runner::install(&tools, &host, &forge, &scope, &plan.sha256)
                .await
                .map_err(message)?;
            save(&dir, &host.name, Some(done.config.clone()))?;
            crate::out(&format!(
                "{} {} {} on {} for {} (labels {}).",
                done.config.runner.program(),
                done.config.version,
                if done.registered {
                    "installed and registered"
                } else {
                    "installed; it kept its registration"
                },
                host.name,
                done.config.scope.name(),
                done.config.labels.join(", ")
            ));
            if done.linger == Some(false) {
                crate::out(
                    "Lingering is off: the runner runs only while the user is signed in on the machine (an administrator can run `loginctl enable-linger <user>` there).",
                );
            }
            Ok(())
        }
        Action::Status => {
            let Some(runner) = &host.ci_runner else {
                crate::out(&format!("{} is not set up as a CI runner", host.name));
                return Ok(());
            };
            let account = account(&config, &settings.accounts, command, configured.as_deref());
            let api = account
                .ok()
                .and_then(|a| api_of(a).ok().map(|api| (a, api)));
            let base = api
                .as_ref()
                .map_or_else(String::new, |(a, _)| a.base_url.clone());
            let status = ci_runner::status(&tools, &host, &base, api.as_ref().map(|(_, api)| api))
                .await
                .map_err(message)?;
            crate::out(&format!(
                "{} {} for {} as {} (labels {})\nfolder:     {}\ninstalled:  {}\nregistered: {}\nservice:    {}{}\nforge:      {}",
                status.program,
                runner.version,
                runner.scope.name(),
                runner.name,
                runner.labels.join(", "),
                status.install_dir,
                if status.version.is_empty() {
                    "no"
                } else {
                    &status.version
                },
                if status.registered { "yes" } else { "no" },
                status.service,
                match status.linger {
                    Some(true) => ", runs from boot",
                    Some(false) => ", runs only while the user is signed in",
                    None => "",
                },
                match status.online {
                    Some(true) => "online",
                    Some(false) => "offline",
                    None => "not asked",
                }
            ));
            Ok(())
        }
        Action::Remove => {
            if host.ci_runner.is_none() {
                crate::out(&format!("{} is not set up as a CI runner", host.name));
                return Ok(());
            }
            let account = account(&config, &settings.accounts, command, configured.as_deref())?;
            let api = api_of(account)?;
            let forge = Forge {
                account: &account.id,
                kind: account.kind,
                base_url: &account.base_url,
                api: &api,
            };
            ci_runner::remove(&tools, &host, &forge)
                .await
                .map_err(message)?;
            save(&dir, &host.name, None)?;
            crate::out(&format!(
                "The CI runner on {} is removed: service stopped, files deleted, unregistered at the forge.",
                host.name
            ));
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_parsed() {
        let c = parse(&["lab", "install", "--repo", "team/app", "--yes"]).unwrap();
        assert_eq!(c.action, Action::Install);
        assert!(c.yes);
        assert_eq!(
            scope_of(&c),
            Ok(RunnerScope::Repo {
                full_name: "team/app".into()
            })
        );
        let c = parse(&["lab", "plan", "--repo", "team/app", "--owner"]).unwrap();
        assert!(!c.yes);
        assert_eq!(
            scope_of(&c),
            Ok(RunnerScope::Owner {
                owner: "team".into()
            })
        );
        let c = parse(&["lab", "plan", "--owner", "crew", "--account", "a1"]).unwrap();
        assert_eq!(c.account.as_deref(), Some("a1"));
        assert_eq!(
            scope_of(&c),
            Ok(RunnerScope::Owner {
                owner: "crew".into()
            })
        );
        assert!(scope_of(&parse(&["lab", "plan"]).unwrap()).is_err());
        assert!(parse(&["lab", "plan", "--repo", "noslash"]).is_err());
        assert!(parse(&["lab", "start"]).is_err());
        assert!(parse(&["lab"]).is_err());
        assert!(parse(&["lab", "plan", "--force"]).is_err());
        assert_eq!(parse(&["lab", "remove"]).unwrap().action, Action::Remove);
    }
}
