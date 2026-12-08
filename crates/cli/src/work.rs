//! Thin CLI/RPC boundary. All forge I/O and workflow rules remain in the Rust core.

use gitoodo_core::automations::prompt::SESSION_PREFIX;
use gitoodo_core::orchestration::{Target, Writer, config::Config};
use gitoodo_core::secrets::{KeyringStore, SecretStore, ServiceEnvStore};
use gitoodo_core::service_rpc::{Reply, Request};
use gitoodo_core::store::settings::{Settings, load_settings};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, LazyLock, Mutex};

pub(crate) fn done_enters_review(result: &str) -> bool {
    !matches!(
        result,
        "merged"
            | "closed: nothing to change"
            | "closed before branch update"
            | gitoodo_core::orchestration::blocked::MERGED_WAITING
    )
}

pub fn parse(words: &[&str]) -> Result<Request, String> {
    let mut options = BTreeMap::new();
    let mut index = 1;
    while index < words.len() {
        let flag = words[index];
        if flag == "--json" {
            index += 1;
            continue;
        }
        let allowed = if words[0] == "next" {
            &["--worker", "--host", "--repo", "--account", "--os"][..]
        } else {
            &["--worker", "--lease", "--result"][..]
        };
        if !allowed.contains(&flag) {
            return Err(format!("unknown option {flag}"));
        }
        let Some(value) = words
            .get(index + 1)
            .filter(|v| !v.starts_with("--") && !v.is_empty())
        else {
            return Err(format!("missing value for {flag}"));
        };
        if options.insert(flag, (*value).to_owned()).is_some() {
            return Err(format!("duplicate option {flag}"));
        }
        index += 2;
    }
    let worker = options.remove("--worker").ok_or("--worker is required")?;
    if words[0] == "next" {
        Ok(Request::Next {
            worker,
            host: options.remove("--host").ok_or("--host is required")?,
            repo: options.remove("--repo"),
            account_id: options.remove("--account"),
            os: options.remove("--os"),
            lacks: Vec::new(),
            cli: true,
        })
    } else {
        Ok(Request::Done {
            worker,
            lease: options.remove("--lease").ok_or("--lease is required")?,
            result: options.remove("--result").unwrap_or_default(),
            cli: true,
        })
    }
}

/// `gitoodo next` and `gitoodo done` inside an automation session (`GITOODO_ISSUE` is
/// `automation:<id>`): refused, an automation reports and never takes issues (#953).
fn session_refusal(issue_env: Option<&str>) -> Option<Reply> {
    issue_env
        .filter(|key| key.starts_with(SESSION_PREFIX))
        .map(|_| Reply::Rejected {
            code: "automation_session".into(),
            message: "this is an automation session: the autopilot works the queue, so an \
                      automation does not take or finish issues; report what you found instead"
                .into(),
        })
}

/// The refusal for `gitoodo next|done` from the command line in a repository whose autopilot is
/// on: the dispatcher works that queue, a second worker would take its leases (#953).
fn autopilot_refusal(command: &str, repos: &[&str]) -> Reply {
    Reply::Rejected {
        code: "autopilot_on".into(),
        message: format!(
            "the autopilot works the queue of {}; `gitoodo {command}` does not take or finish \
             its issues, the dispatcher does",
            repos.join(", ")
        ),
    }
}

