//! "Aus Gitoodo entfernen …" (removal dialog): takes repos out of Gitoodo's management, with an
//! undo for a while, and optionally deletes them on their forge for good.
//!
//! Removing switches the repo off in the settings (lists, counts, notifications skip it), takes
//! its rule out of `orchestration.json` (the dispatcher stops its workers in its next round and
//! assigns nothing new), releases its leases and, when asked, removes Gitoodo's own worktrees of
//! it. With the same choice the repo's working copy on this machine goes to the trash
//! ([`remove_local_files`], after a delete on the forge only for the repos it deleted), together
//! with Gitoodo's caches of it, so removing leaves no folders behind. Deleting on the forge runs in
//! [`gitoodo_core::forge::repo_delete`] with the account's own token, never a worker account's;
//! the token never leaves Rust, and every delete is in the audit trail without secrets.

use crate::accounts::{Accounts, map_forge};
use crate::commands::AppState;
use crate::error::CmdError;
use crate::labels::{CONFIG_WRITE, orchestration};
use crate::sync::SyncHub;
use gitoodo_core::forge::repo_delete::{self, DeleteCheck, DeleteOutcome, RepoDeleter};
use gitoodo_core::forge_log::{WriteRecord, record_in};
use gitoodo_core::logging;
use gitoodo_core::orchestration::config::{Config, RepoConfig, RepoState};
use gitoodo_core::orchestration::dispatch::lease::{self, LeaseStore};
use gitoodo_core::orchestration::dispatch::worktree;
use gitoodo_core::repo_clone::CopySource;
use gitoodo_core::repo_remove::{
    self, LeaseRelease, LocalFiles, Protected, WorktreeCleanup, WorktreeScope, clean_worktrees,
    worktrees_of,
};
use gitoodo_core::store::views::WatchedRepo;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use tauri::{AppHandle, State};

/// How long a removal can be undone (the toast offers it for a shorter time).
const UNDO_FOR: Duration = Duration::from_secs(10 * 60);

/// One repo of the dialog: account id and `owner/repo`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct RepoTarget {
    pub account: String,
    pub repo: String,
}

/// What removing one repo would affect, for the dialog. Read only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RemovePreview {
    pub account: String,
    pub repo: String,
    /// The orchestration rule, `None` for a repo that is only observed.
    pub rule: Option<RepoState>,
    /// Leases on the repo's issues: work that is running or parked.
    pub running: usize,
    /// Gitoodo's own worktrees of the repo on this machine.
    pub worktrees: usize,
    /// The repo's working copy on this machine, if there is one.
    pub copy: Option<CopyPreview>,
    /// The account is a worker account: deleting with it is refused.
    pub worker_account: bool,
}

/// The working copy the removal would put in the trash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CopyPreview {
    /// As shown (`~/…`).
    pub path: String,
    /// The user's own checkout (set by hand or found in a projects folder), not Gitoodo's clone.
    pub own: bool,
}

/// How removing one repo went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Removed {
    pub account: String,
    pub repo: String,
    pub leases: LeaseRelease,
    pub worktrees: Option<WorktreeCleanup>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RemoveOutcome {
    pub removed: Vec<Removed>,
    /// Hands the working copies to [`remove_local_files`]; `None` when the files stay.
    pub local: Option<String>,
    /// Hands the removal back to [`undo_repo_removal`]; `None` when nothing could be undone.
    pub undo: Option<String>,
}

/// What may be undone: the rules taken out and the off switches set by the removal.
struct Stash {
    at: Instant,
    rules: Vec<RepoConfig>,
    switched_off: Vec<WatchedRepo>,
}

static UNDO: Mutex<BTreeMap<String, Stash>> = Mutex::new(BTreeMap::new());

/// Working copies of a removal waiting for [`remove_local_files`], resolved before the removal
/// forgets the repo's own path. Taken once.
static LOCAL: Mutex<BTreeMap<String, Waiting>> = Mutex::new(BTreeMap::new());

/// When a removal handed its working copies over, and which they are.
type Waiting = (Instant, Vec<(RepoTarget, PathBuf)>);

