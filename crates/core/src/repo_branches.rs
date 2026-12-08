//! The one place that decides, per repository, which branch work goes to and which branch
//! releases are cut from (#2710, part of #2708).
//!
//! * **Target branch**: the repository's own `integration_branch` setting when that branch exists
//!   on the forge, else the forge's default branch. There is no fallback to a fixed name; when
//!   nothing can be determined, [`resolve`] returns a [`Reason`] in words a person understands,
//!   and the caller holds the repository with it.
//! * **Release branch**: the optional `release_branch` setting, only when set and present.
//!
//! A setting that names a branch the forge does not have is never silently replaced: the result
//! carries a [`Notice`] for it, and a [`Reason`] is a [`Notice`] too, so the app can say in the
//! person's language what is wrong and where to change it (#2711).
//!
//! [`Cache`] keeps the result per repository for a few minutes. [`migrate_base_branch`] turns the
//! former global `dispatch.base_branch` into per-repository settings, once.

use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::Repo;
use crate::orchestration::config::Config;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Label prefix with which a maintainer gives one issue its own target branch (#2762), as in
/// `target:main` for a hotfix. Only people with write access to the forge can set labels, and a
/// worker never sets this one ([`crate::orchestration::follow_up::is_managed_label`]).
pub const TARGET_LABEL: &str = "target:";

/// Whether `label` is a [`TARGET_LABEL`].
#[must_use]
pub fn is_target_label(label: &str) -> bool {
    label
        .get(..TARGET_LABEL.len())
        .is_some_and(|p| p.eq_ignore_ascii_case(TARGET_LABEL))
}

/// The branch the target label among `labels` names; `None` without one.
///
/// # Errors
/// Labels that name no branch or more than one: nothing is guessed.
pub fn labelled_target(labels: &[String]) -> Result<Option<&str>, String> {
    let mut named = labels
        .iter()
        .filter(|l| is_target_label(l))
        .map(|l| l[TARGET_LABEL.len()..].trim());
    match (named.next(), named.next()) {
        (None, _) => Ok(None),
        (Some(branch), None) if !branch.is_empty() => Ok(Some(branch)),
        _ => Err(format!(
            "the issue needs exactly one `{TARGET_LABEL}<branch>` label that names a branch; a \
             maintainer has to correct its labels"
        )),
    }
}

/// How long a determined result stays valid in the [`Cache`].
pub const CACHE_TTL: Duration = Duration::from_secs(300);

/// The branches of one repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branches {
    /// Where pull requests go and worker branches start from.
    pub target: String,
    /// The branch releases are cut from, when the repository has one of its own.
    pub release: Option<String>,
    /// Settings that name a branch the forge does not have, each a [`Notice`] for the person.
    pub notices: Vec<Notice>,
}

/// A message in the UI's `repoSettings` catalogue with its interpolation values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Notice {
    pub key: String,
    #[serde(default)]
    pub values: BTreeMap<String, String>,
}

/// The [`Notice`]s of one repository, as the dispatcher reports them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoNotices {
    pub account_id: String,
    pub full_name: String,
    pub notices: Vec<Notice>,
}

impl Notice {
    fn new(key: &str, values: &[(&str, &str)]) -> Self {
        Self {
            key: key.to_owned(),
            values: values
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        }
    }
}

/// Why the branches of a repository could not be determined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// The forge names no default branch and no usable setting exists (an empty repository).
    NoBranch { configured: Option<String> },
    /// The forge did not answer; nothing is known, the repository is not at fault.
    Forge(String),
}

impl Reason {
    /// The reason and its interpolation values for the repository page.
    #[must_use]
    pub fn notice(&self) -> Notice {
        Notice {
            key: self.key().to_owned(),
            values: self
                .params()
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect(),
        }
    }

    /// The reason in English, for logs. The person sees it in their language: the interface
    /// translates [`Self::key`] with [`Self::params`].
    #[must_use]
    pub fn text(&self) -> String {
        match self {
            Self::NoBranch {
                configured: Some(b),
            } => format!(
                "The branch \"{b}\" set for this repository does not exist on the forge, and the \
                 forge names no default branch."
            ),
            Self::NoBranch { configured: None } => "The forge names no default branch (the \
                 repository is probably empty) and no target branch is set."
                .to_owned(),
            Self::Forge(why) => format!("The forge does not answer: {why}"),
        }
    }

