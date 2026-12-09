//! Repo setup commands (#399): plan and apply the recommended profile for a new project or an
//! existing repo. The plan and every forge call live in `gitoodo_core::repo_setup`; this layer
//! only turns the frontend's choice into a target and a profile. Tokens never leave the core.
//!
//! A new project may bring its local folder (#1653): an empty or missing folder is cloned into,
//! a folder with files becomes the first push ([`gitoodo_core::project_folder`]). With
//! `activate`, the repository is then turned on in Gitoodo with that folder as its working copy.

use crate::accounts::{Accounts, map_forge};
use crate::answer::adapter_of;
use crate::commands::AppState;
use crate::copies::home;
use crate::error::CmdError;
use crate::labels::{CONFIG_WRITE, orchestration};
use crate::orchestrator::{cli, error};
use crate::repo_prepare::owner_grant;
use gitoodo_core::forge::setup::NewRepo;
use gitoodo_core::model::{ForgeKind, Repo};
use gitoodo_core::orchestration::acting::write_account;
use gitoodo_core::orchestration::config::{Backlog, RepoState};
use gitoodo_core::orchestration::dispatch::worktree::expand_home;
use gitoodo_core::orchestration::prepare::{GrantAccess, OwnerGrant};
use gitoodo_core::project_folder::{self, Author, Destination, FolderCheck};
use gitoodo_core::repo_clone;
use gitoodo_core::repo_setup::{
    self, LocalFailure, LocalStep, Plan, SetupProfile, Step, StepKind, StepResult, Target,
};
use gitoodo_core::secrets::Token;
use gitoodo_core::store::AccountConfig;
use gitoodo_core::worker_pr::{push_username, remote_url};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use tauri::{Manager, State};

/// What the frontend sends for a repo that is to be created.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct NewProject {
    pub private: bool,
    /// The local folder (#1653): cloned into when missing or empty, pushed when it has files.
    #[serde(default)]
    pub folder: Option<String>,
    /// The person confirmed the secret-looking files the folder check named.
    #[serde(default)]
    pub allow_secrets: bool,
    /// Turn the new repository on in Gitoodo afterwards, `paused` or `active`.
    #[serde(default)]
    pub activate: Option<RepoState>,
    /// The branch the new repository starts with and Gitoodo works against; absent or blank is
    /// [`DEFAULT_BRANCH`] (#2714).
    #[serde(default)]
    pub branch: Option<String>,
}

/// The branch a new repository starts with when the person chose none.
const DEFAULT_BRANCH: &str = "main";

/// The branch name the person chose for a new repository, or [`DEFAULT_BRANCH`]; `None` when the
/// name cannot be a branch by git's rules (`git check-ref-format --branch`), checked before
/// anything is created.
fn branch_of(new: Option<&NewProject>) -> Option<String> {
    let name = new
        .and_then(|n| n.branch.as_deref())
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .unwrap_or(DEFAULT_BRANCH);
    valid_branch(name).then(|| name.to_owned())
}

/// `name` is a valid branch name: every `/`-separated component is non-empty, does not start with
/// `.` and does not end in `.lock`; the whole name has no `..`, `@{`, whitespace, control
/// character or any of `~^:?*[\`, does not end in `.`, is not `@` or `HEAD` and does not start
/// with `-`.
fn valid_branch(name: &str) -> bool {
    !name.starts_with('-')
        && name != "@"
        && name != "HEAD"
        && !name.ends_with('.')
        && !name.contains("..")
        && !name.contains("@{")
        && !name
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "~^:?*[\\".contains(c))
        && name
            .split('/')
            .all(|part| !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock"))
}

/// The chosen folder as a path (`~` expanded); `None` for no or a blank choice.
fn folder_of(new: Option<&NewProject>) -> Option<PathBuf> {
    new.and_then(|n| n.folder.as_deref())
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| expand_home(p, &home()))
}

