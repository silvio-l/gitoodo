//! `gitoodo worker test-run` (#2083): an approved run of the repository's own app with its test account. The main host
//! checks the approval and reads the token ([`grant_for`]); the machine of the worker builds and
//! starts the run (`gitoodo_core::test_run`): the dispatcher here for a worker here ([`local`]),
//! the satellite service for a worker on a worker machine ([`forwarded`] on the main host).
//! The worker never gets the token.

use gitoodo_core::orchestration::config::{Config, TestAccount};
use gitoodo_core::secrets::{KeyringStore, SecretStore as _, ServiceEnvStore};
use gitoodo_core::store::settings::load_settings;
use gitoodo_core::test_run::{self, TestGrant};
use gitoodo_core::work_key::WorkKey;
use std::path::{Path, PathBuf};

/// Start of every refused test run; the broker passes these through to the worker.
pub const REFUSED: &str = "test run not started: ";

fn refused(reason: &str) -> String {
    format!("{REFUSED}{reason}")
}

/// Main host: the test account and its token for an approved test run of `commit` (a full id)
/// for the worker of `issue` on the machine with the names `machines`. Every `Err` is a text the
/// worker may read (no forge or store error details; those are logged).
///
/// # Errors
/// The repository has no test account, the account or its token is missing, or no trusted
/// person approved this commit on this machine on the issue.
pub async fn grant_for(
    issue: &str,
    machines: &[String],
    commit: &str,
) -> Result<TestGrant, String> {
    let work = WorkKey::parse(issue).ok_or_else(|| refused("invalid work key"))?;
    let (account_id, repo, item) = (work.account, work.repo, work.item);
    let config_dir = gitoodo_core::paths::config_dir()
        .map_err(|_| refused("the main host's configuration is unavailable"))?;
    let mut config = Config::load(&config_dir)
        .map_err(|_| refused("the main host's configuration is unreadable"))?;
    let test_account = config.test_account(&account_id, &repo).ok_or_else(|| {
        refused(
            "the repository has no test account. The main host names it once with `gitoodo repo \
             test-account <account> <owner/repo> …` (`gitoodo repo` prints the forms); say so in \
             your result or ask with `gitoodo ask`.",
        )
    })?;
    config
        .repos
        .retain(|r| r.account_id == account_id && r.full_name == repo);
    let settings = load_settings(&config_dir)
        .map_err(|_| refused("the main host's settings are unreadable"))?
        .settings;
    let account = match &test_account {
        TestAccount::Connected { id } => settings
            .accounts
            .iter()
            .find(|a| &a.id == id)
            .cloned()
            .ok_or_else(|| {
                refused(&format!(
                    "the repository's test account `{id}` is not connected in Gitoodo"
                ))
            })?,
        TestAccount::Store { account, .. } => account.clone(),
    };
    let targets = crate::work::targets(&config, &settings).await.map_err(|error| {
        tracing::warn!(event = "test_run.target_failed", issue = %issue, error = %error, "the repository could not be reached");
        refused("the repository's forge cannot be reached; try again later")
    })?;
    let target = targets
        .first()
        .ok_or_else(|| refused("the repository is not configured"))?;
    let comments = target
        .adapter
        .list_comments(&target.repo, item.number(), item.kind())
        .await
        .map_err(|error| {
            tracing::warn!(event = "test_run.comments_failed", issue = %issue, error = %error, "the issue's answers could not be read");
            refused("the issue's answers cannot be read; try again later")
        })?;
    let trusted = gitoodo_core::orchestration::intake::trusted_people(
        target,
        &config,
        comments.iter().map(|c| c.author.as_str()),
    )
    .await;
    let machine = machines.first().cloned().unwrap_or_default();
    let shown_account = format!("{} on {}", account.login, account.base_url);
    let (by, answer_id) = test_run::approved(
        &comments,
        &|login| trusted.contains(&login.to_ascii_lowercase()),
        machines,
        commit,
    )
    .map_err(|refusal| {
        tracing::info!(event = "test_run.unapproved", issue = %issue, machine = %machine, "test run not approved");
        refused(&test_run::ask_hint(&refusal, &machine, commit, &shown_account))
    })?;
    if !target.deciders(&[]).keeps(&by) {
        return Err(refused(
            "the configured decision maker must approve the test run",
        ));
    }
    let token = match &test_account {
        TestAccount::Connected { id } => ServiceEnvStore::new(KeyringStore::new()).get(id),
        TestAccount::Store { service, entry, .. } => {
            gitoodo_core::secrets::external_token(service, entry)
        }
    }
    .map_err(|error| {
        tracing::warn!(event = "test_run.token_failed", issue = %issue, account = %account.id, error = %error, "the test account's token could not be read");
    })
    .ok()
    .flatten()
    .ok_or_else(|| {
        refused(&format!(
            "the main host has no token for the test account `{}`",
            account.id
        ))
    })?;
    let state = gitoodo_core::paths::state_dir()
        .map_err(|_| refused("the main host's state folder is unavailable"))?;
    let approvals = test_run::run_dir(&state.join("used-test-approvals"), issue);
    std::fs::create_dir_all(&approvals).map_err(|_| refused("cannot record the approval"))?;
    std::fs::File::create_new(approvals.join(answer_id.to_string())).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            refused("this approval was used; ask again for a new test run")
        } else {
            refused("cannot record the approval")
        }
    })?;
    tracing::info!(event = "test_run.approved", issue = %issue, machine = %machine, account = %account.id, by = %by, "test run approved; the token goes to the run's processes only");
    Ok(TestGrant {
        account,
        token: token.expose().to_owned(),
    })
}

