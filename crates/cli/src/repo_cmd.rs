//! `gitoodo repo list|activate|pause|observe` (#1208): the repository switch without the app.
//! `test-account` names the account whose token approved test runs of the repository's app get
//! (#2083, `docs/test-access.md`).
//! `files` lists, proposes, adds and removes the repository's checkout files
//! (`internal-notes`): paths only, never contents.
//! `activate` first shows what turning the repository on writes (labels and, per backlog
//! choice, the open issues) and writes only once the backlog handling is chosen, the same
//! confirmation the app asks for (#598). The services read `orchestration.json` on every round,
//! so a switch applies without a restart; a running classifier is asked to poll at once.

use gitoodo_core::orchestration::config::{Backlog, Config, RepoState, TestAccount};
use gitoodo_core::secrets::{KeyringStore, ServiceEnvStore};
use gitoodo_core::store::settings::{AccountConfig, load_settings, save_settings};
use std::io::Write as _;
use std::process::ExitCode;

#[derive(Debug, PartialEq, Eq)]
pub enum RepoCommand {
    List {
        account: String,
    },
    Activate {
        account: String,
        repo: String,
        backlog: Option<Backlog>,
        paused: bool,
    },
    Set {
        account: String,
        repo: String,
        state: RepoState,
    },
    /// Names (or with `None` clears) the test account of approved test runs (#2083).
    TestAccount {
        account: String,
        repo: String,
        test: Option<TestChoice>,
    },
    /// The repository's checkout files (`gitoodo_core::checkout_files`).
    Files {
        account: String,
        repo: String,
        action: FilesAction,
    },
}

/// What `gitoodo repo files` does.
#[derive(Debug, PartialEq, Eq)]
pub enum FilesAction {
    /// Lists the entries, missing sources and proposals.
    Show,
    /// Adds one entry; `target` empty is the repository root.
    Add { source: String, target: String },
    /// Adds every proposal of the working copy.
    AddProposed,
    /// Removes the entries whose target or source is this.
    Remove { entry: String },
}

const USAGE: &str = "usage: gitoodo repo list <account>\n\
                     \x20      gitoodo repo activate <account> <owner/repo> [--backlog ask|ready|new] [--paused]\n\
                     \x20      gitoodo repo pause|observe <account> <owner/repo>\n\
                     \x20      gitoodo repo test-account <account> <owner/repo> <connected account>|--none\n\
                     \x20      gitoodo repo test-account <account> <owner/repo> --forge forgejo|gitea|github|gitlab \
                     --url <url> --login <login> --store-service <service> --store-entry <entry> \
                     [--id <id>] [--label <name>]\n\
                     \x20      gitoodo repo files <account> <owner/repo> [add <source> [<target>] | add --proposed | remove <target|source>]";

/// The test account `gitoodo repo test-account` names (#2083).
#[derive(Debug, PartialEq, Eq)]
pub enum TestChoice {
    /// An account connected in this Gitoodo (id, label or login).
    Connected(String),
    /// An account of a test forge whose token the person keeps in an entry of the system store.
    Store(TestAccount),
}

/// The flags of a test account kept in the system store.
fn parse_store_account(flags: &[&str]) -> Result<TestAccount, String> {
    let mut found: std::collections::HashMap<&str, String> = std::collections::HashMap::new();
    let mut words = flags.iter();
    while let Some(flag) = words.next() {
        if !matches!(
            *flag,
            "--forge"
                | "--url"
                | "--login"
                | "--store-service"
                | "--store-entry"
                | "--id"
                | "--label"
        ) {
            return Err(USAGE.to_owned());
        }
        let value = words
            .next()
            .filter(|v| !v.starts_with("--") && !v.trim().is_empty())
            .ok_or_else(|| format!("{flag} needs a value"))?;
        if found.insert(flag, (*value).to_owned()).is_some() {
            return Err(format!("{flag} is given twice"));
        }
    }
    let mut take = |flag: &str| {
        found
            .remove(flag)
            .ok_or_else(|| format!("{flag} is missing\n{USAGE}"))
    };
    let kind = crate::account_cmd::parse_kind(&take("--forge")?)?;
    let url = take("--url")?.trim_end_matches('/').to_owned();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(format!("--url {url} is no http(s) address"));
    }
    let login = take("--login")?;
    let service = take("--store-service")?;
    let entry = take("--store-entry")?;
    let id = take("--id").unwrap_or_else(|_| entry.clone());
    let label = take("--label").unwrap_or_else(|_| id.clone());
    Ok(TestAccount::Store {
        account: AccountConfig {
            id,
            kind,
            label,
            base_url: url,
            login,
        },
        service,
        entry,
    })
}