/// The recommended profile with the repository's target branch, merge style and label catalogue,
/// and the separate merge account of `account`'s forge host that needs write access (#380).
fn profile_of(
    state: &AppState,
    account: &str,
    repo: &str,
    create: Option<&NewProject>,
    ci: bool,
) -> Result<SetupProfile, CmdError> {
    let config = orchestration(state)?;
    // A new repository starts with the branch the person chose; an existing one uses its own
    // target branch setting, empty following the forge's default (#2714).
    let (base, release) = match create {
        Some(_) => (
            branch_of(create)
                .ok_or_else(|| CmdError::ForgeFailure("invalid branch name".to_owned()))?,
            None,
        ),
        None => {
            let own = config.repo(account, repo);
            (
                gitoodo_core::repo_branches::configured_integration(&config, account, repo)
                    .map(str::to_owned)
                    .unwrap_or_default(),
                own.and_then(|r| r.release_branch.clone()),
            )
        }
    };
    let mut profile =
        SetupProfile::recommended(&base, release.as_deref(), config.profile.catalog());
    // The readiness checklist judges the dispatcher's merge style, so the setup allows that one.
    profile.merge_method = config.dispatch.merge_method;
    profile.ci_workflow = ci;
    profile.runner_label = config.dispatch.runner_label();
    let accounts = state.snapshot().accounts;
    profile.merge_login =
        merge_account(&config, &accounts, account).map(|worker| worker.login.clone());
    // The person's own sessions merge with `account` itself (#2528).
    profile.own_login = accounts
        .iter()
        .find(|a| a.id == account)
        .map(|a| a.login.clone())
        .filter(|login| !login.is_empty());
    Ok(profile)
}

/// The account the orchestrator pushes and merges with for repos of `account`, when it is a
/// separate one (the worker account); `None` when it works as `account` itself.
fn merge_account<'a>(
    config: &gitoodo_core::orchestration::config::Config,
    accounts: &'a [AccountConfig],
    account: &str,
) -> Option<&'a AccountConfig> {
    let own = accounts.iter().find(|a| a.id == account)?;
    write_account(config, accounts, account).filter(|w| {
        w.id != account && !w.login.is_empty() && !w.login.eq_ignore_ascii_case(&own.login)
    })
}

/// How `account` gives the separate merge account access: its own token adds it as a
/// collaborator (GitLab: member); on GitHub the merge account's token accepts the invitation.
fn grant_of(
    accounts: &Accounts,
    state: &AppState,
    account: &str,
) -> Result<Option<OwnerGrant>, CmdError> {
    let config = orchestration(state)?;
    let all = state.snapshot().accounts;
    let Some(worker) = merge_account(&config, &all, account) else {
        return Ok(None);
    };
    let person = all
        .iter()
        .find(|a| a.id == account)
        .ok_or(CmdError::UnknownAccount)?;
    owner_grant(accounts, person, worker).map(Some)
}

fn account_of(state: &AppState, account: &str) -> Result<(ForgeKind, String), CmdError> {
    state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .map(|a| (a.kind, a.login))
        .ok_or(CmdError::UnknownAccount)
}

/// The forge address of `account`, for [`rewrite_links`].
fn base_of(state: &AppState, account: &str) -> Option<String> {
    state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .map(|a| a.base_url)
}

/// The forge reports links from its own `ROOT_URL`; the person reaches it through the account's
/// address, so the plan's and the results' links (pull requests, settings pages) use that.
fn rewrite(link: &mut Option<String>, base: &str) {
    if let Some(url) = link.as_mut()
        && let Ok(moved) = gitoodo_core::forge::url::rewrite_origin(url, base)
    {
        *url = moved;
    }
}

fn rewrite_plan(plan: &mut Plan, base: Option<&str>) {
    let Some(base) = base else { return };
    for skip in &mut plan.skipped {
        rewrite(&mut skip.url, base);
    }
}

fn rewrite_results(results: &mut [StepResult], base: Option<&str>) {
    let Some(base) = base else { return };
    for result in results {
        rewrite(&mut result.settings_url, base);
        if let Some(pull) = result.pull.as_mut() {
            let mut url = Some(std::mem::take(&mut pull.url));
            rewrite(&mut url, base);
            pull.url = url.unwrap_or_default();
        }
    }
}