    /// The message key (`repoSettings.<key>`) the interface translates the reason with.
    #[must_use]
    pub const fn key(&self) -> &'static str {
        match self {
            Self::NoBranch {
                configured: Some(_),
            } => "branchNoTargetSet",
            Self::NoBranch { configured: None } => "branchNoTarget",
            Self::Forge(_) => "branchForge",
        }
    }

    /// The values of the message: `configured` (the set branch) or `why` (the forge's answer).
    #[must_use]
    pub fn params(&self) -> Vec<(&'static str, String)> {
        match self {
            Self::NoBranch {
                configured: Some(b),
            } => vec![("configured", b.clone())],
            Self::NoBranch { configured: None } => Vec::new(),
            Self::Forge(why) => vec![("why", why.clone())],
        }
    }

    /// Whether the repository itself is the problem (hold it) rather than a passing forge error.
    #[must_use]
    pub const fn holds_repo(&self) -> bool {
        matches!(self, Self::NoBranch { .. })
    }
}

/// Branches a repository sets that do not exist on the forge (#2715). A set target branch that
/// is missing is replaced by the default branch ([`resolve`]) and a missing release branch is
/// still reported by name: both must be visible, never silent.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Missing {
    pub target: Option<String>,
    pub release: Option<String>,
}

/// Which of the set `integration` and `release` branches `adapter` does not find.
///
/// # Errors
/// The forge's error when it cannot be asked.
pub async fn missing(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    integration: Option<&str>,
    release: Option<&str>,
) -> Result<Missing, ForgeError> {
    let mut out = Missing::default();
    if let Some(b) = setting(integration)
        && adapter.branch_head(repo, b).await?.is_none()
    {
        out.target = Some(b.to_owned());
    }
    if let Some(b) = setting(release)
        && adapter.branch_head(repo, b).await?.is_none()
    {
        out.release = Some(b.to_owned());
    }
    Ok(out)
}

fn setting(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|b| !b.is_empty())
}

/// The configured integration branch, with the old global setting as a fallback while
/// migration is still pending.
#[must_use]
pub fn configured_integration<'a>(
    config: &'a Config,
    account: &str,
    repo: &str,
) -> Option<&'a str> {
    setting(
        config
            .repo(account, repo)
            .and_then(|rule| rule.integration_branch.as_deref()),
    )
    .or_else(|| setting(Some(&config.dispatch.base_branch)))
}

/// Determines the branches of `repo` from its settings `integration` and `release`.
///
/// # Errors
/// A [`Reason`] when no target branch can be determined.
pub async fn resolve(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    integration: Option<&str>,
    release: Option<&str>,
) -> Result<Branches, Reason> {
    let forge = |e: ForgeError| Reason::Forge(e.to_string());
    let configured = setting(integration);
    let exists = match configured {
        Some(b) => adapter.branch_head(repo, b).await.map_err(forge)?.is_some(),
        None => false,
    };
    let target = match configured {
        Some(b) if exists => b.to_owned(),
        _ => adapter
            .repo_settings(repo)
            .await
            .map_err(forge)?
            .default_branch
            .map(|b| b.trim().to_owned())
            .filter(|b| !b.is_empty())
            .ok_or_else(|| Reason::NoBranch {
                configured: configured.map(str::to_owned),
            })?,
    };
    let mut notices = Vec::new();
    if let Some(b) = configured.filter(|_| !exists) {
        notices.push(Notice::new(
            "targetMissing",
            &[("branch", b), ("used", &target)],
        ));
    }
    let release = match setting(release) {
        Some(b) if b == target => Some(b.to_owned()),
        Some(b) if adapter.branch_head(repo, b).await.map_err(forge)?.is_some() => {
            Some(b.to_owned())
        }
        Some(b) => {
            notices.push(Notice::new(
                "releaseMissingUsed",
                &[("branch", b), ("used", &target)],
            ));
            None
        }
        None => None,
    };
    Ok(Branches {
        target,
        release,
        notices,
    })
}

/// The long-lived branches of a repository a worker never pushes to: the target, the release
/// branch and the forge's default branch (#2711). Configured names are reserved even before
/// those branches exist. A forge error stops the push because the protected list is incomplete.
///
/// # Errors
/// A [`Reason`] when the target cannot be determined or the forge does not answer.
/// The result is the branches and the protected names.
pub async fn protected(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    integration: Option<&str>,
    release: Option<&str>,
) -> Result<(Branches, Vec<String>), Reason> {
    let branches = resolve(adapter, repo, integration, release).await?;
    let default = adapter
        .repo_settings(repo)
        .await
        .map_err(|e| Reason::Forge(e.to_string()))?
        .default_branch
        .map(|b| b.trim().to_owned())
        .filter(|b| !b.is_empty());
    let mut all = vec![branches.target.clone()];
    all.extend(
        [setting(integration), setting(release)]
            .into_iter()
            .flatten()
            .map(str::to_owned),
    );
    all.extend(default);
    all.sort();
    all.dedup();
    Ok((branches, all))
}