fn parse_backlog(word: &str) -> Result<Backlog, String> {
    match word {
        "ask" => Ok(Backlog::Ask),
        "ready" => Ok(Backlog::Ready),
        "new" => Ok(Backlog::New),
        other => Err(format!(
            "unknown backlog choice {other}; one of ask, ready, new"
        )),
    }
}

/// # Errors
/// Unknown words or options, a missing value.
pub fn parse(words: &[&str]) -> Result<RepoCommand, String> {
    let (sub, rest) = words.split_first().ok_or(USAGE)?;
    if *sub == "files" {
        let (account, repo, action) = match rest {
            [account, repo] => (account, repo, FilesAction::Show),
            [account, repo, "add", "--proposed"] => (account, repo, FilesAction::AddProposed),
            [account, repo, "add", source] if !source.starts_with("--") => (
                account,
                repo,
                FilesAction::Add {
                    source: (*source).to_owned(),
                    target: String::new(),
                },
            ),
            [account, repo, "add", source, target] if !source.starts_with("--") => (
                account,
                repo,
                FilesAction::Add {
                    source: (*source).to_owned(),
                    target: (*target).to_owned(),
                },
            ),
            [account, repo, "remove", entry] => (
                account,
                repo,
                FilesAction::Remove {
                    entry: (*entry).to_owned(),
                },
            ),
            _ => return Err(USAGE.to_owned()),
        };
        return Ok(RepoCommand::Files {
            account: (*account).to_owned(),
            repo: (*repo).to_owned(),
            action,
        });
    }
    if *sub == "test-account" {
        return match rest {
            [account, repo, "--none"] => Ok(RepoCommand::TestAccount {
                account: (*account).to_owned(),
                repo: (*repo).to_owned(),
                test: None,
            }),
            [account, repo, test] if !test.starts_with("--") => Ok(RepoCommand::TestAccount {
                account: (*account).to_owned(),
                repo: (*repo).to_owned(),
                test: Some(TestChoice::Connected((*test).to_owned())),
            }),
            [account, repo, flags @ ..] if flags.first().is_some_and(|f| f.starts_with("--")) => {
                Ok(RepoCommand::TestAccount {
                    account: (*account).to_owned(),
                    repo: (*repo).to_owned(),
                    test: Some(TestChoice::Store(parse_store_account(flags)?)),
                })
            }
            _ => Err(USAGE.to_owned()),
        };
    }
    let mut positional: Vec<String> = Vec::new();
    let (mut backlog, mut paused) = (None, false);
    let mut flags = rest.iter();
    while let Some(word) = flags.next() {
        match *word {
            "--backlog" => {
                backlog = Some(parse_backlog(
                    flags.next().ok_or("--backlog needs ask, ready or new")?,
                )?);
            }
            "--paused" => paused = true,
            other if other.starts_with("--") => return Err(format!("unknown option {other}")),
            other => positional.push(other.to_owned()),
        }
    }
    let only_activate = backlog.is_some() || paused;
    match (*sub, positional.as_slice()) {
        ("list", [account]) if !only_activate => Ok(RepoCommand::List {
            account: account.clone(),
        }),
        ("activate", [account, repo]) => Ok(RepoCommand::Activate {
            account: account.clone(),
            repo: repo.clone(),
            backlog,
            paused,
        }),
        (verb @ ("pause" | "observe"), [account, repo]) if !only_activate => Ok(RepoCommand::Set {
            account: account.clone(),
            repo: repo.clone(),
            state: if verb == "pause" {
                RepoState::Paused
            } else {
                RepoState::Observed
            },
        }),
        _ => Err(USAGE.to_owned()),
    }
}