/// The repo's working copy on this machine (its own path, a found one or Gitoodo's clone), if it
/// exists; `true` when it is the user's own.
fn copy_of(
    state: &AppState,
    config: &Config,
    home: &Path,
    t: &RepoTarget,
) -> Option<(PathBuf, bool)> {
    let base = state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == t.account)
        .map(|a| a.base_url);
    // Without its account only Gitoodo's clone can be named (as the dispatcher does).
    let (path, own) = match base {
        Some(base) => {
            let copy = config.local_copy(home, &t.account, &base, &t.repo);
            (copy.path, copy.source != CopySource::CloneRoot)
        }
        None => (
            gitoodo_core::repo_clone::clone_dir(&config.dispatch.clone_root, home, &t.repo),
            false,
        ),
    };
    path.join(".git").exists().then_some((path, own))
}

fn shown(path: &Path, home: &Path) -> String {
    gitoodo_core::checkouts::display_path(path, home)
}

fn undo_store() -> std::sync::MutexGuard<'static, BTreeMap<String, Stash>> {
    UNDO.lock().unwrap_or_else(PoisonError::into_inner)
}

fn new_undo_id() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("remove-{n}")
}

fn worker_accounts(config: &Config) -> BTreeSet<String> {
    config.orchestrator_accounts.values().cloned().collect()
}

fn lease_dir() -> Option<PathBuf> {
    gitoodo_core::paths::state_dir().ok()
}

fn load_leases(dir: Option<&Path>) -> LeaseStore {
    dir.and_then(|d| LeaseStore::load(&lease::file_path(d)).ok())
        .unwrap_or_default()
}

fn worktree_root(config: &Config, home: &Path) -> PathBuf {
    worktree::expand_home(&config.dispatch.worktree_root, home)
}

pub(crate) fn preview_in(
    state: &AppState,
    leases: Option<&Path>,
    home: &Path,
    targets: &[RepoTarget],
) -> Result<Vec<RemovePreview>, CmdError> {
    let config = orchestration(state)?;
    let store = load_leases(leases);
    let root = worktree_root(&config, home);
    let workers = worker_accounts(&config);
    Ok(targets
        .iter()
        .map(|t| RemovePreview {
            account: t.account.clone(),
            repo: t.repo.clone(),
            rule: config.states(&t.account).get(&t.repo).copied(),
            running: repo_remove::leases_of(&store, &t.account, &t.repo).len(),
            worktrees: worktrees_of(&root, &t.account, &t.repo).len(),
            copy: copy_of(state, &config, home, t).map(|(path, own)| CopyPreview {
                path: shown(&path, home),
                own,
            }),
            worker_account: workers.contains(&t.account),
        })
        .collect())
}