/// The target branch for a read or a proposal that has only the repository's `integration`
/// setting: that branch when it exists on the forge, else the forge's default branch. `Ok(None)`
/// when neither is known (an empty repository).
///
/// # Errors
/// The forge did not answer.
pub async fn target(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    integration: Option<&str>,
) -> Result<Option<String>, ForgeError> {
    if let Some(b) = setting(integration)
        && adapter.branch_head(repo, b).await?.is_some()
    {
        return Ok(Some(b.to_owned()));
    }
    Ok(adapter
        .repo_settings(repo)
        .await?
        .default_branch
        .map(|b| b.trim().to_owned())
        .filter(|b| !b.is_empty()))
}

/// The branch a release is cut from: the `release` setting when set,
/// else the target branch ([`target`]).
///
/// # Errors
/// The forge did not answer.
pub async fn release_base(
    adapter: &dyn ForgeAdapter,
    repo: &Repo,
    integration: Option<&str>,
    release: Option<&str>,
) -> Result<Option<String>, ForgeError> {
    if let Some(b) = setting(release) {
        return Ok(Some(b.to_owned()));
    }
    target(adapter, repo, integration).await
}

struct Entry {
    at: Instant,
    integration: Option<String>,
    release: Option<String>,
    branches: Branches,
}

/// The determined branches per repository (`account/full_name`), valid for [`CACHE_TTL`] and only
/// for the settings they were determined from. Failures are never kept.
#[derive(Default)]
pub struct Cache(Mutex<HashMap<String, Entry>>);

impl Cache {
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// [`resolve`] through the cache.
    ///
    /// # Errors
    /// As [`resolve`].
    pub async fn resolve(
        &self,
        adapter: &dyn ForgeAdapter,
        account_id: &str,
        repo: &Repo,
        integration: Option<&str>,
        release: Option<&str>,
    ) -> Result<Branches, Reason> {
        let key = format!("{account_id}/{}", repo.full_name);
        {
            let map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(e) = map.get(&key)
                && e.at.elapsed() < CACHE_TTL
                && e.integration.as_deref() == integration
                && e.release.as_deref() == release
            {
                return Ok(e.branches.clone());
            }
        }
        let branches = resolve(adapter, repo, integration, release).await?;
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                key,
                Entry {
                    at: Instant::now(),
                    integration: integration.map(str::to_owned),
                    release: release.map(str::to_owned),
                    branches: branches.clone(),
                },
            );
        Ok(branches)
    }

    /// Forgets one repository, e.g. after its settings changed.
    pub fn forget(&self, account_id: &str, full_name: &str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&format!("{account_id}/{full_name}"));
    }
}

/// The process-wide cache the dispatcher's measurements share (#2712), so merged-detection,
/// cleanup, resolver and overlap ask the forge once per [`CACHE_TTL`] and not once per use.
#[must_use]
pub fn shared() -> &'static Cache {
    static SHARED: std::sync::LazyLock<Cache> = std::sync::LazyLock::new(Cache::default);
    &SHARED
}

/// The migration rule for one repository: the former global branch `legacy` becomes the
/// repository's setting only when it exists on the forge and differs from the default branch.
#[must_use]
pub fn migrated(legacy: &str, default: Option<&str>, exists: bool) -> Option<String> {
    let legacy = legacy.trim();
    (!legacy.is_empty() && exists && default.map(str::trim) != Some(legacy))
        .then(|| legacy.to_owned())
}

