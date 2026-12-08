//! What a repository needs on the forge once the autopilot is switched on (#380): the separate
//! worker account's write access and Gitoodo's labels. Both are set up from the user's own
//! account, only for that one repository, and only where that account may: the access needs
//! admin rights there, the labels write access. What it may not do is named, not tried.
//!
//! The repository's other settings (protection, required checks, merge styles, CI) stay the
//! user's choice: the orchestrator works with whatever the repo allows (#367), and the repo
//! setup (`crate::repo_setup`) offers the recommended profile on request.
//!
//! Each step reads first and changes only what is missing, so running it again changes nothing.

use super::activation::activation_preview;
use super::config::Profile;
use crate::forge::http::Secret;
use crate::forge::worker_setup::{self, Provisioner, RepoResult, RepoStatus};
use crate::forge::{ForgeAdapter, ForgeError};
use crate::model::{ForgeKind, Repo};
use async_trait::async_trait;
use serde::Serialize;

/// Gives a worker account write access to one repository from the user's own account; on
/// forges that need it also the right to merge into the protected base branch. The app wires
/// this to `worker_setup::Provisioner` (and accepts a GitHub invitation with the worker's token).
#[async_trait]
pub trait GrantAccess: Send + Sync {
    /// The outcome for `repo` (full name); a refusal is a [`RepoStatus::Failed`] result.
    async fn grant(&self, repo: &str, login: &str) -> RepoResult;
}

/// [`GrantAccess`] through the forge: the user's own account (`owner`) adds the worker as a
/// collaborator with write access (GitLab: Developer or Maintainer) and lets it merge where a
/// branch rule restricts merging. On GitHub the invitation is accepted with the worker's token
/// (`worker_token`); without one, or where the token may not, it is left to the user.
pub struct OwnerGrant {
    pub kind: ForgeKind,
    pub base_url: String,
    pub owner: Provisioner,
    pub worker_token: Option<Secret>,
}

#[async_trait]
impl GrantAccess for OwnerGrant {
    async fn grant(&self, repo: &str, login: &str) -> RepoResult {
        let repos = [repo.to_owned()];
        let Some(mut result) = self.owner.grant_all(&repos, login).await.pop() else {
            return RepoResult {
                repo: repo.to_owned(),
                status: RepoStatus::Failed,
                detail: None,
            };
        };
        if result.status == RepoStatus::Done && result.detail.as_deref() == Some("invited") {
            let accepted = match &self.worker_token {
                Some(token) => {
                    worker_setup::accept_invitations(&self.base_url, token.expose(), &repos)
                        .await
                        .unwrap_or_default()
                }
                None => Vec::new(),
            };
            if accepted.iter().any(|a| a.eq_ignore_ascii_case(repo)) {
                result.detail = Some("write".to_owned());
            } else {
                result.status = RepoStatus::Manual;
                result.detail = Some("accept_invitation".to_owned());
            }
        }
        if matches!(result.status, RepoStatus::Done | RepoStatus::Unchanged)
            && self.kind != ForgeKind::GitHub
        {
            for merge in self.owner.allow_merge_all(&repos, login).await {
                if matches!(merge.status, RepoStatus::Failed | RepoStatus::Manual) {
                    tracing::warn!(
                        event = "worker_merge_right_left",
                        status = ?merge.status,
                        detail = merge.detail.as_deref().unwrap_or(""),
                        "the worker may not merge into the protected base branch yet"
                    );
                }
            }
        }
        result
    }
}

/// The worker account's access to the repository after [`worker_access`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WorkerAccess {
    /// No separate worker account on this forge: the user's own account works there.
    Own,
    /// The worker account could already write there.
    Present { login: String },
    /// Write access was given now.
    Granted { login: String },
    /// The user's account has no admin rights in the repository, so it may not give access: a
    /// person with admin rights has to add the worker account with write access.
    NoAdmin { login: String },
    /// Gitoodo did its part; `detail` names what is left (`accept_invitation`).
    Manual { login: String, detail: String },
    /// The forge refused or failed; `reason` is its text (no credentials).
    Failed { login: String, reason: String },
}