/// The folder test runs live in on this machine.
fn runs_root() -> Result<PathBuf, String> {
    gitoodo_core::paths::state_dir()
        .map(|dir| dir.join("test-runs"))
        .map_err(|_| refused("this machine's state folder is unavailable"))
}

/// The full id of `rev` (`HEAD` when empty) in `worktree`, as a worker-readable refusal.
pub async fn resolve_commit(worktree: &Path, rev: &str) -> Result<String, String> {
    let worktree = worktree.to_path_buf();
    let rev = if rev.trim().is_empty() {
        "HEAD"
    } else {
        rev.trim()
    }
    .to_owned();
    tokio::task::spawn_blocking(move || test_run::full_commit(&worktree, &rev))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| refused(&e))
}

/// Starts the approved run of `commit` of `worktree` on this machine; the worker's message.
pub fn start_here(
    issue: &str,
    worktree: &Path,
    commit: &str,
    grant: TestGrant,
) -> Result<String, String> {
    let root = runs_root()?;
    let started =
        test_run::start(&root, issue, worktree, commit, grant).map_err(|e| refused(&e))?;
    tracing::info!(event = "test_run.started", issue = %issue, "approved test run started");
    Ok(started.message(commit))
}

/// What the worker is told after `--stop`.
pub fn stop_here(issue: &str) -> String {
    if test_run::stop(issue) {
        "test run ended".to_owned()
    } else {
        "no test run of this issue runs here".to_owned()
    }
}

/// A worker on this computer (the main host): checks the approval and starts the run here.
pub async fn local(issue: &str, worktree: &Path, rev: &str, stop: bool) -> Result<String, String> {
    if stop {
        return Ok(stop_here(issue));
    }
    let commit = resolve_commit(worktree, rev).await?;
    let config_dir = gitoodo_core::paths::config_dir()
        .map_err(|_| refused("this machine's configuration is unavailable"))?;
    let machines = Config::load(&config_dir)
        .map_err(|_| refused("this machine's configuration is unreadable"))?
        .local_names();
    let grant = grant_for(issue, &machines, &commit).await?;
    start_here(issue, worktree, &commit, grant)
}

/// Main host: the grant for a worker on satellite `host`, only while a live lease says the
/// issue's worker runs there.
pub async fn forwarded(host: &str, issue: &str, commit: &str) -> Result<TestGrant, String> {
    use gitoodo_core::orchestration::dispatch::lease::{LeaseState, LeaseStore, file_path};
    let state_dir = gitoodo_core::paths::state_dir()
        .map_err(|_| refused("the main host's state folder is unavailable"))?;
    let leases = LeaseStore::load(&file_path(&state_dir))
        .map_err(|_| refused("the main host's leases are unreadable"))?;
    let live = leases.get(issue).is_some_and(|lease| {
        lease.host == host && lease.state(crate::dispatcher::now_secs(), 0) == LeaseState::Live
    });
    if !live {
        return Err(refused(&format!(
            "the issue has no live lease for a worker on {host}"
        )));
    }
    grant_for(issue, &[host.to_owned()], commit).await
}