pub(crate) fn remove_in(
    state: &AppState,
    leases: Option<&Path>,
    home: &Path,
    targets: &[RepoTarget],
    clean: bool,
) -> Result<RemoveOutcome, CmdError> {
    let (rules, config, copies) = {
        let _guard = CONFIG_WRITE.lock().unwrap_or_else(PoisonError::into_inner);
        let mut config = orchestration(state)?;
        // Resolved before the rule goes: it may hold the repo's own path.
        let copies: Vec<(RepoTarget, PathBuf)> = if clean {
            targets
                .iter()
                .filter_map(|t| copy_of(state, &config, home, t).map(|(p, _)| (t.clone(), p)))
                .collect()
        } else {
            Vec::new()
        };
        let rules: Vec<RepoConfig> = targets
            .iter()
            .filter_map(|t| repo_remove::forget_rule(&mut config, &t.account, &t.repo))
            .collect();
        if !rules.is_empty() {
            config.save(state.dir()).map_err(CmdError::Store)?;
        }
        (rules, config, copies)
    };
    let switched_off = state.update(|settings| {
        let mut added = Vec::new();
        for t in targets {
            let entry = WatchedRepo {
                account_id: t.account.clone(),
                full_name: t.repo.clone(),
            };
            if !settings.disabled_repos.contains(&entry) {
                settings.disabled_repos.push(entry.clone());
                added.push(entry);
            }
        }
        Ok(added)
    })?;
    let root = worktree_root(&config, home);
    let removed = targets
        .iter()
        .map(|t| {
            let released = leases.map_or(LeaseRelease::Failed, |dir| {
                repo_remove::release_leases_in(dir, &t.account, &t.repo)
            });
            let worktrees = clean.then(|| {
                let busy = repo_remove::leases_of(&load_leases(leases), &t.account, &t.repo);
                let base = rules
                    .iter()
                    .find(|r| r.account_id == t.account && r.full_name == t.repo)
                    .and_then(|r| r.integration_branch.as_deref())
                    .filter(|branch| !branch.trim().is_empty())
                    .unwrap_or(&config.dispatch.base_branch);
                let scope = WorktreeScope {
                    root: &root,
                    prefix: &config.dispatch.branch_prefix,
                    base: base.trim(),
                };
                clean_worktrees(&scope, &t.account, &t.repo, &busy)
            });
            tracing::info!(
                event = "repo.removed",
                account = %t.account,
                repo = %t.repo,
                leases = ?released,
                worktrees_removed = worktrees.as_ref().map_or(0, |w| w.removed),
                "repo removed from Gitoodo"
            );
            Removed {
                account: t.account.clone(),
                repo: t.repo.clone(),
                leases: released,
                worktrees,
            }
        })
        .collect();
    let undo = (!rules.is_empty() || !switched_off.is_empty()).then(|| {
        let id = new_undo_id();
        let mut stash = undo_store();
        stash.retain(|_, s| s.at.elapsed() < UNDO_FOR);
        stash.insert(
            id.clone(),
            Stash {
                at: Instant::now(),
                rules,
                switched_off,
            },
        );
        id
    });
    let local = (!copies.is_empty()).then(|| {
        let id = new_undo_id();
        let mut waiting = LOCAL.lock().unwrap_or_else(PoisonError::into_inner);
        waiting.retain(|_, (at, _)| at.elapsed() < UNDO_FOR);
        waiting.insert(id.clone(), (Instant::now(), copies));
        id
    });
    Ok(RemoveOutcome {
        removed,
        local,
        undo,
    })
}

/// Puts back what removal `id` changed. `false` when it expired or was undone already.
pub(crate) fn undo_in(state: &AppState, id: &str) -> Result<bool, CmdError> {
    let Some(stash) = undo_store()
        .remove(id)
        .filter(|s| s.at.elapsed() < UNDO_FOR)
    else {
        return Ok(false);
    };
    if !stash.rules.is_empty() {
        let _guard = CONFIG_WRITE.lock().unwrap_or_else(PoisonError::into_inner);
        let mut config = orchestration(state)?;
        for rule in stash.rules {
            repo_remove::restore_rule(&mut config, rule);
        }
        config.save(state.dir()).map_err(CmdError::Store)?;
    }
    state.update(|settings| {
        settings
            .disabled_repos
            .retain(|r| !stash.switched_off.contains(r));
        Ok(())
    })?;
    tracing::info!(event = "repo.removal_undone", "repo removal undone");
    Ok(true)
}

/// What removing `targets` would affect (running work, worktrees, worker accounts).
#[tauri::command]
pub fn repo_remove_preview(
    state: State<'_, AppState>,
    targets: Vec<RepoTarget>,
) -> Result<Vec<RemovePreview>, CmdError> {
    preview_in(
        &state,
        lease_dir().as_deref(),
        &crate::copies::home(),
        &targets,
    )
}

/// Removes `targets` from Gitoodo; with `clean_worktrees` also Gitoodo's own worktrees of them.
#[tauri::command]
pub fn remove_repos(
    app: AppHandle,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    targets: Vec<RepoTarget>,
    clean_worktrees: bool,
) -> Result<RemoveOutcome, CmdError> {
    let out = remove_in(
        &state,
        lease_dir().as_deref(),
        &crate::copies::home(),
        &targets,
        clean_worktrees,
    )?;
    hub.settings_saved(&app, false);
    Ok(out)
}

/// How the local files of one removed repo went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LocalResult {
    pub account: String,
    pub repo: String,
    pub files: LocalFiles,
}