/// Gitoodo's labels in the repository after [`labels`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Labels {
    /// Every catalog label is there (by its name or a recognised older name).
    Present,
    /// `count` missing labels were created now.
    Created { count: u32 },
    /// Labels are missing and the user's account may not create them (no write access).
    NoRight { missing: Vec<String> },
    /// The forge refused or failed; `created` labels were made before.
    Failed { created: u32, reason: String },
}

/// Outcome of [`prepare`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Prepared {
    pub access: WorkerAccess,
    pub labels: Labels,
}

/// The separate worker account's login and the way to give it access.
pub type Worker<'a> = (&'a str, &'a dyn GrantAccess);

/// Makes sure the worker account can write in `repo`, read and given through `owner` (the
/// adapter of the user's own account that lists the repo). `worker` is `None` when there is no
/// separate worker account. Admin rights are checked before anything is written; a forge that
/// does not report them gets the grant tried, and its refusal is the answer.
pub async fn worker_access(
    owner: &dyn ForgeAdapter,
    repo: &Repo,
    worker: Option<Worker<'_>>,
) -> WorkerAccess {
    let Some((login, granter)) = worker else {
        return WorkerAccess::Own;
    };
    let login = login.to_owned();
    if owner
        .user_permission(repo, &login)
        .await
        .is_ok_and(super::trust::Permission::trusted)
    {
        return WorkerAccess::Present { login };
    }
    if let Ok(settings) = owner.repo_settings(repo).await
        && settings.can_admin == Some(false)
    {
        return WorkerAccess::NoAdmin { login };
    }
    let result = granter.grant(&repo.full_name, &login).await;
    match result.status {
        RepoStatus::Done => WorkerAccess::Granted { login },
        RepoStatus::Unchanged => WorkerAccess::Present { login },
        RepoStatus::Manual => WorkerAccess::Manual {
            login,
            detail: result.detail.unwrap_or_default(),
        },
        RepoStatus::Failed => WorkerAccess::Failed {
            login,
            reason: result.detail.unwrap_or_default(),
        },
    }
}

/// Creates the catalog labels of `profile` that `repo` lacks, through `owner`. Labels the repo
/// holds under a recognised older name count as there (renaming them stays the user's
/// confirmed choice, `activation::migrate_labels`); no label is renamed or deleted here.
pub async fn labels(owner: &dyn ForgeAdapter, repo: &Repo, profile: &Profile) -> Labels {
    let held: Vec<String> = match owner.repo_labels(repo).await {
        Ok(held) => held.into_iter().map(|l| l.spec.name).collect(),
        Err(err) => return failed_labels(0, &err),
    };
    let missing = activation_preview(&held, profile).to_create;
    if missing.is_empty() {
        return Labels::Present;
    }
    if let Ok(settings) = owner.repo_settings(repo).await
        && settings.can_manage_labels == Some(false)
    {
        return Labels::NoRight { missing };
    }
    let mut created = 0;
    for spec in profile
        .catalog()
        .into_iter()
        .filter(|spec| missing.contains(&spec.name))
    {
        if let Err(err) = owner.put_repo_label(repo, None, &spec).await {
            return match err {
                ForgeError::Forbidden { .. } if created == 0 => Labels::NoRight { missing },
                err => failed_labels(created, &err),
            };
        }
        created += 1;
    }
    Labels::Created { count: created }
}

fn failed_labels(created: u32, err: &ForgeError) -> Labels {
    Labels::Failed {
        created,
        reason: err.to_string(),
    }
}