fn line(text: &str) {
    let _ = writeln!(std::io::stdout(), "{text}");
}

pub async fn run(command: RepoCommand) -> ExitCode {
    let issue = gitoodo_core::work_key::read_env_key();
    if let Err(e) = crate::account_cmd::refuse_in_worker(issue.as_deref()) {
        let _ = writeln!(std::io::stderr(), "{e}");
        return ExitCode::FAILURE;
    }
    let result = match command {
        RepoCommand::List { account } => list(&account).await,
        RepoCommand::Activate {
            account,
            repo,
            backlog,
            paused,
        } => activate(&account, &repo, backlog, paused).await,
        RepoCommand::Set {
            account,
            repo,
            state,
        } => set(&account, &repo, state).await,
        RepoCommand::TestAccount {
            account,
            repo,
            test,
        } => test_account(&account, &repo, test),
        RepoCommand::Files {
            account,
            repo,
            action,
        } => files(&account, &repo, action),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "gitoodo: {e}");
            ExitCode::FAILURE
        }
    }
}

const fn state_word(state: RepoState) -> &'static str {
    match state {
        RepoState::Off => "off",
        RepoState::Observed => "observed",
        RepoState::Paused => "paused",
        RepoState::Active => "active",
    }
}

/// The account `reference` names, its forge adapter and the repositories it reaches.
async fn reach(
    reference: &str,
) -> Result<
    (
        gitoodo_core::store::settings::AccountConfig,
        std::sync::Arc<dyn gitoodo_core::forge::ForgeAdapter>,
        Vec<gitoodo_core::model::Repo>,
    ),
    String,
> {
    let dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let settings = load_settings(&dir).map_err(|e| e.to_string())?.settings;
    let account = crate::account_cmd::find(&settings, reference)?.clone();
    let store = ServiceEnvStore::new(KeyringStore::new());
    let adapter = crate::work::adapter_of(&store, &account, "repo").map_err(|e| {
        format!(
            "{e}; keep it with `gitoodo account token {} --token-stdin`",
            account.id
        )
    })?;
    let repos = adapter.list_repos().await.map_err(|e| e.to_string())?;
    Ok((account, adapter, repos))
}

async fn list(reference: &str) -> Result<(), String> {
    let (account, _, repos) = reach(reference).await?;
    let dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let config = Config::load(&dir)?;
    let settings = load_settings(&dir).map_err(|e| e.to_string())?.settings;
    let states = config.states(&account.id);
    for name in gitoodo_core::sync::repo_list::sorted_names(&repos) {
        let disabled = settings
            .disabled_repos
            .iter()
            .any(|r| r.account_id == account.id && r.full_name == name);
        let state = if disabled {
            RepoState::Off
        } else {
            states.get(&name).copied().unwrap_or(RepoState::Observed)
        };
        line(&format!("{:<9} {name}", state_word(state)));
    }
    Ok(())
}

/// Takes `repo` of `account` off the shared settings' switched-off list, where it is on it.
fn switch_on_in_settings(dir: &std::path::Path, account: &str, repo: &str) -> Result<(), String> {
    let mut settings = load_settings(dir).map_err(|e| e.to_string())?.settings;
    let before = settings.disabled_repos.len();
    settings
        .disabled_repos
        .retain(|r| !(r.account_id == account && r.full_name == repo));
    if settings.disabled_repos.len() != before {
        save_settings(dir, &settings).map_err(|e| e.to_string())?;
    }
    Ok(())
}