pub(crate) fn remove_local_in(
    config: &Config,
    home: &Path,
    state_dir: Option<&Path>,
    id: &str,
    keep: &[RepoTarget],
    trash: impl Fn(&Path) -> Result<(), String>,
) -> Vec<LocalResult> {
    let Some((_, copies)) = LOCAL
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(id)
    else {
        return Vec::new();
    };
    let roots: Vec<PathBuf> = std::iter::once(&config.dispatch.clone_root)
        .chain(&config.dispatch.projects_folders)
        .map(|f| worktree::expand_home(f, home))
        .collect();
    let protected = Protected {
        home,
        roots: &roots,
        state_dir,
    };
    let snapshots = state_dir.map(|d| d.join("interview-snapshots"));
    copies
        .into_iter()
        .filter(|(t, _)| !keep.contains(t))
        .map(|(t, path)| {
            let files = repo_remove::remove_local_files(
                Some(&path),
                snapshots.as_deref(),
                &protected,
                &trash,
            );
            tracing::info!(
                event = "repo.local_files_removed",
                account = %t.account,
                repo = %t.repo,
                result = ?std::mem::discriminant(&files),
                "local files of a removed repo"
            );
            LocalResult {
                account: t.account,
                repo: t.repo,
                files,
            }
        })
        .collect()
}

/// Puts the working copies of removal `id` in the trash, except those of `keep` (repos whose
/// delete on the forge failed, so nothing is lost there), and drops Gitoodo's caches of them.
#[tauri::command]
pub async fn remove_local_files(
    state: State<'_, AppState>,
    id: String,
    keep: Vec<RepoTarget>,
) -> Result<Vec<LocalResult>, CmdError> {
    let config = orchestration(&state)?;
    let home = crate::copies::home();
    tauri::async_runtime::spawn_blocking(move || {
        remove_local_in(
            &config,
            &home,
            lease_dir().as_deref(),
            &id,
            &keep,
            repo_remove::to_trash,
        )
    })
    .await
    .map_err(|_| CmdError::Steering {
        reason: "local_files",
        message: "removing the local files stopped".into(),
    })
}

/// Undoes removal `id`; `false` when that is no longer possible.
#[tauri::command]
pub fn undo_repo_removal(
    app: AppHandle,
    state: State<'_, AppState>,
    hub: State<'_, SyncHub>,
    id: String,
) -> Result<bool, CmdError> {
    let undone = undo_in(&state, &id)?;
    if undone {
        hub.settings_saved(&app, false);
    }
    Ok(undone)
}

/// The forge's answer on deleting one repo, or why it could not be asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeleteCheckResult {
    pub account: String,
    pub repo: String,
    /// The forge family, so the dialog can name its rights and trash.
    pub forge: Option<gitoodo_core::model::ForgeKind>,
    pub check: Option<DeleteCheck>,
    /// Error kind (as in [`CmdError`]) when the forge could not be asked.
    pub error: Option<String>,
    pub worker_account: bool,
}

/// How deleting one repo on its forge ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeleteResult {
    pub account: String,
    pub repo: String,
    pub outcome: DeleteOutcome,
}

fn error_kind(err: &CmdError) -> String {
    err.kind().to_owned()
}

/// Who carries out the rights check and the delete: the account's forge, or in the test build
/// the fixture forge in memory (#1178).
enum Deleter {
    Forge(RepoDeleter),
    #[cfg(feature = "test-access")]
    Fixture(crate::test_access::FixtureDeleter),
}

impl Deleter {
    async fn check(&self, full_name: &str) -> Result<DeleteCheck, gitoodo_core::forge::ForgeError> {
        match self {
            Self::Forge(d) => d.check(full_name).await,
            #[cfg(feature = "test-access")]
            Self::Fixture(d) => d.check(full_name).await,
        }
    }

    async fn delete(
        &self,
        full_name: &str,
        confirmation: Option<&repo_delete::Confirmation>,
    ) -> DeleteOutcome {
        match self {
            Self::Forge(d) => d.delete(full_name, confirmation).await,
            #[cfg(feature = "test-access")]
            Self::Fixture(d) => d.delete(full_name, confirmation).await,
        }
    }
}