/// Loads the orchestration config and saves any progress on the legacy branch migration.
/// Forge reads run outside the write lock. Their results are applied to repositories whose
/// branch setting is still unset, preserving concurrent edits to the rest of the config.
/// # Errors
/// The configuration could not be loaded or updated.
pub async fn load_migrated(
    dir: &Path,
    adapter_for: &(dyn Fn(&str) -> Option<Arc<dyn ForgeAdapter>> + Sync),
) -> Result<Config, String> {
    let config = Config::load(dir)?;
    if config.dispatch.base_branch.is_empty() {
        return Ok(config);
    }

    let retry = MigrationRetry::load(dir);
    let mut migrated = config.clone();
    let changed = migrate_base_branch_limited(&mut migrated, adapter_for, &retry).await;
    retry.save(dir);
    if !changed {
        return Config::load(dir);
    }

    let updates: HashMap<_, _> = config
        .repos
        .iter()
        .zip(migrated.repos)
        .filter(|(before, _)| before.integration_branch.is_none())
        .map(|(before, after)| {
            (
                (before.account_id.as_str(), before.full_name.as_str()),
                after.integration_branch,
            )
        })
        .collect();
    Config::update(dir, |current| {
        if current.dispatch.base_branch != config.dispatch.base_branch {
            return Ok(false);
        }
        let mut all_decided = migrated.dispatch.base_branch.is_empty();
        let mut changed = false;
        for repo in &mut current.repos {
            if repo.integration_branch.is_some() {
                continue;
            }
            match updates.get(&(repo.account_id.as_str(), repo.full_name.as_str())) {
                Some(Some(branch)) => {
                    repo.integration_branch = Some(branch.clone());
                    changed = true;
                }
                Some(None) => {}
                None => all_decided = false,
            }
        }
        if all_decided {
            current.dispatch.base_branch.clear();
        }
        Ok(changed || all_decided)
    })
}

/// How long a repository whose forge could not be asked is left alone before the migration
/// asks again (#2743).
pub const MIGRATION_RETRY: Duration = Duration::from_secs(900);

/// The file next to `orchestration.json` that keeps [`MigrationRetry`] between CLI calls.
const MIGRATION_RETRY_FILE: &str = "branch-migration-retry.json";

/// Remembers, per repository (`account/full_name`), when the migration last failed to reach its
/// forge (Unix seconds) and for which former branch, so a repository that stays unreachable is not
/// asked on every configuration load, not even by separate CLI calls. It asks again once
/// [`MIGRATION_RETRY`] has passed or the former branch (the configuration) changed.
#[derive(Default)]
pub struct MigrationRetry(Mutex<HashMap<String, (u64, String)>>);

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

impl MigrationRetry {
    /// The record stored in `dir`; empty when there is none or it cannot be read.
    #[must_use]
    pub fn load(dir: &Path) -> Self {
        let map = std::fs::read(dir.join(MIGRATION_RETRY_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self(Mutex::new(map))
    }

    /// Stores the record in `dir` (an empty one removes the file). A failure only means the
    /// forge is asked again next time.
    pub fn save(&self, dir: &Path) {
        let map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let path = dir.join(MIGRATION_RETRY_FILE);
        if map.is_empty() {
            let _ = std::fs::remove_file(path);
        } else if let Ok(bytes) = serde_json::to_vec(&*map) {
            let _ = std::fs::write(path, bytes);
        }
    }

    fn due(&self, key: &str, legacy: &str) -> bool {
        let map = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        map.get(key).is_none_or(|(at, was)| {
            was != legacy || unix_now().saturating_sub(*at) >= MIGRATION_RETRY.as_secs()
        })
    }

    fn failed(&self, key: String, legacy: &str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, (unix_now(), legacy.to_owned()));
    }

    fn decided(&self, key: &str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(key);
    }
}

/// [`migrate_base_branch_limited`] without a limit: every repository is asked each time.
pub async fn migrate_base_branch(
    config: &mut Config,
    adapter_for: &(dyn Fn(&str) -> Option<Arc<dyn ForgeAdapter>> + Sync),
) -> bool {
    migrate_base_branch_limited(config, adapter_for, &MigrationRetry::default()).await
}

/// Moves the global `dispatch.base_branch` into the repositories' `integration_branch`
/// ([`migrated`]) and clears the global field. A repository whose forge cannot be asked keeps
/// the old value in place: the field is cleared only when every repository was decided.
/// Such a repository is not asked again before [`MIGRATION_RETRY`] has passed in `retry`,
/// unless the former branch changed. Returns whether `config` changed.
pub async fn migrate_base_branch_limited(
    config: &mut Config,
    adapter_for: &(dyn Fn(&str) -> Option<Arc<dyn ForgeAdapter>> + Sync),
    retry: &MigrationRetry,
) -> bool {
    let legacy = config.dispatch.base_branch.trim().to_owned();
    if legacy.is_empty() {
        return false;
    }
    let mut all_decided = true;
    let mut changed = false;
    for repo_config in &mut config.repos {
        if repo_config.integration_branch.is_some() {
            continue;
        }
        let key = format!("{}/{}", repo_config.account_id, repo_config.full_name);
        if !retry.due(&key, &legacy) {
            all_decided = false;
            continue;
        }
        let decided = async {
            let adapter = adapter_for(&repo_config.account_id)?;
            let repo = crate::answer::find_repo(adapter.as_ref(), &repo_config.full_name)
                .await
                .ok()?;
            let default = adapter.repo_settings(&repo).await.ok()?.default_branch;
            let exists = adapter.branch_head(&repo, &legacy).await.ok()?.is_some();
            Some(migrated(&legacy, default.as_deref(), exists))
        }
        .await;
        match decided {
            Some(_) => retry.decided(&key),
            None => retry.failed(key, &legacy),
        }
        match decided {
            Some(Some(branch)) => {
                repo_config.integration_branch = Some(branch);
                changed = true;
            }
            Some(None) => {}
            None => all_decided = false,
        }
    }
    if all_decided {
        config.dispatch.base_branch.clear();
        changed = true;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forge::settings::RepoSettings;
    use crate::model::{Comment, Issue, IssueKind, IssueQuery, LabelCount, User};
    use async_trait::async_trait;

    struct Fake {
        default: Option<&'static str>,
        branches: Vec<&'static str>,
        calls: Mutex<u32>,
        pull_base: Mutex<Option<String>>,
    }

    fn fake(default: Option<&'static str>, branches: &[&'static str]) -> Fake {
        Fake {
            default,
            branches: branches.to_vec(),
            calls: Mutex::new(0),
            pull_base: Mutex::default(),
        }
    }

    fn repo() -> Repo {
        Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: "http://x/o/r".into(),
        }
    }