async fn activate(
    reference: &str,
    name: &str,
    backlog: Option<Backlog>,
    paused: bool,
) -> Result<(), String> {
    let target_state = if paused {
        RepoState::Paused
    } else {
        RepoState::Active
    };
    let dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let (account, adapter, repos) = reach(reference).await?;
    let repo = repos
        .into_iter()
        .find(|r| r.full_name == name)
        .ok_or_else(|| {
            format!(
                "account {} does not reach {name}; `gitoodo repo list {}` shows its repositories",
                account.id, account.id
            )
        })?;
    let config = Config::load(&dir)?;
    let current = config
        .repos
        .iter()
        .find(|r| r.account_id == account.id && r.full_name == name);
    // A repository that writes already (paused or active) only switches; its backlog line stays.
    if backlog.is_none() && current.is_some_and(|r| r.state.writes()) {
        let mut config = config;
        config.set_state(&account.id, name, target_state);
        config.save(&dir)?;
        switch_on_in_settings(&dir, &account.id, name)?;
        crate::account_cmd::poll_now().await;
        line(&format!("{name}: {}", state_word(target_state)));
        return Ok(());
    }
    // The rule the repository would get: its stored one, else a fresh one as `adopt` writes it.
    let mut probe = config.clone();
    probe.adopt(
        &account.id,
        name,
        target_state,
        backlog.unwrap_or(Backlog::Ask),
    );
    let rule = probe
        .repos
        .iter()
        .find(|r| r.account_id == account.id && r.full_name == name)
        .cloned()
        .ok_or("the repository rule was not written")?;
    let target = gitoodo_core::orchestration::Target {
        adapter,
        repo,
        config: rule,
        writers: Vec::new(),
        asked: None,
    };
    let Some(backlog) = backlog else {
        line(&format!("Turning {name} on would write these labels:"));
        crate::labels_cmd::preview(&target, &config.profile).await?;
        let preview = gitoodo_core::orchestration::adoption::preview(&target, &config)
            .await
            .map_err(|e| e.to_string())?;
        line(&format!(
            "Open issues: {} ({} carry a Gitoodo status already). Choose what happens to them:",
            preview.open_issues, preview.classified
        ));
        line(&format!(
            "  --backlog ask    check them and ask where needed: {} would become ready, {} \
             approval and {} clarification questions to {} (at most {} per run)",
            preview.ready,
            preview.approval_questions,
            preview.clarification_questions,
            preview.addressee,
            preview.per_run
        ));
        line(
            "  --backlog ready  take them as approved: every open issue becomes ready, no questions",
        );
        line("  --backlog new    leave them alone: only issues opened from now on are worked on");
        line("nothing changed; run again with --backlog ask|ready|new");
        return Ok(());
    };
    crate::labels_cmd::apply(&target, &config.profile).await?;
    let mut config = Config::load(&dir)?;
    config.adopt(&account.id, name, target_state, backlog);
    config.save(&dir)?;
    switch_on_in_settings(&dir, &account.id, name)?;
    tracing::info!(
        target: gitoodo_core::logging::AUDIT_TARGET,
        event = "repo_adopted",
        account = %account.id,
        repo = name,
        state = state_word(target_state),
        "repository switched on from the command line"
    );
    crate::account_cmd::poll_now().await;
    line(&format!(
        "{name}: {} (backlog: {})",
        state_word(target_state),
        match backlog {
            Backlog::Ask => "ask",
            Backlog::Ready => "ready",
            Backlog::New => "new",
        }
    ));
    if target_state == RepoState::Active {
        line(
            "the dispatcher starts workers for ready issues once it runs: `gitoodo service install all`",
        );
    }
    Ok(())
}

async fn set(reference: &str, name: &str, state: RepoState) -> Result<(), String> {
    let dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let settings = load_settings(&dir).map_err(|e| e.to_string())?.settings;
    let account = crate::account_cmd::find(&settings, reference)?.id.clone();
    let mut config = Config::load(&dir)?;
    let listed = config
        .repos
        .iter()
        .any(|r| r.account_id == account && r.full_name == name);
    if !listed {
        return Err(format!(
            "{name} is not switched on; `gitoodo repo activate {account} {name}` turns it on"
        ));
    }
    config.set_state(&account, name, state);
    config.save(&dir)?;
    crate::account_cmd::poll_now().await;
    line(&format!("{name}: {}", state_word(state)));
    Ok(())
}

