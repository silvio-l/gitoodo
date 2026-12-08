//! `gitoodo release-version --repo <owner/name> [--account <id>] [--json] [--check]` (#1142):
//! the suggested next version of a repository, or with `--check` only the problems of its stored
//! version config. Read only; the repository's own script runs in the local checkout, never in a
//! worktree, and without a token.

use gitoodo_core::orchestration::config::Config;
use gitoodo_core::orchestration::version::{self, ScriptPlace, VersionError};
use gitoodo_core::secrets::{KeyringStore, ServiceEnvStore};
use gitoodo_core::store::settings::{AccountConfig, load_settings};
use std::io::Write as _;
use std::process::ExitCode;

#[derive(Debug, PartialEq, Eq)]
pub struct VersionArgs {
    pub repo: String,
    pub account: Option<String>,
    pub json: bool,
    pub check: bool,
}

/// # Errors
/// A missing `--repo`, a flag without its value or an unknown option.
pub fn parse(flags: &[&str]) -> Result<VersionArgs, String> {
    let (mut repo, mut account, mut json, mut check) = (None, None, false, false);
    let mut flags = flags.iter();
    while let Some(flag) = flags.next() {
        match *flag {
            "--json" => json = true,
            "--check" => check = true,
            "--repo" => repo = Some(flags.next().ok_or("--repo needs owner/name")?.to_string()),
            "--account" => {
                account = Some(flags.next().ok_or("--account needs an id")?.to_string());
            }
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(VersionArgs {
        repo: repo.ok_or("release-version needs --repo owner/name")?,
        account,
        json,
        check,
    })
}

fn out(text: &str) {
    let _ = writeln!(std::io::stdout(), "{text}");
}

fn err(text: &str) {
    let _ = writeln!(std::io::stderr(), "{text}");
}

fn json(rendered: serde_json::Result<String>) {
    match rendered {
        Ok(text) => out(&text),
        Err(e) => err(&e.to_string()),
    }
}

/// The account of `repo`: the given one, else the one the repo was added under, else the only
/// account.
pub(crate) fn account_of<'a>(
    config: &Config,
    accounts: &'a [AccountConfig],
    repo: &str,
    given: Option<&str>,
) -> Result<&'a AccountConfig, String> {
    let id = match given {
        Some(id) => id.to_owned(),
        None => {
            let mut added = config.repos.iter().filter(|r| r.full_name == repo);
            match (added.next(), added.next(), accounts) {
                (Some(r), None, _) => r.account_id.clone(),
                (None, _, [only]) => only.id.clone(),
                _ => {
                    return Err(format!(
                        "several accounts fit {repo}; name one with --account"
                    ));
                }
            }
        }
    };
    accounts
        .iter()
        .find(|a| a.id == id)
        .ok_or_else(|| format!("unknown account {id}"))
}

pub async fn run(args: VersionArgs) -> ExitCode {
    match suggest(&args).await {
        Ok(code) => code,
        Err(e) => {
            let account = args.account.as_deref().unwrap_or("<id>");
            let e = crate::work::keychain_hint(&e, account, "Settings › Repos").unwrap_or(e);
            err(&e);
            ExitCode::FAILURE
        }
    }
}

async fn suggest(args: &VersionArgs) -> Result<ExitCode, String> {
    let dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let config = Config::load(&dir)?;
    let settings = load_settings(&dir).map_err(|e| e.to_string())?.settings;
    let account = account_of(
        &config,
        &settings.accounts,
        &args.repo,
        args.account.as_deref(),
    )?;
    let logic = config.version_config(&account.id, &args.repo);
    if args.check {
        let problems = version::validate(&logic);
        if args.json {
            json(serde_json::to_string_pretty(&problems));
        } else if problems.is_empty() {
            out(&format!("version config of {} is valid", args.repo));
        }
        for p in problems.iter().filter(|_| !args.json) {
            err(&format!("{}: {}", p.field, p.message));
        }
        return Ok(if problems.is_empty() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        });
    }
    let home = gitoodo_core::agent::detect::home_dir().ok_or("no home folder")?;
    let place = match version::script_checkout(
        &config,
        &home,
        &account.id,
        &account.base_url,
        &args.repo,
    ) {
        Ok(path) => ScriptPlace::Checkout(path),
        Err(reason) => ScriptPlace::Not(reason),
    };
    let store = ServiceEnvStore::new(KeyringStore::new());
    let adapter = crate::work::adapter_of(&store, account, "release version")?;
    let today = time::OffsetDateTime::now_utc().date();
    match version::suggest(
        adapter.as_ref(),
        &config.profile,
        &logic,
        &args.repo,
        &place,
        today,
    )
    .await
    {
        Ok(suggestion) => {
            if args.json {
                json(serde_json::to_string_pretty(&suggestion));
            } else {
                out(&version::render(&suggestion));
            }
            Ok(ExitCode::SUCCESS)
        }
        Err(VersionError::Failed(failure)) => {
            if args.json {
                json(serde_json::to_string_pretty(&failure));
            } else {
                err(&failure.to_string());
                if let version::VersionFailure::Script { stdout, stderr, .. } = &failure {
                    for (name, text) in [("stdout", stdout), ("stderr", stderr)] {
                        if !text.is_empty() {
                            err(&format!("{name}:\n{text}"));
                        }
                    }
                }
            }
            Ok(ExitCode::FAILURE)
        }
        Err(VersionError::Forge(e)) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: &str) -> AccountConfig {
        AccountConfig {
            id: id.into(),
            kind: gitoodo_core::model::ForgeKind::Gitea,
            label: id.into(),
            base_url: "https://forge.example".into(),
            login: "me".into(),
        }
    }

    #[test]
    fn flags_parse() {
        assert_eq!(
            parse(&["--repo", "o/r", "--json", "--account", "a1"]),
            Ok(VersionArgs {
                repo: "o/r".into(),
                account: Some("a1".into()),
                json: true,
                check: false,
            })
        );
        assert!(parse(&["--repo", "o/r", "--check"]).unwrap().check);
        assert!(parse(&[]).is_err());
        assert!(parse(&["--repo"]).is_err());
        assert!(parse(&["--repo", "o/r", "--account"]).is_err());
        assert!(parse(&["--repo", "o/r", "--all"]).is_err());
    }

    #[test]
    fn the_account_comes_from_the_repo_or_the_only_one() {
        let accounts = [account("a1"), account("a2")];
        let mut config = Config::default();
        assert!(account_of(&config, &accounts, "o/r", None).is_err());
        assert_eq!(
            account_of(&config, &accounts, "o/r", Some("a2"))
                .unwrap()
                .id,
            "a2"
        );
        assert!(account_of(&config, &accounts, "o/r", Some("zz")).is_err());
        assert_eq!(
            account_of(&config, &accounts[..1], "o/r", None).unwrap().id,
            "a1"
        );
        config
            .repos
            .push(gitoodo_core::orchestration::config::RepoConfig::observed(
                "a2", "o/r",
            ));
        assert_eq!(
            account_of(&config, &accounts, "o/r", None).unwrap().id,
            "a2"
        );
    }
}