pub async fn run(request: Request) -> ExitCode {
    let refused = session_refusal(gitoodo_core::work_key::read_env_key().as_deref());
    let reply = match refused {
        Some(reply) => reply,
        None => match crate::ask(&request).await {
            Ok(reply) => reply,
            Err(code) => return code,
        },
    };
    let failed = matches!(reply, Reply::Rejected { .. });
    match serde_json::to_string_pretty(&reply) {
        Ok(json) => crate::out(&json),
        Err(_) => {
            crate::err("cannot encode daemon reply");
            return ExitCode::FAILURE;
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

pub async fn answer(request: Request, config_dir: &Path, writer: &Writer) -> Reply {
    // Flag also carries Release and Requeue. Include target discovery reads in their priority.
    let interactive = matches!(request, Request::Flag { .. });
    let execution = execute(request, config_dir, writer);
    let result = if interactive {
        gitoodo_core::forge::host_gate::interactive(execution).await
    } else {
        execution.await
    };
    match result {
        Ok(reply) => reply,
        Err(message) => Reply::Rejected {
            code: "configuration_error".into(),
            message,
        },
    }
}

/// The reply to a flag request that was carried out or refused.
fn flagged<T>(done: Result<T, gitoodo_core::orchestration::Error>) -> Reply {
    done.map_or_else(
        |e| Reply::Rejected {
            code: e.code().into(),
            message: e.to_string(),
        },
        |_| Reply::Flagged,
    )
}

async fn execute(request: Request, config_dir: &Path, writer: &Writer) -> Result<Reply, String> {
    let config = load_config(config_dir).await?;
    let settings = load_settings(config_dir)
        .map_err(|e| e.to_string())?
        .settings;
    let mut enabled = config.clone();
    if let Request::Next {
        repo, account_id, ..
    } = &request
    {
        enabled.repos.retain(|r| {
            repo.as_ref().is_none_or(|n| n == &r.full_name)
                && account_id.as_ref().is_none_or(|id| id == &r.account_id)
        });
        if enabled.repos.is_empty() {
            return Err(
                "no enabled repository matches the request; configure orchestration.json".into(),
            );
        }
    }
    // From the command line, repositories with the autopilot on are the dispatcher's (#953).
    let cli = matches!(
        request,
        Request::Next { cli: true, .. } | Request::Done { cli: true, .. }
    );
    let autopilot: Vec<(String, String)> = enabled
        .repos
        .iter()
        .filter(|r| {
            r.state.dispatches()
                && !settings
                    .disabled_repos
                    .iter()
                    .any(|d| d.account_id == r.account_id && d.full_name == r.full_name)
        })
        .map(|r| (r.account_id.clone(), r.full_name.clone()))
        .collect();
    let names: Vec<&str> = autopilot.iter().map(|(_, name)| name.as_str()).collect();
    if cli {
        if matches!(request, Request::Next { .. }) && !names.is_empty() {
            return Ok(autopilot_refusal("next", &names));
        }
        enabled.repos.retain(|r| {
            !autopilot
                .iter()
                .any(|(account, name)| *account == r.account_id && *name == r.full_name)
        });
        if enabled.repos.is_empty() && !names.is_empty() {
            return Ok(autopilot_refusal("done", &names));
        }
    }
    let targets = targets(&enabled, &settings).await?;
    let result = match request {
        Request::Next {
            worker,
            host,
            os,
            lacks,
            ..
        } => writer
            .next_lacking(&targets, &config, (&worker, &host), os.as_deref(), &lacks)
            .await
            .map(|assignment| Reply::Assignment {
                assignment: assignment.map(Box::new),
            }),
        Request::Done {
            worker,
            lease,
            result,
            ..
        } => match writer
            .done(&targets, &config, &worker, &lease, &result)
            .await
        {
            // Not found outside the autopilot's repositories: it is the dispatcher's to finish.
            Err(gitoodo_core::orchestration::Error::StaleLease) if cli && !names.is_empty() => {
                return Ok(autopilot_refusal("done", &names));
            }
            done => done.map(|lease| Reply::Completed { lease }),
        },
        Request::Flag {
            repo,
            account_id,
            issue,
            flag,
        } => {
            let target = targets
                .iter()
                .find(|t| t.repo.full_name == repo && t.config.account_id == account_id)
                .ok_or_else(|| format!("repository {repo} is not configured"))?;
            return execute_flag(target, &config, writer, &repo, issue, flag).await;
        }
        _ => return Err("not a work request".into()),
    };
    Ok(result.unwrap_or_else(|e| Reply::Rejected {
        code: e.code().into(),
        message: e.to_string(),
    }))
}

async fn execute_flag(
    target: &Target,
    config: &Config,
    writer: &Writer,
    repo: &str,
    issue: u64,
    flag: gitoodo_core::service_rpc::Flag,
) -> Result<Reply, String> {
    use gitoodo_core::orchestration::recovery::Note;
    use gitoodo_core::service_rpc::Flag;
    if flag == Flag::Release {
        // Cleanup of a stopped worker: allowed in every state, even paused or off.
        return Ok(writer
            .release(target, config, issue)
            .await
            .map(|()| Reply::Flagged)
            .unwrap_or_else(|e| Reply::Rejected {
                code: e.code().into(),
                message: e.to_string(),
            }));
    }
    if !target.config.state.writes() {
        return Err(format!("repository {repo} is not writable"));
    }
    let reply = match flag {
        Flag::Requeue => flagged(writer.requeue(target, config, issue).await),
        Flag::Restore => flagged(writer.restore(target, config, issue, Note::Machine).await),
        Flag::Resolved => flagged(writer.restore(target, config, issue, Note::Resolved).await),
        Flag::Unstall => flagged(writer.unstall(target, config, issue).await),
        Flag::InReview => flagged(writer.in_review(target, config, issue).await),
        Flag::InProgress => flagged(writer.in_progress(target, config, issue).await),
        Flag::NeedsHuman | Flag::Stalled => writer
            .flag(target, config, issue, flag.label())
            .await
            .map(|()| Reply::Flagged)
            .unwrap_or_else(|e| Reply::Rejected {
                code: e.code().into(),
                message: e.to_string(),
            }),
        Flag::Release => unreachable!(),
    };
    Ok(reply)
}

/// What a terminal command does when the token of `account` cannot be read without a keychain
/// prompt (`error` is the read error's text): the error itself first (the app matches its prefix),
/// then why and three ways on: the same action in the app (`in_app`), allowing this binary once,
/// or the token in this command's environment. `None` for any other error.
pub(crate) fn keychain_hint(error: &str, account: &str, in_app: &str) -> Option<String> {
    keychain_hint_on(error, account, in_app, crate::account_cmd::headless())
}

/// [`keychain_hint`] for a machine with (`headless` false) or without a desktop.
pub(crate) fn keychain_hint_on(
    error: &str,
    account: &str,
    in_app: &str,
    headless: bool,
) -> Option<String> {
    if !(error.starts_with("keychain access needs approval")
        || error.starts_with("keychain access was denied"))
    {
        return None;
    }
    let variable = gitoodo_core::secrets::service_token_env(account);
    // Without a desktop there is no app to name (#1208).
    let in_app = if headless {
        format!("keep the token for this machine: gitoodo account token {account} --token-stdin")
    } else {
        format!("in the app: {in_app}")
    };
    Some(format!(
        "{error}: this terminal may not read the token of account {account} without a keychain \
         prompt (the app keeps it in its own keychain item, and a command never shows the \
         prompt).\n\
         Ways on:\n\
         \x20 - {in_app}\n\
         \x20 - allow this CLI once (choose \"Always Allow\"): gitoodo token-access --account \
         {account} --grant\n\
         \x20 - or give this command the token in its environment: {variable}=<token> (it is read \
         before the keychain and never stored)"
    ))
}

/// Loads the orchestration config and migrates a legacy branch using each repository's
/// connected account. Settings and tokens are only read when the migration needs an adapter.
pub(crate) async fn load_config(dir: &Path) -> Result<Config, String> {
    let settings = LazyLock::new(|| load_settings(dir).ok().map(|loaded| loaded.settings));
    let store = LazyLock::new(|| ServiceEnvStore::new(KeyringStore::new()));
    let adapters = Mutex::new(BTreeMap::new());
    gitoodo_core::repo_branches::load_migrated(dir, &|id| {
        let account = settings.as_ref()?.accounts.iter().find(|a| a.id == id)?;
        adapters
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(account.id.clone())
            .or_insert_with(|| adapter_of(&*store, account, "branch migration").ok())
            .clone()
    })
    .await
}

/// The forge adapter of `account` with its keychain token, labelled `purpose` in the forge log.
pub(crate) fn adapter_of(
    store: &dyn SecretStore,
    account: &gitoodo_core::store::settings::AccountConfig,
    purpose: &'static str,
) -> Result<Arc<dyn gitoodo_core::forge::ForgeAdapter>, String> {
    let token = store
        .get(&account.id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("no token for account {}", account.id))?;
    Ok(Arc::from(
        gitoodo_core::forge::audited_adapter_for(
            account.kind,
            &account.base_url,
            token.expose(),
            purpose,
        )
        .map_err(|e| e.to_string())?,
    ))
}

/// The rule of a repo as its target writes it: when the orchestrator acts as a separate worker
/// account (#764), questions still go to the person the account's questions are for (`asked`,
/// [`gitoodo_core::addressee::asked_login`], #1511) unless a `human` is configured.
pub(crate) fn acting_rule(
    rule: &gitoodo_core::orchestration::config::RepoConfig,
    repo_account: &gitoodo_core::store::settings::AccountConfig,
    writer: &gitoodo_core::store::settings::AccountConfig,
    asked: &str,
) -> gitoodo_core::orchestration::config::RepoConfig {
    let mut rule = rule.clone();
    if writer.id != repo_account.id && rule.human.is_none() {
        rule.human = Some(asked.to_owned());
    }
    rule
}

/// What explains a refused merge in `account_id`'s repositories (#942): the adapter of the
/// account the repositories were added under (it usually may read the branch rules, the merge
/// account often may not), the login the orchestrator merges with and the forge.
pub(crate) fn merge_reader(
    config: &Config,
    settings: &Settings,
    account_id: &str,
) -> Result<
    (
        Arc<dyn gitoodo_core::forge::ForgeAdapter>,
        String,
        gitoodo_core::model::ForgeKind,
    ),
    String,
> {
    use gitoodo_core::orchestration::acting::write_account;
    let account = settings
        .accounts
        .iter()
        .find(|a| a.id == account_id)
        .ok_or_else(|| format!("unknown account {account_id}"))?;
    let acting = write_account(config, &settings.accounts, account_id).unwrap_or(account);
    let store = ServiceEnvStore::new(KeyringStore::new());
    let reader = adapter_of(&store, account, "orchestrator")?;
    Ok((reader, acting.login.clone(), account.kind))
}

/// Every enabled repo as a target. Repos are read with the account they were added under; the
/// target's adapter writes with the orchestrator account of that forge host, else the repo's own
/// account (#764, [`gitoodo_core::orchestration::acting::write_account`]).
pub(crate) async fn targets(config: &Config, settings: &Settings) -> Result<Vec<Target>, String> {
    use gitoodo_core::orchestration::acting::write_account;
    let store = ServiceEnvStore::new(KeyringStore::new());
    let mut writers: BTreeMap<String, Arc<dyn gitoodo_core::forge::ForgeAdapter>> = BTreeMap::new();
    let mut targets = Vec::new();
    // One repo (or account) that cannot be reached never takes the others down
    // (docs/robustness.md): it is logged and left out; only when none is left is it an error.
    let mut isolation = gitoodo_core::isolation::RepoIsolation::new("orchestrator.target_error");
    for account in &settings.accounts {
        let wanted: Vec<_> = config
            .repos
            .iter()
            .filter(|r| r.account_id == account.id)
            .collect();
        if wanted.is_empty() {
            continue;
        }
        let access = async {
            let reader = adapter_of(&store, account, "orchestrator")?;
            let acting = write_account(config, &settings.accounts, &account.id).unwrap_or(account);
            let writer = if acting.id == account.id {
                reader.clone()
            } else if let Some(writer) = writers.get(&acting.id) {
                writer.clone()
            } else {
                let writer = adapter_of(&store, acting, "orchestrator")?;
                writers.insert(acting.id.clone(), writer.clone());
                writer
            };
            let repos = reader.list_repos().await.map_err(|e| e.to_string())?;
            Ok::<_, String>((acting, writer, repos))
        };
        let (acting, writer, repos) = match access.await {
            Ok(access) => access,
            Err(err) => {
                for rule in wanted {
                    isolation.check::<()>(&rule.full_name, Err(err.clone()));
                }
                continue;
            }
        };
        for rule in wanted {
            let found = if settings
                .disabled_repos
                .iter()
                .any(|r| r.account_id == account.id && r.full_name == rule.full_name)
            {
                Err(format!("repository {} is disabled", rule.full_name))
            } else {
                repos
                    .iter()
                    .find(|r| r.full_name == rule.full_name)
                    .ok_or_else(|| format!("repository {} is inaccessible", rule.full_name))
            };
            if let Some(repo) = isolation.check(&rule.full_name, found) {
                let asked = gitoodo_core::addressee::asked_login(settings, account);
                targets.push(Target {
                    adapter: writer.clone(),
                    repo: repo.clone(),
                    config: acting_rule(rule, account, acting, &asked),
                    writers: gitoodo_core::orchestration::acting::known_writers(config, account),
                    asked: Some(asked),
                });
            }
        }
    }
    for rule in config
        .repos
        .iter()
        .filter(|r| !settings.accounts.iter().any(|a| a.id == r.account_id))
    {
        isolation.check::<()>(
            &rule.full_name,
            Err(format!(
                "repository {} has an unknown account",
                rule.full_name
            )),
        );
    }
    isolation.finish(targets)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_commands_require_explicit_fencing_identity() {
        let next = parse(&[
            "next", "--worker", "w", "--host", "win", "--repo", "o/r", "--json",
        ])
        .unwrap();
        assert_eq!(
            serde_json::to_value(next).unwrap(),
            serde_json::json!({"cmd":"next", "worker":"w", "host":"win", "repo":"o/r", "account_id":null, "cli":true})
        );
        let done = parse(&[
            "done", "--worker", "w", "--lease", "lease", "--result", "PR ready",
        ])
        .unwrap();
        assert_eq!(
            serde_json::to_value(done).unwrap(),
            serde_json::json!({"cmd":"done", "worker":"w", "lease":"lease", "result":"PR ready", "cli":true})
        );
        assert!(parse(&["done", "--worker", "w"]).is_err());
        assert!(parse(&["next", "--worker", "w", "--host"]).is_err());
        assert!(parse(&["next", "--worker", "w", "--host", "win", "--host", "mac"]).is_err());
        assert!(parse(&["done", "--worker", "w", "--lease", "l", "--host", "win"]).is_err());
    }

    #[test]
    fn a_worker_account_keeps_the_person_as_addressee() {
        use gitoodo_core::store::settings::AccountConfig;
        let account = |id: &str, login: &str| AccountConfig {
            id: id.into(),
            kind: gitoodo_core::model::ForgeKind::Gitea,
            label: login.into(),
            base_url: "https://code.example".into(),
            login: login.into(),
        };
        let (me, bot) = (account("me", "alice"), account("bot", "alice-bot"));
        let rule: gitoodo_core::orchestration::config::RepoConfig =
            serde_json::from_value(serde_json::json!({"account_id": "me", "full_name": "o/r"}))
                .unwrap();
        assert_eq!(
            acting_rule(&rule, &me, &bot, "alice").human.as_deref(),
            Some("alice")
        );
        // The asked login of the account's setting (#1511) is who the questions name.
        assert_eq!(
            acting_rule(&rule, &me, &bot, "carol").human.as_deref(),
            Some("carol")
        );
        // The own account keeps the old behaviour; a configured human always wins.
        assert_eq!(acting_rule(&rule, &me, &me, "alice").human, None);
        let mut set = rule;
        set.human = Some("maik".into());
        assert_eq!(
            acting_rule(&set, &me, &bot, "alice").human.as_deref(),
            Some("maik")
        );
    }

    #[test]
    fn an_automation_session_takes_no_issues() {
        let refused = session_refusal(Some("automation:tick")).unwrap();
        assert!(
            matches!(&refused, Reply::Rejected { code, message } if code == "automation_session" && message.contains("autopilot")),
            "{refused:?}"
        );
        assert!(session_refusal(Some("a/o/r#4")).is_none());
        assert!(session_refusal(None).is_none());
    }

    /// `orchestration.json` with `o/active` (autopilot on) and `o/paused`.
    fn two_repos() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("orchestration.json"),
            r#"{"repos":[{"account_id":"a","full_name":"o/active","state":"active"},
                        {"account_id":"a","full_name":"o/paused","state":"paused"}]}"#,
        )
        .unwrap();
        dir
    }

    #[tokio::test]
    async fn next_from_the_command_line_leaves_the_autopilot_its_queue() {
        let dir = two_repos();
        let request = parse(&["next", "--worker", "w", "--host", "mac"]).unwrap();
        let reply = answer(request, dir.path(), &Writer::default()).await;
        assert!(
            matches!(&reply, Reply::Rejected { code, message } if code == "autopilot_on" && message.contains("o/active") && !message.contains("o/paused")),
            "{reply:?}"
        );
        let request = parse(&[
            "next", "--worker", "w", "--host", "mac", "--repo", "o/active",
        ])
        .unwrap();
        let reply = answer(request, dir.path(), &Writer::default()).await;
        assert!(matches!(&reply, Reply::Rejected { code, .. } if code == "autopilot_on"));
        // A repository without the autopilot is not refused for this reason.
        let request = parse(&[
            "next", "--worker", "w", "--host", "mac", "--repo", "o/paused",
        ])
        .unwrap();
        let reply = answer(request, dir.path(), &Writer::default()).await;
        assert!(!matches!(&reply, Reply::Rejected { code, .. } if code == "autopilot_on"));
    }

    #[tokio::test]
    async fn done_from_the_command_line_leaves_the_autopilot_its_leases() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("orchestration.json"),
            r#"{"repos":[{"account_id":"a","full_name":"o/active","state":"active"}]}"#,
        )
        .unwrap();
        let request = parse(&["done", "--worker", "w", "--lease", "4-x"]).unwrap();
        let reply = answer(request, dir.path(), &Writer::default()).await;
        assert!(
            matches!(&reply, Reply::Rejected { code, message } if code == "autopilot_on" && message.contains("gitoodo done")),
            "{reply:?}"
        );
    }

    #[tokio::test]
    async fn unconfigured_daemon_refuses_assignment() {
        let dir = tempfile::tempdir().unwrap();
        let request = parse(&["next", "--worker", "w", "--host", "win"]).unwrap();
        let reply = answer(request, dir.path(), &Writer::default()).await;
        assert!(matches!(reply, Reply::Rejected { code, .. } if code == "configuration_error"));
    }
}