/// One path segment a forge accepts as a repo or owner name.
fn valid_segment(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name.len() <= 100
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// The core target for `repo` (full name). A new project is created in the token's own account
/// when its owner is `login`, otherwise in that organisation or group.
fn target_of(
    repo: &str,
    create: Option<&NewProject>,
    login: &str,
    base_branch: &str,
) -> Result<Target, CmdError> {
    let invalid = || CmdError::ForgeFailure("invalid repository name".to_owned());
    let (owner, name) = repo.rsplit_once('/').ok_or_else(invalid)?;
    if !valid_segment(name) || owner.split('/').any(|part| !valid_segment(part)) {
        return Err(invalid());
    }
    let create = create.map(|new| NewRepo {
        owner: (!owner.eq_ignore_ascii_case(login)).then(|| owner.to_owned()),
        name: name.to_owned(),
        private: new.private,
        default_branch: base_branch.to_owned(),
        init: true,
    });
    Ok(Target {
        full_name: repo.to_owned(),
        create,
    })
}

/// The account's forge address and login, and the token for git.
fn account_full(
    accounts: &Accounts,
    state: &AppState,
    account: &str,
) -> Result<(gitoodo_core::store::AccountConfig, Token), CmdError> {
    let found = state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .ok_or(CmdError::UnknownAccount)?;
    let token = accounts.token(&found).map_err(CmdError::ForgeFailure)?;
    Ok((found, token))
}

/// What the chosen folder means for the new repository `repo` (#1653); changes nothing.
#[tauri::command]
pub async fn project_folder_check(
    state: State<'_, AppState>,
    account: String,
    repo: String,
    path: String,
) -> Result<FolderCheck, CmdError> {
    check_folder(&state, &account, &repo, &path).await
}

/// [`project_folder_check`] for the chat's proposal card as well (#1654).
pub(crate) async fn check_folder(
    state: &AppState,
    account: &str,
    repo: &str,
    path: &str,
) -> Result<FolderCheck, CmdError> {
    let base = state
        .snapshot()
        .accounts
        .into_iter()
        .find(|a| a.id == account)
        .ok_or(CmdError::UnknownAccount)?
        .base_url;
    let dir = expand_home(path.trim(), &home());
    let repo = repo.to_owned();
    tokio::task::spawn_blocking(move || project_folder::check(&dir, &base, &repo))
        .await
        .map_err(|e| error("folder_failed", e.to_string()))
}

/// The folder a new project goes to by default: `<clone folder>/<owner>/<name>` (#1653).
#[tauri::command]
pub fn project_folder_suggest(
    state: State<'_, AppState>,
    repo: String,
) -> Result<String, CmdError> {
    let config = orchestration(&state)?;
    Ok(
        project_folder::suggested(&config.dispatch.clone_root, &home(), &repo)
            .to_string_lossy()
            .into_owned(),
    )
}

/// The steps of the folder and the activation, after the forge steps of a new repo's plan.
fn local_steps(new: &NewProject, folder: Option<&Path>) -> Vec<Step> {
    let mut steps = Vec::new();
    if let Some(dir) = folder {
        steps.push(Step::new(
            StepKind::LocalCopy,
            Some(dir.to_string_lossy().into_owned()),
        ));
    }
    if let Some(target) = new.activate {
        let state = if target == RepoState::Active {
            "active"
        } else {
            "paused"
        };
        steps.push(Step::new(StepKind::Activate, Some(state.to_owned())));
    }
    steps
}

/// The steps still missing for `repo` on `account`. With `create`, a repo that does not exist
/// yet plans as the step `create-repo`, then its folder and activation (#1653); without it, a
/// missing repo is `not_found`.
#[tauri::command]
pub async fn repo_setup_plan(
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    create: Option<NewProject>,
    ci: bool,
) -> Result<Plan, CmdError> {
    plan_project(&accounts, &state, &account, &repo, create.as_ref(), ci).await
}

/// [`repo_setup_plan`], shared with the chat's proposal card (#1654).
pub(crate) async fn plan_project(
    accounts: &Accounts,
    state: &AppState,
    account: &str,
    repo: &str,
    create: Option<&NewProject>,
    ci: bool,
) -> Result<Plan, CmdError> {
    let adapter = adapter_of(accounts, state, account)?;
    let (kind, login) = account_of(state, account)?;
    let profile = profile_of(state, account, repo, create, ci)?;
    let target = target_of(repo, create, &login, &profile.base_branch)?;
    let mut plan = repo_setup::plan(adapter.as_ref(), kind, &target, &profile)
        .await
        .map_err(map_forge)?;
    rewrite_plan(&mut plan, base_of(state, account).as_deref());
    // Also for a repo that exists already (a rerun after a failed push, a taken name): the run
    // fills or clones its folder and turns it on all the same, so the plan says so.
    if let Some(new) = create {
        plan.steps
            .extend(local_steps(new, folder_of(Some(new)).as_deref()));
    }
    Ok(plan)
}

/// The folder step with the account's token; the token stays in this process.
struct Folder {
    dir: PathBuf,
    fills: bool,
    url: String,
    base_url: String,
    full_name: String,
    branch: String,
    user: String,
    token: Token,
    askpass: PathBuf,
    author: Author,
    allow_secrets: bool,
}

fn failure(code: &str, message: String) -> LocalFailure {
    LocalFailure {
        code: code.to_owned(),
        message,
    }
}

#[async_trait::async_trait]
impl LocalStep for Folder {
    fn fills(&self) -> bool {
        self.fills
    }

    async fn run(&self, _: &Repo) -> Result<(), LocalFailure> {
        if self.fills {
            let to = Destination {
                url: &self.url,
                base_url: &self.base_url,
                full_name: &self.full_name,
                branch: &self.branch,
            };
            let login = (self.user.as_str(), &self.token, self.askpass.as_path());
            return project_folder::publish(
                &self.dir,
                &to,
                login,
                &self.author,
                self.allow_secrets,
            )
            .await
            .map_err(|e| failure(e.code(), e.message()));
        }
        let (dir, base, name) = (
            self.dir.clone(),
            self.base_url.clone(),
            self.full_name.clone(),
        );
        let found = tokio::task::spawn_blocking(move || {
            repo_clone::decide(&repo_clone::inspect(&dir), &base, &name)
        })
        .await
        .map_err(|e| failure("clone_failed", e.to_string()))?;
        match found {
            repo_clone::CloneState::Ready => Ok(()),
            repo_clone::CloneState::Missing => {
                repo_clone::clone(&self.url, &self.dir, &self.user, &self.token, &self.askpass)
                    .await
                    .map_err(|e| failure("clone_failed", e.to_string()))
            }
            _ => Err(failure(
                "clone_exists",
                self.dir.to_string_lossy().into_owned(),
            )),
        }
    }
}

/// The address the first commit names when git has no author configured: the account's login
/// at the forge's no-reply host.
fn author_of(login: &str, base_url: &str) -> Author {
    let host = url::Url::parse(base_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_owned))
        .unwrap_or_else(|| "localhost".to_owned());
    let host = host.strip_prefix("api.").unwrap_or(&host).to_owned();
    Author {
        name: login.to_owned(),
        email: format!("{login}@users.noreply.{host}"),
    }
}