    #[async_trait]
    impl ForgeAdapter for Fake {
        async fn repo_settings(&self, _: &Repo) -> Result<RepoSettings, ForgeError> {
            *self.calls.lock().unwrap() += 1;
            Ok(RepoSettings {
                default_branch: self.default.map(str::to_owned),
                ..RepoSettings::default()
            })
        }
        async fn branch_head(&self, _: &Repo, branch: &str) -> Result<Option<String>, ForgeError> {
            Ok(self.branches.contains(&branch).then(|| "abc".to_owned()))
        }
        async fn open_pull(
            &self,
            repo: &Repo,
            new: &crate::model::NewPull,
        ) -> Result<Issue, ForgeError> {
            *self.pull_base.lock().unwrap() = Some(new.base.clone());
            Ok(Issue {
                kind: IssueKind::Pull,
                ..crate::sync::notify::fixtures::issue(&repo.full_name, 8)
            })
        }
        async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
            Ok(vec![repo()])
        }
        async fn current_user(&self) -> Result<User, ForgeError> {
            unreachable!()
        }
        async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
            unreachable!()
        }
        async fn list_issues(&self, _: &Repo, _: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
            unreachable!()
        }
        async fn get_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<Issue, ForgeError> {
            unreachable!()
        }
        async fn list_comments(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
        ) -> Result<Vec<Comment>, ForgeError> {
            unreachable!()
        }
        async fn post_comment(
            &self,
            _: &Repo,
            _: u64,
            _: IssueKind,
            _: &str,
        ) -> Result<Comment, ForgeError> {
            unreachable!()
        }
        async fn close_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<(), ForgeError> {
            unreachable!()
        }
        async fn label_counts(
            &self,
            _: &Repo,
            _: &[String],
        ) -> Result<Vec<LabelCount>, ForgeError> {
            unreachable!()
        }
    }

    async fn target(f: &Fake, setting: Option<&str>) -> Result<String, Reason> {
        resolve(f, &repo(), setting, None).await.map(|b| b.target)
    }

    /// The layouts a repository can have: what the worker branches off, and which names a push
    /// is refused for (#2711). `(default, integration, release, existing, target, protected)`.
    #[tokio::test]
    async fn layouts_name_the_target_and_the_protected_branches() {
        type Layout = (
            &'static str,
            Option<&'static str>,
            Option<&'static str>,
            &'static [&'static str],
            &'static str,
            &'static [&'static str],
        );
        let layouts: &[Layout] = &[
            ("main", None, None, &["main"], "main", &["main"]),
            ("master", None, None, &["master"], "master", &["master"]),
            ("trunk", None, None, &["trunk"], "trunk", &["trunk"]),
            (
                "main",
                Some("develop"),
                Some("main"),
                &["main", "develop"],
                "develop",
                &["develop", "main"],
            ),
            (
                "main",
                Some("dev"),
                Some("main"),
                &["main", "dev"],
                "dev",
                &["dev", "main"],
            ),
            (
                "main",
                Some("develop"),
                Some("stable"),
                &["develop", "main", "stable"],
                "develop",
                &["develop", "main", "stable"],
            ),
            // The branch was renamed on the forge: the setting still names the old one.
            (
                "trunk",
                Some("develop"),
                Some("stable"),
                &["trunk"],
                "trunk",
                &["develop", "stable", "trunk"],
            ),
        ];
        for (default, integration, release, existing, target, protected_names) in layouts {
            let f = fake(Some(default), existing);
            let (branches, names) = protected(&f, &repo(), *integration, *release)
                .await
                .unwrap();
            assert_eq!(
                branches.target, *target,
                "target of {default}/{integration:?}"
            );
            assert_eq!(
                &names, protected_names,
                "protected of {default}/{integration:?}"
            );
            crate::worker_pr::open_pr(
                &f,
                &repo(),
                7,
                "gitoodo/7-x",
                (&branches.target, &names),
                "Update",
                "",
            )
            .await
            .unwrap();
            assert_eq!(f.pull_base.lock().unwrap().as_deref(), Some(*target));
            for name in &names {
                assert!(
                    crate::worker_pr::check_protected(name, &names).is_err(),
                    "a push to {name} must be refused"
                );
            }
            assert!(crate::worker_pr::check_protected("gitoodo/7-x", &names).is_ok());
        }
    }

    #[tokio::test]
    async fn no_target_branch_means_no_protected_list() {
        let f = fake(None, &[]);
        assert!(protected(&f, &repo(), None, None).await.is_err());
    }

    #[tokio::test]
    async fn the_default_branch_is_the_target_whatever_its_name() {
        for name in ["main", "master", "trunk"] {
            let f = fake(Some(name), &[name]);
            assert_eq!(target(&f, None).await.unwrap(), name);
        }
    }

    #[tokio::test]
    async fn a_set_branch_beats_the_default() {
        for dev in ["develop", "dev"] {
            let f = fake(Some("main"), &["main", dev]);
            assert_eq!(target(&f, Some(dev)).await.unwrap(), dev);
        }
    }

    #[tokio::test]
    async fn a_set_branch_missing_on_the_forge_falls_back_to_the_default_visibly() {
        let f = fake(Some("main"), &["main"]);
        let b = resolve(&f, &repo(), Some("develop"), None).await.unwrap();
        assert_eq!(b.target, "main");
        assert_eq!(
            b.notices,
            [Notice::new(
                "targetMissing",
                &[("branch", "develop"), ("used", "main")]
            )]
        );
        let both = fake(Some("main"), &["main", "dev"]);
        let present = resolve(&both, &repo(), Some("dev"), None).await.unwrap();
        assert!(present.notices.is_empty());
    }

    #[tokio::test]
    async fn a_set_release_branch_missing_on_the_forge_is_named() {
        let f = fake(Some("main"), &["main"]);
        let b = resolve(&f, &repo(), None, Some("stable")).await.unwrap();
        assert_eq!(b.release, None);
        assert_eq!(
            b.notices,
            [Notice::new(
                "releaseMissingUsed",
                &[("branch", "stable"), ("used", "main")]
            )]
        );
    }

    #[tokio::test]
    async fn nothing_determinable_gives_a_reason_not_a_fixed_name() {
        let f = fake(None, &[]);
        let none = target(&f, None).await.unwrap_err();
        assert_eq!(none, Reason::NoBranch { configured: None });
        assert!(
            none.holds_repo()
                && none.text().contains("default branch")
                && none.key() == "branchNoTarget"
        );
        let set = target(&f, Some("dev")).await.unwrap_err();
        assert!(set.text().contains("\"dev\""));
        assert_eq!(
            (set.key(), set.params()),
            ("branchNoTargetSet", vec![("configured", "dev".to_owned())])
        );
        let blank = target(&fake(Some("  "), &[]), Some(" ")).await.unwrap_err();
        assert_eq!(blank, Reason::NoBranch { configured: None });
    }

    #[tokio::test]
    async fn a_set_branch_missing_on_the_forge_is_reported() {
        let f = fake(Some("main"), &["main", "develop"]);
        let none = missing(&f, &repo(), None, None).await.unwrap();
        assert_eq!(none, Missing::default());
        let ok = missing(&f, &repo(), Some("develop"), Some("main"))
            .await
            .unwrap();
        assert_eq!(ok, Missing::default());
        let gone = missing(&f, &repo(), Some("old"), Some("release"))
            .await
            .unwrap();
        assert_eq!(gone.target.as_deref(), Some("old"));
        assert_eq!(gone.release.as_deref(), Some("release"));
    }

    #[tokio::test]
    async fn the_release_branch_exists_only_when_set() {
        let f = fake(Some("main"), &["main", "release"]);
        let none = resolve(&f, &repo(), None, Some("  ")).await.unwrap();
        assert_eq!(none.release, None);
        let set = resolve(&f, &repo(), None, Some(" release ")).await.unwrap();
        assert_eq!(set.release.as_deref(), Some("release"));
    }

    #[tokio::test]
    async fn the_cache_asks_the_forge_once_and_follows_setting_changes() {
        let f = fake(Some("main"), &["main", "dev"]);
        let cache = Cache::new();
        for _ in 0..3 {
            let b = cache.resolve(&f, "a", &repo(), None, None).await.unwrap();
            assert_eq!(b.target, "main");
        }
        assert_eq!(*f.calls.lock().unwrap(), 1);
        let b = cache
            .resolve(&f, "a", &repo(), Some("dev"), None)
            .await
            .unwrap();
        assert_eq!(b.target, "dev");
        cache.forget("a", "o/r");
        cache.resolve(&f, "a", &repo(), None, None).await.unwrap();
        assert_eq!(*f.calls.lock().unwrap(), 2);
    }

    #[test]
    fn the_migration_keeps_only_a_real_deviation_from_the_default() {
        assert_eq!(migrated("dev", Some("main"), true).as_deref(), Some("dev"));
        assert_eq!(
            migrated(" dev ", Some("main"), true).as_deref(),
            Some("dev")
        );
        assert_eq!(
            migrated("main", Some("main"), true),
            None,
            "equals the default"
        );
        assert_eq!(
            migrated("dev", Some("main"), false),
            None,
            "not on the forge"
        );
        assert_eq!(migrated("", Some("main"), true), None);
        assert_eq!(migrated("dev", None, true).as_deref(), Some("dev"));
    }

    fn config(legacy: &str, repos: &[&str]) -> Config {
        let mut c = Config::default();
        c.dispatch.base_branch = legacy.into();
        for r in repos {
            c.set_state("acc", r, crate::orchestration::config::RepoState::default());
        }
        c
    }

    #[tokio::test]
    async fn loading_migrates_the_stored_branch_once() {
        let dir = tempfile::tempdir().unwrap();
        config("dev", &["o/r"]).save(dir.path()).unwrap();
        let f: Arc<dyn ForgeAdapter> = Arc::new(fake(Some("main"), &["main", "dev"]));
        let loaded = load_migrated(dir.path(), &move |_: &str| Some(f.clone()))
            .await
            .unwrap();
        assert_eq!(loaded.repos[0].integration_branch.as_deref(), Some("dev"));
        assert!(loaded.dispatch.base_branch.is_empty());

        let json = std::fs::read(dir.path().join("orchestration.json")).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&json).unwrap();
        assert!(json["dispatch"].get("base_branch").is_none());
        let reloaded = load_migrated(dir.path(), &|_| panic!("migration ran again"))
            .await
            .unwrap();
        assert_eq!(reloaded.repos[0].integration_branch.as_deref(), Some("dev"));
        assert!(reloaded.dispatch.base_branch.is_empty());
    }

    #[test]
    fn a_missing_legacy_branch_does_not_trigger_migration() {
        let fresh: Config = serde_json::from_str(r#"{"dispatch":{}}"#).unwrap();
        assert!(fresh.dispatch.base_branch.is_empty());
        assert!(Config::default().dispatch.base_branch.is_empty());
    }

    #[tokio::test]
    async fn loading_keeps_a_concurrent_state_change_and_migrates_the_branch() {
        use crate::orchestration::config::RepoState;
        let dir = tempfile::tempdir().unwrap();
        let mut initial = config("dev", &["o/r"]);
        initial.set_state("acc", "o/r", RepoState::Paused);
        initial.save(dir.path()).unwrap();
        let f: Arc<dyn ForgeAdapter> = Arc::new(fake(Some("main"), &["main", "dev"]));
        let loaded = load_migrated(dir.path(), &|_: &str| {
            Config::update(dir.path(), |current| {
                current.set_state("acc", "o/r", RepoState::Active);
                Ok(true)
            })
            .unwrap();
            Some(f.clone())
        })
        .await
        .unwrap();
        assert_eq!(loaded.repos[0].state, RepoState::Active);
        assert_eq!(loaded.repos[0].integration_branch.as_deref(), Some("dev"));
        assert!(loaded.dispatch.base_branch.is_empty());
        assert_eq!(Config::load(dir.path()).unwrap().repos, loaded.repos);
    }

    #[tokio::test]
    async fn the_migration_sets_repos_and_clears_the_global_field() {
        let mut c = config("dev", &["o/r"]);
        let f: Arc<dyn ForgeAdapter> = Arc::new(fake(Some("main"), &["main", "dev"]));
        let lookup = move |_: &str| Some(f.clone());
        assert!(migrate_base_branch(&mut c, &lookup).await);
        assert_eq!(c.repos[0].integration_branch.as_deref(), Some("dev"));
        assert!(c.dispatch.base_branch.is_empty());
        assert!(
            !migrate_base_branch(&mut c, &lookup).await,
            "second run does nothing"
        );
    }

    #[tokio::test]
    async fn the_migration_leaves_a_repo_without_the_branch_and_keeps_the_field_on_forge_failure() {
        let mut c = config("dev", &["o/r"]);
        let f: Arc<dyn ForgeAdapter> = Arc::new(fake(Some("main"), &["main"]));
        migrate_base_branch(&mut c, &move |_: &str| Some(f.clone())).await;
        assert_eq!(c.repos[0].integration_branch, None);
        assert!(c.dispatch.base_branch.is_empty());

        let mut c = config("dev", &["o/r"]);
        assert!(!migrate_base_branch(&mut c, &|_: &str| None).await);
        assert_eq!(c.dispatch.base_branch, "dev", "undecided, nothing is lost");
    }

    #[tokio::test]
    async fn an_unreachable_forge_is_asked_once_per_period_and_a_later_one_migrates_fully() {
        let retry = MigrationRetry::default();
        let asked = Mutex::new(0u32);
        let down = |_: &str| {
            *asked.lock().unwrap() += 1;
            None
        };
        let mut c = config("dev", &["o/r"]);
        for _ in 0..3 {
            assert!(!migrate_base_branch_limited(&mut c, &down, &retry).await);
        }
        assert_eq!(
            *asked.lock().unwrap(),
            1,
            "calls within the period ask once"
        );
        assert_eq!(c.dispatch.base_branch, "dev", "the value is kept meanwhile");

        // The period passes: the forge is asked again, and is reachable now.
        retry
            .0
            .lock()
            .unwrap()
            .values_mut()
            .for_each(|e| e.0 -= MIGRATION_RETRY.as_secs() + 1);
        let f: Arc<dyn ForgeAdapter> = Arc::new(fake(Some("main"), &["main", "dev"]));
        assert!(migrate_base_branch_limited(&mut c, &move |_: &str| Some(f.clone()), &retry).await);
        assert_eq!(c.repos[0].integration_branch.as_deref(), Some("dev"));
        assert!(c.dispatch.base_branch.is_empty());
    }

    #[tokio::test]
    async fn separate_loads_ask_an_unreachable_forge_once_and_migrate_after_the_period() {
        let dir = tempfile::tempdir().unwrap();
        config("dev", &["o/r"]).save(dir.path()).unwrap();
        let asked = Mutex::new(0u32);
        let down = |_: &str| {
            *asked.lock().unwrap() += 1;
            None
        };
        for _ in 0..3 {
            let loaded = load_migrated(dir.path(), &down).await.unwrap();
            assert_eq!(loaded.dispatch.base_branch, "dev");
        }
        assert_eq!(*asked.lock().unwrap(), 1, "separate loads ask once");

        // The period passes (as if the record was written long ago).
        let file = dir.path().join(MIGRATION_RETRY_FILE);
        let mut map: HashMap<String, (u64, String)> =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        map.values_mut()
            .for_each(|e| e.0 -= MIGRATION_RETRY.as_secs() + 1);
        std::fs::write(&file, serde_json::to_vec(&map).unwrap()).unwrap();
        let f: Arc<dyn ForgeAdapter> = Arc::new(fake(Some("main"), &["main", "dev"]));
        let loaded = load_migrated(dir.path(), &move |_: &str| Some(f.clone()))
            .await
            .unwrap();
        assert_eq!(loaded.repos[0].integration_branch.as_deref(), Some("dev"));
        assert!(loaded.dispatch.base_branch.is_empty());
        assert!(!file.exists(), "a decided repository leaves no record");
    }

    #[tokio::test]
    async fn a_changed_configuration_is_asked_again_within_the_period() {
        let retry = MigrationRetry::default();
        let asked = Mutex::new(0u32);
        let down = |_: &str| {
            *asked.lock().unwrap() += 1;
            None
        };
        migrate_base_branch_limited(&mut config("dev", &["o/r"]), &down, &retry).await;
        migrate_base_branch_limited(&mut config("next", &["o/r"]), &down, &retry).await;
        assert_eq!(*asked.lock().unwrap(), 2);
    }
}