/// Names the account of this Gitoodo whose token approved test runs of `name` get (#2083), or
/// clears it. The token itself stays in the account's store.
fn test_account(reference: &str, name: &str, test: Option<TestChoice>) -> Result<(), String> {
    let dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let settings = load_settings(&dir).map_err(|e| e.to_string())?.settings;
    let account = crate::account_cmd::find(&settings, reference)?.id.clone();
    let test = match test {
        Some(TestChoice::Connected(reference)) => Some(TestAccount::Connected {
            id: crate::account_cmd::find(&settings, &reference)?.id.clone(),
        }),
        Some(TestChoice::Store(test)) => Some(test),
        None => None,
    };
    let mut config = Config::load(&dir)?;
    if !config.set_test_account(&account, name, test.clone()) {
        return Err(format!(
            "{name} is not listed; `gitoodo repo activate {account} {name}` turns it on"
        ));
    }
    config.save(&dir)?;
    match test {
        Some(test) => line(&format!(
            "{name}: approved test runs use the account {}",
            test.id()
        )),
        None => line(&format!("{name}: no test account")),
    }
    Ok(())
}

/// `gitoodo repo files`: shows or changes the repository's checkout files. Names paths only.
fn files(reference: &str, name: &str, action: FilesAction) -> Result<(), String> {
    use gitoodo_core::checkout_files::{self, CheckoutFile};
    let dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let settings = load_settings(&dir).map_err(|e| e.to_string())?.settings;
    let account = crate::account_cmd::find(&settings, reference)?.clone();
    let home = std::env::var_os("HOME").map_or_else(|| "/".into(), std::path::PathBuf::from);
    let mut config = Config::load(&dir)?;
    let copy = config
        .local_copy(&home, &account.id, &account.base_url, name)
        .path;
    let mut entries = config.checkout_files(&account.id, name);
    let before = entries.clone();
    match action {
        FilesAction::Show => {}
        FilesAction::Add { source, target } => entries.push(CheckoutFile { source, target }),
        FilesAction::AddProposed => {
            let proposals = checkout_files::discover(&copy, &home, &entries);
            if proposals.is_empty() {
                line("no proposals");
            }
            entries.extend(proposals.into_iter().map(|p| CheckoutFile {
                source: p.source,
                target: p.target,
            }));
        }
        FilesAction::Remove { entry } => {
            let entry = entry.trim_end_matches('/');
            let target = if entry == "." { "" } else { entry };
            entries.retain(|e| e.target != target && e.source.trim_end_matches('/') != entry);
            if entries.len() == before.len() {
                return Err(format!("{name} has no checkout file {entry}"));
            }
        }
    }
    if entries != before {
        config.set_checkout_files(&account.id, name, &entries)?;
        config.save(&dir)?;
    }
    let survey = checkout_files::survey(&copy, &home, &config.checkout_files(&account.id, name));
    let stored = config.checkout_files(&account.id, name);
    if stored.is_empty() {
        line(&format!("{name}: no checkout files"));
    }
    for entry in &stored {
        let target = if entry.target.is_empty() {
            "(repository root)"
        } else {
            entry.target.as_str()
        };
        let missing = if survey.missing.contains(&entry.source) {
            "   missing on this computer"
        } else {
            ""
        };
        line(&format!("{} -> {target}{missing}", entry.source));
    }
    if !survey.proposals.is_empty() {
        line("proposed (git-ignored in the working copy; `add --proposed` takes them all):");
        for proposal in &survey.proposals {
            let link = if proposal.link { "   (link)" } else { "" };
            line(&format!(
                "  {} -> {}{link}",
                proposal.source, proposal.target
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_takes_add_remove_and_the_proposals() {
        let parse_files = |words: &[&str]| {
            parse(words).map(|c| match c {
                RepoCommand::Files { action, .. } => Some(action),
                _ => None,
            })
        };
        assert_eq!(
            parse_files(&["files", "acc", "o/app"]),
            Ok(Some(FilesAction::Show))
        );
        assert_eq!(
            parse_files(&[
                "files",
                "acc",
                "o/app",
                "add",
                "~/.config/app/checkout",
                "."
            ]),
            Ok(Some(FilesAction::Add {
                source: "~/.config/app/checkout".into(),
                target: ".".into()
            }))
        );
        assert_eq!(
            parse_files(&["files", "acc", "o/app", "add", "--proposed"]),
            Ok(Some(FilesAction::AddProposed))
        );
        assert_eq!(
            parse_files(&["files", "acc", "o/app", "remove", ".env"]),
            Ok(Some(FilesAction::Remove {
                entry: ".env".into()
            }))
        );
        assert!(parse(&["files", "acc"]).is_err());
        assert!(parse(&["files", "acc", "o/app", "add"]).is_err());
    }

    #[test]
    fn test_account_takes_an_account_or_none() {
        assert_eq!(
            parse(&["test-account", "nas", "o/r", "dev"]).unwrap(),
            RepoCommand::TestAccount {
                account: "nas".into(),
                repo: "o/r".into(),
                test: Some(TestChoice::Connected("dev".into())),
            }
        );
        let words = [
            "test-account",
            "nas",
            "o/r",
            "--forge",
            "forgejo",
            "--url",
            "http://forge.test:3000/",
            "--login",
            "tester",
            "--store-service",
            "svc",
            "--store-entry",
            "dev",
        ];
        assert_eq!(
            parse(&words).unwrap(),
            RepoCommand::TestAccount {
                account: "nas".into(),
                repo: "o/r".into(),
                test: Some(TestChoice::Store(TestAccount::Store {
                    account: AccountConfig {
                        id: "dev".into(),
                        kind: gitoodo_core::model::ForgeKind::Gitea,
                        label: "dev".into(),
                        base_url: "http://forge.test:3000".into(),
                        login: "tester".into(),
                    },
                    service: "svc".into(),
                    entry: "dev".into(),
                })),
            }
        );
        assert!(
            parse(&words[..words.len() - 2]).is_err(),
            "the entry is required"
        );
        assert!(parse(&["test-account", "nas", "o/r", "--forge", "svn"]).is_err());
        assert_eq!(
            parse(&["test-account", "nas", "o/r", "--none"]).unwrap(),
            RepoCommand::TestAccount {
                account: "nas".into(),
                repo: "o/r".into(),
                test: None,
            }
        );
        assert!(parse(&["test-account", "nas", "o/r"]).is_err());
    }

    #[test]
    fn activate_takes_the_backlog_choice_and_pause() {
        assert_eq!(
            parse(&["activate", "nas", "o/r", "--backlog", "new", "--paused"]).unwrap(),
            RepoCommand::Activate {
                account: "nas".into(),
                repo: "o/r".into(),
                backlog: Some(Backlog::New),
                paused: true,
            }
        );
        assert_eq!(
            parse(&["activate", "nas", "o/r"]).unwrap(),
            RepoCommand::Activate {
                account: "nas".into(),
                repo: "o/r".into(),
                backlog: None,
                paused: false,
            }
        );
        assert!(parse(&["activate", "nas", "o/r", "--backlog", "all"]).is_err());
        assert!(parse(&["activate", "nas"]).is_err());
    }

    #[test]
    fn list_pause_and_observe_name_their_targets() {
        assert_eq!(
            parse(&["list", "nas"]).unwrap(),
            RepoCommand::List {
                account: "nas".into()
            }
        );
        assert_eq!(
            parse(&["pause", "nas", "o/r"]).unwrap(),
            RepoCommand::Set {
                account: "nas".into(),
                repo: "o/r".into(),
                state: RepoState::Paused,
            }
        );
        assert_eq!(
            parse(&["observe", "nas", "o/r"]).unwrap(),
            RepoCommand::Set {
                account: "nas".into(),
                repo: "o/r".into(),
                state: RepoState::Observed,
            }
        );
        assert!(parse(&["pause", "nas", "o/r", "--backlog", "ask"]).is_err());
        assert!(parse(&["drop", "nas", "o/r"]).is_err());
    }
}