/// Turns the repo on with its folder as working copy (#1653), like `adopt_repo`.
fn activate(
    app: &tauri::AppHandle,
    state: &AppState,
    account: &str,
    repo: &str,
    target: RepoState,
    folder: Option<&Path>,
) -> StepResult {
    let outcome = (|| {
        let _guard = CONFIG_WRITE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut config = orchestration(state)?;
        config.adopt(account, repo, target, Backlog::Ask);
        if let Some(dir) = folder {
            config.set_local_path(account, repo, Some(&dir.to_string_lossy()));
        }
        config.save(state.dir()).map_err(CmdError::Store)
    })();
    if outcome.is_ok() {
        app.state::<crate::sync::SyncHub>().republish(app);
        crate::service_access::nudge_classifier();
    }
    StepResult {
        kind: StepKind::Activate,
        done: outcome.is_ok(),
        error: outcome.as_ref().err().map(|_| "store".to_owned()),
        missing_permission: None,
        message: outcome.err().map(|e| e.to_string()),
        skipped: None,
        pull: None,
        settings_url: None,
    }
}

/// Plans again and runs every missing step; each result names its error and missing permission.
/// Running it twice is safe: the second run finds only what is still missing. A new project's
/// folder is checked first: a refused folder stops before anything is created.
#[tauri::command]
pub async fn repo_setup_apply(
    app: tauri::AppHandle,
    accounts: State<'_, Accounts>,
    state: State<'_, AppState>,
    account: String,
    repo: String,
    create: Option<NewProject>,
    ci: bool,
) -> Result<Vec<StepResult>, CmdError> {
    create_project(
        &app,
        &accounts,
        &state,
        &account,
        &repo,
        create.as_ref(),
        ci,
    )
    .await
}