/// The deleter of `account` with its own keychain token, or why there is none. A worker
/// account is refused before its token is read. The test build never reaches a forge off this
/// machine: the fixture account deletes in memory, other hosts are refused.
fn deleter_for(
    state: &AppState,
    accounts: &Accounts,
    workers: &BTreeSet<String>,
    account: &str,
) -> Result<(Deleter, gitoodo_core::model::ForgeKind), CmdError> {
    if workers.contains(account) {
        return Err(CmdError::Steering {
            reason: "worker_account",
            message: "the worker account never deletes repositories".into(),
        });
    }
    let config = state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .ok_or(CmdError::UnknownAccount)?;
    #[cfg(feature = "test-access")]
    if let Some(fixture) = crate::test_access::repo_deleter(config.kind, &config.base_url)? {
        return Ok((Deleter::Fixture(fixture), config.kind));
    }
    let token = accounts.token(&config).map_err(CmdError::Keychain)?;
    let deleter =
        RepoDeleter::new(config.kind, &config.base_url, token.expose()).map_err(map_forge)?;
    Ok((Deleter::Forge(deleter), config.kind))
}

/// Asks each forge whether the connected account may delete the repo (scope, role, trash).
/// Reads only.
#[tauri::command]
pub async fn check_repo_delete(
    state: State<'_, AppState>,
    accounts: State<'_, Accounts>,
    targets: Vec<RepoTarget>,
) -> Result<Vec<DeleteCheckResult>, CmdError> {
    let workers = worker_accounts(&orchestration(&state)?);
    let mut out = Vec::with_capacity(targets.len());
    for t in targets {
        let worker_account = workers.contains(&t.account);
        let mut result = DeleteCheckResult {
            account: t.account.clone(),
            repo: t.repo.clone(),
            forge: None,
            check: None,
            error: None,
            worker_account,
        };
        match deleter_for(&state, &accounts, &workers, &t.account) {
            Ok((deleter, kind)) => {
                result.forge = Some(kind);
                match deleter.check(&t.repo).await {
                    Ok(check) => result.check = Some(check),
                    Err(err) => result.error = Some(error_kind(&map_forge(err))),
                }
            }
            Err(err) => result.error = Some(error_kind(&err)),
        }
        out.push(result);
    }
    Ok(out)
}