/// Both steps for a repository the autopilot was just switched on in.
pub async fn prepare(
    owner: &dyn ForgeAdapter,
    repo: &Repo,
    worker: Option<Worker<'_>>,
    profile: &Profile,
) -> Prepared {
    let access = worker_access(owner, repo, worker).await;
    let labels = labels(owner, repo, profile).await;
    Prepared { access, labels }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forge::maintenance::{LabelSpec, RepoLabel};
    use crate::forge::settings::RepoSettings;
    use crate::model::{Comment, Issue, IssueKind, IssueQuery, LabelCount, User};
    use crate::orchestration::trust::Permission;
    use std::sync::Mutex;

    /// The user's own account on a forge: its rights in the one repo and the repo's labels.
    struct Owner {
        worker_permission: Permission,
        can_admin: Option<bool>,
        can_manage_labels: Option<bool>,
        labels: Mutex<Vec<String>>,
        refuse_labels: bool,
    }

    fn owner(worker_permission: Permission, can_admin: Option<bool>) -> Owner {
        Owner {
            worker_permission,
            can_admin,
            can_manage_labels: Some(true),
            labels: Mutex::default(),
            refuse_labels: false,
        }
    }

    /// Records every grant and answers with `status`.
    struct Granter {
        status: RepoStatus,
        calls: Mutex<Vec<(String, String)>>,
    }

    fn granter(status: RepoStatus) -> Granter {
        Granter {
            status,
            calls: Mutex::default(),
        }
    }

    #[async_trait]
    impl GrantAccess for Granter {
        async fn grant(&self, repo: &str, login: &str) -> RepoResult {
            self.calls
                .lock()
                .unwrap()
                .push((repo.to_owned(), login.to_owned()));
            RepoResult {
                repo: repo.to_owned(),
                status: self.status,
                detail: Some(match self.status {
                    RepoStatus::Failed => "forbidden".to_owned(),
                    RepoStatus::Manual => "accept_invitation".to_owned(),
                    _ => "write".to_owned(),
                }),
            }
        }
    }

    fn repo() -> Repo {
        Repo {
            full_name: "o/new".into(),
            owner: "o".into(),
            forge_id: 1,
            html_url: "http://x/o/new".into(),
            size_kb: None,
        }
    }

    #[async_trait]
    impl ForgeAdapter for Owner {
        async fn user_permission(&self, _: &Repo, _: &str) -> Result<Permission, ForgeError> {
            Ok(self.worker_permission)
        }
        async fn repo_settings(&self, _: &Repo) -> Result<RepoSettings, ForgeError> {
            Ok(RepoSettings {
                can_admin: self.can_admin,
                can_manage_labels: self.can_manage_labels,
                ..RepoSettings::default()
            })
        }
        async fn repo_labels(&self, _: &Repo) -> Result<Vec<RepoLabel>, ForgeError> {
            Ok(self
                .labels
                .lock()
                .unwrap()
                .iter()
                .enumerate()
                .map(|(i, name)| RepoLabel {
                    id: i as u64,
                    spec: LabelSpec {
                        name: name.clone(),
                        color: "ffffff".into(),
                        description: String::new(),
                    },
                })
                .collect())
        }
        async fn put_repo_label(
            &self,
            _: &Repo,
            _: Option<&RepoLabel>,
            label: &LabelSpec,
        ) -> Result<(), ForgeError> {
            if self.refuse_labels {
                return Err(ForgeError::Forbidden {
                    missing_scope: None,
                });
            }
            self.labels.lock().unwrap().push(label.name.clone());
            Ok(())
        }
        async fn current_user(&self) -> Result<User, ForgeError> {
            unreachable!()
        }
        async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
            Ok(vec![])
        }
        async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
            Ok(vec![repo()])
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

    #[tokio::test]
    async fn an_admin_gives_the_missing_worker_access_for_that_repo_only() {
        let forge = owner(Permission::Read, Some(true));
        let grant = granter(RepoStatus::Done);
        let access = worker_access(&forge, &repo(), Some(("bot", &grant))).await;
        assert_eq!(
            access,
            WorkerAccess::Granted {
                login: "bot".into()
            }
        );
        assert_eq!(
            *grant.calls.lock().unwrap(),
            vec![("o/new".to_owned(), "bot".to_owned())]
        );
    }

    #[tokio::test]
    async fn without_admin_rights_nothing_is_tried_and_the_way_out_is_named() {
        let forge = owner(Permission::Unknown, Some(false));
        let grant = granter(RepoStatus::Done);
        let access = worker_access(&forge, &repo(), Some(("bot", &grant))).await;
        assert_eq!(
            access,
            WorkerAccess::NoAdmin {
                login: "bot".into()
            }
        );
        assert!(grant.calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn present_access_and_the_own_account_change_nothing() {
        let grant = granter(RepoStatus::Done);
        let writing = owner(Permission::Write, Some(true));
        assert_eq!(
            worker_access(&writing, &repo(), Some(("bot", &grant))).await,
            WorkerAccess::Present {
                login: "bot".into()
            }
        );
        assert_eq!(
            worker_access(&writing, &repo(), None).await,
            WorkerAccess::Own
        );
        assert!(grant.calls.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_forge_without_the_admin_flag_gets_the_grant_tried_and_its_refusal_named() {
        let forge = owner(Permission::Unknown, None);
        let refuses = granter(RepoStatus::Failed);
        let refused = worker_access(&forge, &repo(), Some(("bot", &refuses))).await;
        assert!(
            matches!(refused, WorkerAccess::Failed { ref reason, .. } if reason == "forbidden")
        );
        let invites = granter(RepoStatus::Manual);
        let invited = worker_access(&forge, &repo(), Some(("bot", &invites))).await;
        assert!(matches!(
            invited,
            WorkerAccess::Manual { ref login, ref detail }
                if login == "bot" && detail == "accept_invitation"
        ));
    }

    #[tokio::test]
    async fn missing_labels_are_created_once() {
        let forge = owner(Permission::Write, Some(true));
        let profile = Profile::default();
        let catalog = profile.catalog().len();
        let first = labels(&forge, &repo(), &profile).await;
        assert_eq!(
            first,
            Labels::Created {
                count: u32::try_from(catalog).unwrap()
            }
        );
        assert_eq!(labels(&forge, &repo(), &profile).await, Labels::Present);
    }

    #[tokio::test]
    async fn labels_under_an_older_name_are_not_created_again() {
        let forge = owner(Permission::Write, Some(true));
        let profile = Profile::default();
        // "status:blockiert" is the older name of "blocked" and stands for it.
        let held: Vec<String> = profile
            .catalog()
            .into_iter()
            .map(|l| l.name)
            .map(|name| {
                if name == "blocked" {
                    "status:blockiert".to_owned()
                } else {
                    name
                }
            })
            .collect();
        assert!(held.iter().any(|n| n == "status:blockiert"));
        *forge.labels.lock().unwrap() = held;
        assert_eq!(labels(&forge, &repo(), &profile).await, Labels::Present);
        assert!(!forge.labels.lock().unwrap().iter().any(|n| n == "blocked"));
    }

    #[tokio::test]
    async fn without_write_access_the_missing_labels_are_named_not_tried() {
        let mut forge = owner(Permission::Write, Some(false));
        forge.can_manage_labels = Some(false);
        let profile = Profile::default();
        let Labels::NoRight { missing } = labels(&forge, &repo(), &profile).await else {
            panic!("expected no right");
        };
        assert_eq!(missing.len(), profile.catalog().len());
        assert!(forge.labels.lock().unwrap().is_empty());
        // A forge that does not report the right refuses the first label: the same answer.
        forge.can_manage_labels = None;
        forge.refuse_labels = true;
        assert!(matches!(
            labels(&forge, &repo(), &profile).await,
            Labels::NoRight { .. }
        ));
    }

    #[tokio::test]
    async fn prepare_runs_both_steps() {
        let forge = owner(Permission::Read, Some(true));
        let done = prepare(
            &forge,
            &repo(),
            Some(("bot", &granter(RepoStatus::Done))),
            &Profile::default(),
        )
        .await;
        assert_eq!(
            done.access,
            WorkerAccess::Granted {
                login: "bot".into()
            }
        );
        assert!(matches!(done.labels, Labels::Created { count } if count > 0));
    }
}