/// [`repo_setup_apply`], shared with the chat's `create_repo` proposal (#1654): the same checks,
/// steps and activation as the app's "New project".
pub(crate) async fn create_project(
    app: &tauri::AppHandle,
    accounts: &Accounts,
    state: &AppState,
    account: &str,
    repo: &str,
    create: Option<&NewProject>,
    ci: bool,
) -> Result<Vec<StepResult>, CmdError> {
    let adapter = adapter_of(accounts, state, account)?;
    let (kind, login) = account_of(state, account)?;
    let profile = profile_of(state, account, repo, create, ci)?;
    let mut target = target_of(repo, create, &login, &profile.base_branch)?;
    let folder = folder_of(create);
    let local = match &folder {
        Some(dir) => {
            let (found, token) = account_full(accounts, state, account)?;
            let (probe, base, name) = (dir.clone(), found.base_url.clone(), repo.to_owned());
            let checked =
                tokio::task::spawn_blocking(move || project_folder::check(&probe, &base, &name))
                    .await
                    .map_err(|e| error("folder_failed", e.to_string()))?;
            let fills = match checked {
                FolderCheck::Clone => false,
                FolderCheck::Publish { .. } => true,
                FolderCheck::Refused { reason, .. } => {
                    return Err(error(
                        "folder_refused",
                        serde_json::to_value(reason)
                            .ok()
                            .and_then(|v| v.as_str().map(str::to_owned))
                            .unwrap_or_default(),
                    ));
                }
            };
            if let Some(new) = target.create.as_mut() {
                new.init = !fills;
            }
            Some(Folder {
                dir: dir.clone(),
                fills,
                url: remote_url(&found.base_url, repo)
                    .map_err(|e| error("folder_failed", e.to_string()))?,
                base_url: found.base_url.clone(),
                full_name: repo.to_owned(),
                branch: profile.base_branch.clone(),
                user: push_username(found.kind, &found.login),
                author: author_of(&found.login, &found.base_url),
                token,
                askpass: cli()?,
                allow_secrets: create.is_some_and(|c| c.allow_secrets),
            })
        }
        None => None,
    };
    let grant = if profile.merge_login.is_some() {
        grant_of(accounts, state, account)?
    } else {
        None
    };
    let mut results = repo_setup::apply_with(
        adapter.as_ref(),
        kind,
        &target,
        &profile,
        local.as_ref().map(|l| l as &dyn LocalStep),
        grant.as_ref().map(|g| g as &dyn GrantAccess),
    )
    .await
    .map_err(map_forge)?;
    rewrite_results(&mut results, base_of(state, account).as_deref());
    if let Some(wanted) = create.and_then(|c| c.activate)
        && results.iter().all(StepResult::fine)
    {
        // Only these two: a new project is never left read only by this flow.
        let wanted = if wanted == RepoState::Active {
            RepoState::Active
        } else {
            RepoState::Paused
        };
        results.push(activate(
            app,
            state,
            account,
            repo,
            wanted,
            folder.as_deref(),
        ));
    }
    Ok(results)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(id: &str, login: &str) -> AccountConfig {
        AccountConfig {
            id: id.into(),
            kind: ForgeKind::Gitea,
            label: login.into(),
            base_url: "https://code.example".into(),
            login: login.into(),
        }
    }

    #[test]
    fn only_a_separate_merge_account_gets_access() {
        use gitoodo_core::orchestration::config::Config;
        let accounts = [account("me", "alice"), account("bot", "gitoodo-worker")];
        let mut config = Config::default();
        // No worker account: the orchestrator works as the user, nobody is granted anything.
        assert!(merge_account(&config, &accounts, "me").is_none());
        config.set_orchestrator_account("https://code.example", Some(&accounts[1]), &accounts);
        assert_eq!(
            merge_account(&config, &accounts, "me").map(|a| a.login.as_str()),
            Some("gitoodo-worker")
        );
        // The worker account creating a repo itself, or the same login twice: no grant.
        assert!(merge_account(&config, &accounts, "bot").is_none());
        let twice = [account("me", "alice"), account("bot", "Alice")];
        let mut config = Config::default();
        config.set_orchestrator_account("https://code.example", Some(&twice[1]), &twice);
        assert!(merge_account(&config, &twice, "me").is_none());
    }

    fn project(private: bool) -> NewProject {
        NewProject {
            private,
            folder: None,
            allow_secrets: false,
            activate: None,
            branch: None,
        }
    }

    #[test]
    fn a_new_project_starts_with_the_chosen_branch_main_when_none() {
        assert_eq!(branch_of(Some(&project(true))).as_deref(), Some("main"));
        assert_eq!(branch_of(None).as_deref(), Some("main"));
        let mut chosen = project(true);
        chosen.branch = Some("  develop ".into());
        assert_eq!(branch_of(Some(&chosen)).as_deref(), Some("develop"));
        chosen.branch = Some("release/1.x".into());
        assert_eq!(branch_of(Some(&chosen)).as_deref(), Some("release/1.x"));
        chosen.branch = Some("   ".into());
        assert_eq!(branch_of(Some(&chosen)).as_deref(), Some("main"));
        for bad in ["a b", "x..y", "-x", "a/", "a.lock", "a~1", "a:b", "@"] {
            chosen.branch = Some(bad.into());
            assert_eq!(branch_of(Some(&chosen)), None, "{bad}");
        }
    }

    /// Every path component follows git's ref rules (`git check-ref-format --branch`), so no
    /// repository is created with a branch git refuses afterwards.
    #[test]
    fn each_component_of_a_new_branch_follows_the_ref_rules() {
        let mut chosen = project(true);
        for bad in [
            "feature/.hidden",
            "a/./b",
            "a.lock/b",
            "team/x.lock/y",
            "a//b",
            "a\u{7f}b",
            "a\tb",
            "a/b.",
            "a@{1}",
            "HEAD",
            "a?b",
            "a*b",
            "a[b",
            "a\\b",
            "a^b",
        ] {
            chosen.branch = Some(bad.into());
            assert_eq!(branch_of(Some(&chosen)), None, "{bad:?}");
        }
        for good in [
            "feature/x.y",
            "release/v1.0",
            "a.lockb",
            "a@b",
            "x/y/z",
            "dev-2",
        ] {
            chosen.branch = Some(good.into());
            assert_eq!(branch_of(Some(&chosen)).as_deref(), Some(good), "{good}");
        }
    }

    #[test]
    fn new_project_in_own_account_has_no_owner() {
        let target = target_of("Me/app", Some(&project(true)), "me", "dev").unwrap();
        assert_eq!(target.full_name, "Me/app");
        let new = target.create.unwrap();
        assert_eq!(new.owner, None);
        assert_eq!(new.name, "app");
        assert!(new.private);
        assert_eq!(new.default_branch, "dev");
    }

    #[test]
    fn new_project_in_organisation_or_group_keeps_the_owner() {
        let org = target_of("team/app", Some(&project(false)), "me", "main").unwrap();
        assert_eq!(org.create.unwrap().owner.as_deref(), Some("team"));
        let group = target_of("team/sub/app", Some(&project(true)), "me", "main");
        assert_eq!(
            group.unwrap().create.unwrap().owner.as_deref(),
            Some("team/sub")
        );
    }

    #[test]
    fn the_first_commit_names_the_login_at_the_forges_no_reply_host() {
        assert_eq!(
            author_of("me", "https://api.github.com"),
            Author {
                name: "me".into(),
                email: "me@users.noreply.github.com".into()
            }
        );
        assert_eq!(
            author_of("me", "http://192.168.50.2:3300").email,
            "me@users.noreply.192.168.50.2"
        );
    }

    #[test]
    fn a_new_projects_plan_ends_with_its_folder_and_activation() {
        let mut new = project(true);
        assert!(local_steps(&new, None).is_empty());
        new.activate = Some(RepoState::Paused);
        let steps = local_steps(&new, Some(Path::new("/p/app")));
        assert_eq!(
            steps
                .iter()
                .map(|s| (s.kind, s.detail.as_deref()))
                .collect::<Vec<_>>(),
            vec![
                (StepKind::LocalCopy, Some("/p/app")),
                (StepKind::Activate, Some("paused"))
            ]
        );
        new.activate = Some(RepoState::Active);
        assert_eq!(local_steps(&new, None)[0].detail.as_deref(), Some("active"));
    }

    #[test]
    fn a_blank_folder_is_no_folder_and_a_tilde_is_the_home() {
        let mut new = project(true);
        new.folder = Some("  ".into());
        assert_eq!(folder_of(Some(&new)), None);
        new.folder = Some("~/p".into());
        assert_eq!(folder_of(Some(&new)), Some(home().join("p")));
        assert_eq!(folder_of(None), None);
    }

    #[test]
    fn links_use_the_accounts_address() {
        let mut results = vec![StepResult {
            kind: StepKind::CiWorkflow,
            done: true,
            error: None,
            missing_permission: None,
            message: None,
            skipped: None,
            pull: Some(repo_setup::ProposedPull {
                number: 7,
                url: "http://forgejo:3000/o/r/pulls/7".into(),
            }),
            settings_url: Some("http://forgejo:3000/o/r/settings".into()),
        }];
        rewrite_results(&mut results, Some("https://git.example"));
        assert_eq!(
            results[0].pull.as_ref().map(|p| p.url.as_str()),
            Some("https://git.example/o/r/pulls/7")
        );
        assert_eq!(
            results[0].settings_url.as_deref(),
            Some("https://git.example/o/r/settings")
        );
    }

    #[test]
    fn existing_repo_has_nothing_to_create() {
        let target = target_of("team/app", None, "me", "main").unwrap();
        assert!(target.create.is_none());
    }

    #[test]
    fn invalid_names_are_refused_before_any_forge_call() {
        for repo in ["app", "me/", "/app", "me/a b", "me/..", "me//app", "me/ä"] {
            assert!(
                target_of(repo, Some(&project(true)), "me", "main").is_err(),
                "{repo}"
            );
        }
    }

    #[test]
    fn new_project_is_read_from_the_frontend_shape() {
        let parsed: NewProject = serde_json::from_str(r#"{"private":false}"#).unwrap();
        assert_eq!(parsed, project(false));
        let full: NewProject = serde_json::from_str(
            r#"{"private":true,"folder":"~/p","allow_secrets":true,"activate":"paused"}"#,
        )
        .unwrap();
        assert_eq!(full.folder.as_deref(), Some("~/p"));
        assert!(full.allow_secrets);
        assert_eq!(full.activate, Some(RepoState::Paused));
    }
}