/// Deletes `targets` on their forges for good, after the typed confirmation `typed` (the full
/// name for one repo, the count or "löschen" for several) is checked again here. Without it
/// nothing is sent. Each attempt goes to the audit trail and the forge write log.
#[tauri::command]
pub async fn delete_repos_on_forge(
    state: State<'_, AppState>,
    accounts: State<'_, Accounts>,
    targets: Vec<RepoTarget>,
    typed: String,
) -> Result<Vec<DeleteResult>, CmdError> {
    let names: Vec<String> = targets.iter().map(|t| t.repo.clone()).collect();
    let confirmation = repo_delete::confirm(&typed, &names);
    let workers = worker_accounts(&orchestration(&state)?);
    let log_dir = lease_dir();
    let mut out = Vec::with_capacity(targets.len());
    for t in targets {
        let outcome = match (
            &confirmation,
            deleter_for(&state, &accounts, &workers, &t.account),
        ) {
            (None, _) => DeleteOutcome::NotConfirmed,
            (Some(_), Err(CmdError::Steering { .. })) => DeleteOutcome::WorkerAccount,
            (Some(_), Err(CmdError::TokenRejected)) => DeleteOutcome::TokenRejected,
            (Some(_), Err(err)) => DeleteOutcome::Failed {
                category: error_kind(&err),
            },
            (Some(_), Ok((deleter, _))) => deleter.delete(&t.repo, confirmation.as_ref()).await,
        };
        let deleted = matches!(outcome, DeleteOutcome::Deleted { .. });
        tracing::info!(
            target: logging::AUDIT_TARGET,
            event = "repo.deleted_on_forge",
            account = %t.account,
            repo = %t.repo,
            result = outcome.name(),
            "repository delete on the forge"
        );
        if let Some(dir) = &log_dir {
            record_in(
                dir,
                &WriteRecord::new(
                    &t.repo,
                    None,
                    "delete_repo",
                    None,
                    "repo_remove_dialog",
                    deleted,
                ),
            );
        }
        out.push(DeleteResult {
            account: t.account,
            repo: t.repo,
            outcome,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::orchestration::dispatch::lease::WorktreeLease;

    fn target(account: &str, repo: &str) -> RepoTarget {
        RepoTarget {
            account: account.into(),
            repo: repo.into(),
        }
    }

    fn lease(work: &str) -> WorktreeLease {
        WorktreeLease {
            work: work.into(),
            host: "local".into(),
            worker: "w".into(),
            branch: "gitoodo/1-x".into(),
            worktree: "/w/1".into(),
            acquired_at: 0,
            renewed_at: 0,
            expires_at: 0,
            run_id: String::new(),
            owner: None,
        }
    }

    struct World {
        _tmp: tempfile::TempDir,
        state: AppState,
        leases: PathBuf,
        home: PathBuf,
    }

    fn world() -> World {
        let tmp = tempfile::tempdir().unwrap();
        let config_dir = tmp.path().join("config");
        let leases = tmp.path().join("state");
        let home = tmp.path().join("home");
        for dir in [&config_dir, &leases, &home] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let mut config = Config::default();
        config.set_state("a1", "o/app", RepoState::Active);
        config.set_state("a1", "o/lib", RepoState::Paused);
        config.save(&config_dir).unwrap();
        let mut store = LeaseStore::default();
        for issue in ["a1/o/app#1", "a1/o/app#2", "a1/o/lib#3"] {
            store.acquire(lease(issue), 0, 100, 1800).unwrap();
        }
        store.save(&lease::file_path(&leases)).unwrap();
        World {
            state: AppState::load(config_dir).unwrap(),
            _tmp: tmp,
            leases,
            home,
        }
    }

    #[test]
    fn removing_cleans_orchestration_leases_and_switches_the_repo_off() {
        let w = world();
        let targets = [target("a1", "o/app")];
        let preview = preview_in(&w.state, Some(&w.leases), &w.home, &targets).unwrap();
        assert_eq!(preview[0].rule, Some(RepoState::Active));
        assert_eq!(preview[0].running, 2);
        assert!(!preview[0].worker_account);

        let out = remove_in(&w.state, Some(&w.leases), &w.home, &targets, true).unwrap();
        assert_eq!(out.removed[0].leases, LeaseRelease::Released { count: 2 });
        assert_eq!(out.removed[0].worktrees, Some(WorktreeCleanup::default()));
        let config = orchestration(&w.state).unwrap();
        assert!(!config.states("a1").contains_key("o/app"));
        assert_eq!(config.states("a1").get("o/lib"), Some(&RepoState::Paused));
        let left = LeaseStore::load(&lease::file_path(&w.leases)).unwrap();
        assert_eq!(
            left.iter().map(|l| l.work.as_str()).collect::<Vec<_>>(),
            ["a1/o/lib#3"]
        );
        let off = w.state.snapshot().disabled_repos;
        assert_eq!(off.len(), 1);
        assert_eq!(off[0].full_name, "o/app");

        // Undo brings the rule back and switches the repo on again, once.
        let id = out.undo.unwrap();
        assert!(undo_in(&w.state, &id).unwrap());
        assert!(!undo_in(&w.state, &id).unwrap());
        let config = orchestration(&w.state).unwrap();
        assert_eq!(config.states("a1").get("o/app"), Some(&RepoState::Active));
        assert!(w.state.snapshot().disabled_repos.is_empty());
    }

    #[test]
    fn removing_with_the_files_puts_the_clone_in_the_trash_unless_kept() {
        let w = world();
        let app = w.home.join("gitoodo/repos/o/app/.git");
        let lib = w.home.join("gitoodo/repos/o/lib/.git");
        for dir in [&app, &lib] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let targets = [target("a1", "o/app"), target("a1", "o/lib")];
        let preview = preview_in(&w.state, Some(&w.leases), &w.home, &targets).unwrap();
        assert_eq!(
            preview[0].copy,
            Some(CopyPreview {
                path: "~/gitoodo/repos/o/app".into(),
                own: false
            })
        );
        let out = remove_in(&w.state, Some(&w.leases), &w.home, &targets, true).unwrap();
        let id = out.local.unwrap();
        let config = orchestration(&w.state).unwrap();
        let trashed = std::sync::Mutex::new(Vec::new());
        let results = remove_local_in(&config, &w.home, Some(&w.leases), &id, &targets[1..], |d| {
            trashed.lock().unwrap().push(d.to_path_buf());
            std::fs::remove_dir_all(d).map_err(|e| e.to_string())
        });
        assert_eq!(results.len(), 1, "the kept repo is left alone");
        assert_eq!(
            results[0].files,
            LocalFiles::Trashed {
                path: "~/gitoodo/repos/o/app".into()
            }
        );
        assert!(!w.home.join("gitoodo/repos/o/app").exists());
        assert!(lib.exists());
        // Taken once.
        assert!(remove_local_in(&config, &w.home, None, &id, &[], |_| Ok(())).is_empty());
        // Without the choice no files are handed over.
        let out = remove_in(&w.state, Some(&w.leases), &w.home, &targets[1..], false).unwrap();
        assert!(out.local.is_none());
    }

    #[test]
    fn an_observed_repo_that_is_already_off_has_nothing_to_undo() {
        let w = world();
        let targets = [target("a1", "o/other")];
        w.state
            .update(|s| {
                s.disabled_repos.push(WatchedRepo {
                    account_id: "a1".into(),
                    full_name: "o/other".into(),
                });
                Ok(())
            })
            .unwrap();
        let out = remove_in(&w.state, Some(&w.leases), &w.home, &targets, false).unwrap();
        assert!(out.undo.is_none());
        assert_eq!(out.removed[0].worktrees, None);
        assert_eq!(w.state.snapshot().disabled_repos.len(), 1);
    }

    /// #1178: in the test build the rights check and the delete of the fixture account run on
    /// the fixture forge in memory; an account on a remote host is refused before its token is
    /// read, so nothing leaves the machine.
    #[cfg(feature = "test-access")]
    #[tokio::test]
    async fn the_test_build_deletes_on_the_fixture_forge_only() {
        use crate::test_access::{FIXTURE_ACCOUNT_ID, fixture_account};
        let w = world();
        w.state
            .update(|s| {
                s.accounts.push(fixture_account());
                s.accounts.push(gitoodo_core::store::AccountConfig {
                    id: "acc-remote".into(),
                    base_url: "https://git.kiezwerk.dev".into(),
                    ..fixture_account()
                });
                Ok(())
            })
            .unwrap();
        let accounts = crate::test_access::accounts();
        let none = BTreeSet::new();

        let (deleter, _) = deleter_for(&w.state, &accounts, &none, FIXTURE_ACCOUNT_ID).unwrap();
        assert!(matches!(deleter, Deleter::Fixture(_)));
        let repo = "fixture/demo";
        assert!(!deleter.check(repo).await.unwrap().not_found);
        let confirmation = repo_delete::confirm(repo, &[repo.to_owned()]);
        assert_eq!(
            deleter.delete(repo, confirmation.as_ref()).await,
            DeleteOutcome::Deleted { pending: false }
        );
        assert!(deleter.check(repo).await.unwrap().not_found);

        let refused = deleter_for(&w.state, &accounts, &none, "acc-remote").err();
        assert!(matches!(refused, Some(CmdError::ForgeFailure(_))));
    }

    #[test]
    fn the_worker_account_is_never_used_to_delete() {
        let w = world();
        let accounts = Accounts::new(
            std::sync::Arc::new(gitoodo_core::secrets::MemoryStore::new()),
            std::sync::Arc::new(|_, _, _| Err(gitoodo_core::forge::ForgeError::Unauthorized)),
        );
        let workers: BTreeSet<String> = ["bot".to_owned()].into();
        let refused = deleter_for(&w.state, &accounts, &workers, "bot").err();
        assert!(matches!(
            refused,
            Some(CmdError::Steering {
                reason: "worker_account",
                ..
            })
        ));
    }
}
