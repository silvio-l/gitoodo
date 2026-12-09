//! Repository settings a forge can report and change for the readiness checklist (#380): default
//! branch, branch deletion after merge, the admin right of the token and the protection of one
//! branch. Network code stays here; the judgement lives in [`crate::readiness`].

use super::ForgeError;
use super::http::HttpClient;
use crate::model::{ForgeKind, MergeMethod, Repo};
use reqwest::Method;
use serde_json::{Value, json};

/// Repository-level settings. A field is `None` when the forge does not report it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepoSettings {
    pub default_branch: Option<String>,
    /// SSH clone address advertised for this exact repository.
    pub ssh_clone_url: Option<String>,
    pub delete_branch_after_merge: Option<bool>,
    /// The token holds admin rights on the repo (needed to change settings and protection).
    pub can_admin: Option<bool>,
    /// The token may create and delete repository labels (write access; GitLab Planner and up).
    pub can_manage_labels: Option<bool>,
    /// "Pipelines must succeed" is a project setting on GitLab, a branch rule elsewhere.
    pub required_checks_project_wide: Option<bool>,
    /// The repo runs CI (Gitea Actions / GitLab pipelines enabled); `None` when not reported.
    pub ci_enabled: Option<bool>,
    /// GitLab uses a configured pipeline source in place of its default file.
    pub custom_ci_config: bool,
}

/// Protection of one branch. `required_checks` is `None` when the forge does not report it; the
/// merge rules below (#942) are `None` where the forge does not report them (GitLab).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BranchRules {
    pub protected: bool,
    pub required_checks: Option<bool>,
    /// Name of the rule that applies: the Forgejo/Gitea rule name or pattern, else the branch.
    pub rule: Option<String>,
    /// `Some`: only these logins (and the members of `merge_teams`) may merge; `None`: the rule
    /// does not restrict merging, or the forge does not report it.
    pub merge_allowlist: Option<Vec<String>>,
    /// Teams on the merge allowlist; membership is not read.
    pub merge_teams: Vec<String>,
    /// Status checks the rule requires by name (globs on Forgejo/Gitea), when reported.
    pub required_contexts: Option<Vec<String>>,
    /// Approving reviews the rule requires, when reported.
    pub required_approvals: Option<u32>,
    /// The rule refuses a branch that lacks the base branch's newest commit, when reported.
    pub block_outdated: Option<bool>,
    /// Who may push to the branch directly, past pull requests, when reported (#2387).
    pub direct_push: Option<Pushers>,
    /// Who may force-push to the branch, when reported (#2387).
    pub force_push: Option<Pushers>,
}

/// One CI runner that may take the repository's jobs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiRunner {
    /// The labels a job names in `runs-on` to land on it.
    pub labels: Vec<String>,
    /// The runner is connected (busy or idle), not offline.
    pub online: bool,
}

/// The CI runners the forge lists for a repository ([`RepoAdmin::ci_runners`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CiRunners {
    pub runners: Vec<CiRunner>,
    /// Every scope that may hold a runner for the repository could be listed; when `false`, a
    /// runner may exist that is not among `runners`.
    pub complete: bool,
}

/// Who a branch rule lets write to the branch in one way (#2387).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pushers {
    Nobody,
    /// Only these accounts, teams or roles, by the names the forge reports.
    Named(Vec<String>),
    /// Everyone with write access to the repository.
    Writers,
}

impl Pushers {
    /// `Named` without a name lets nobody in.
    fn named(names: Vec<String>) -> Self {
        if names.is_empty() {
            Self::Nobody
        } else {
            Self::Named(names)
        }
    }
}

impl BranchRules {
    /// Whether `login` is on the merge allowlist: `None` when the rule does not restrict merging
    /// or the forge does not report it.
    #[must_use]
    pub fn may_merge(&self, login: &str) -> Option<bool> {
        let allowed = self.merge_allowlist.as_ref()?;
        Some(allowed.iter().any(|u| u.eq_ignore_ascii_case(login)))
    }
}

/// One change to a repository setting; each is idempotent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingFix {
    /// Switches the merge style on (other styles stay as they are).
    AllowMergeMethod(MergeMethod),
    DeleteBranchAfterMerge(bool),
    /// Creates a protection rule that forbids force-push and deletion; an existing rule is kept.
    ProtectBranch(String),
    /// Adds the status check `context` to the required checks of `branch` and keeps every check
    /// required there already (#2387). Forgejo/Gitea and GitHub create the protection rule when
    /// there is none; GitHub refuses a rule that exists without status checks (its only call
    /// would rewrite the whole rule), GitLab has no named required checks: both unsupported.
    AddRequiredCheck {
        branch: String,
        context: String,
    },
    /// Forbids force-pushes in the rule that protects `branch` and leaves the rest of it alone
    /// (#2387): Forgejo/Gitea and GitLab; GitHub only rewrites a rule as a whole, unsupported.
    ForbidForcePush(String),
    /// Lets nobody push to `branch` directly, past pull requests, in the rule that protects it,
    /// and leaves the rest of the rule alone: Forgejo/Gitea only (a merge through the forge is no
    /// push there and still goes through). GitHub only rewrites a rule as a whole, and GitLab only
    /// changes the push level of a protected branch by removing and recreating it (which would
    /// drop its other settings): unsupported there.
    ForbidDirectPush(String),
    /// Lets `login` alone push to `branch` past pull requests, in the rule that protects it:
    /// Forgejo/Gitea only, and only for a moment, so Gitoodo can write a file onto a base branch
    /// nobody may push to; [`SettingFix::ForbidDirectPush`] closes it again. A branch without a
    /// rule is left alone.
    AllowDirectPushBy {
        branch: String,
        login: String,
    },
    /// Takes the status checks `contexts` (as the rule names them) off the required checks of
    /// `branch` and keeps the others: for a check nothing reports, which holds every merge.
    /// Forgejo/Gitea and GitHub; GitLab has no named required checks.
    RemoveRequiredChecks {
        branch: String,
        contexts: Vec<String>,
    },
    /// Makes the status check `context` required on `branch` (#398). On Gitea and GitHub it
    /// creates the protection rule when there is none; GitLab has the project-wide switch
    /// "pipelines must succeed" and ignores `context`.
    RequireCheck {
        branch: String,
        context: String,
    },
    /// Puts `login` on the merge allowlist of the rule that applies to `branch` (#942):
    /// Forgejo/Gitea `merge_whitelist_usernames`, GitHub the push restrictions (which also gate
    /// merging). A rule that does not restrict merging, or already lists the login, is left alone.
    AllowMerge {
        branch: String,
        login: String,
    },
}

pub(super) struct RepoAdmin<'a> {
    pub http: &'a HttpClient,
    pub kind: ForgeKind,
}

impl RepoAdmin<'_> {
    fn url(&self, repo: &Repo, suffix: &[&str]) -> Result<url::Url, ForgeError> {
        let id = repo.forge_id.to_string();
        let mut parts: Vec<&str> = if self.kind == ForgeKind::GitLab {
            vec!["api", "v4", "projects", &id]
        } else {
            let (owner, name) = repo.full_name.split_once('/').ok_or(ForgeError::NotFound)?;
            if self.kind == ForgeKind::Gitea {
                vec!["api", "v1", "repos", owner, name]
            } else {
                vec!["repos", owner, name]
            }
        };
        parts.extend_from_slice(suffix);
        Ok(self.http.endpoint(&parts, &[]))
    }

    async fn get(&self, repo: &Repo, suffix: &[&str]) -> Result<Value, ForgeError> {
        self.http
            .send(Method::GET, self.url(repo, suffix)?, None)
            .await?
            .json()
    }

    /// The name the forge gives the repository called `full_name` now (#2524): a renamed or
    /// moved repository answers under its old name with a redirect to the new one, which the
    /// request follows. `None` when the forge knows no repository by that name.
    pub async fn current_name(&self, full_name: &str) -> Result<Option<String>, ForgeError> {
        let parts: Vec<&str> = match self.kind {
            ForgeKind::GitLab => vec!["api", "v4", "projects", full_name],
            ForgeKind::Gitea => {
                let (owner, name) = full_name.split_once('/').ok_or(ForgeError::NotFound)?;
                vec!["api", "v1", "repos", owner, name]
            }
            ForgeKind::GitHub => {
                let (owner, name) = full_name.split_once('/').ok_or(ForgeError::NotFound)?;
                vec!["repos", owner, name]
            }
        };
        let url = self.http.endpoint(&parts, &[]);
        let v: Value = match self.http.send(Method::GET, url, None).await {
            Ok(response) => response.json()?,
            Err(ForgeError::NotFound) => return Ok(None),
            Err(err) => return Err(err),
        };
        let key = if self.kind == ForgeKind::GitLab {
            "path_with_namespace"
        } else {
            "full_name"
        };
        Ok(v[key].as_str().map(str::to_owned))
    }

    /// The Forgejo/Gitea Actions runners that may take the repository's jobs: its own, its
    /// owner's (organisation, or the token's own account) and the instance's. A scope the token
    /// may not list (only site admins list the instance's) makes the answer incomplete.
    pub async fn ci_runners(&self, repo: &Repo) -> Result<CiRunners, ForgeError> {
        if self.kind != ForgeKind::Gitea {
            return Err(super::unsupported());
        }
        let (owner, name) = repo.full_name.split_once('/').ok_or(ForgeError::NotFound)?;
        let mut found = CiRunners {
            runners: Vec::new(),
            complete: true,
        };
        let mut read = |listed: Result<Value, ForgeError>| match listed {
            Ok(v) => found.runners.extend(gitea_runners(&v)),
            Err(_) => found.complete = false,
        };
        read(
            self.list(&["repos", owner, name, "actions", "runners"])
                .await,
        );
        match self.list(&["orgs", owner, "actions", "runners"]).await {
            Err(ForgeError::NotFound) => {
                let me = self.list(&["user"]).await.unwrap_or_default();
                if me["login"]
                    .as_str()
                    .is_some_and(|l| l.eq_ignore_ascii_case(owner))
                {
                    read(self.list(&["user", "actions", "runners"]).await);
                } else {
                    read(Err(ForgeError::NotFound));
                }
            }
            other => read(other),
        }
        read(self.list(&["admin", "actions", "runners"]).await);
        Ok(found)
    }

    /// GET under `/api/v1` with the largest page Forgejo/Gitea hands out.
    async fn list(&self, parts: &[&str]) -> Result<Value, ForgeError> {
        let mut path = vec!["api", "v1"];
        path.extend_from_slice(parts);
        let url = self.http.endpoint(&path, &[("limit", "50".to_owned())]);
        self.http.send(Method::GET, url, None).await?.json()
    }

    pub async fn settings(&self, repo: &Repo) -> Result<RepoSettings, ForgeError> {
        let v = self.get(repo, &[]).await?;
        let text = |key: &str| v[key].as_str().map(str::to_owned);
        Ok(match self.kind {
            ForgeKind::Gitea => RepoSettings {
                default_branch: text("default_branch"),
                ssh_clone_url: text("ssh_url"),
                delete_branch_after_merge: v["default_delete_branch_after_merge"].as_bool(),
                can_admin: v["permissions"]["admin"].as_bool(),
                can_manage_labels: v["permissions"]["push"].as_bool(),
                required_checks_project_wide: None,
                ci_enabled: v["has_actions"].as_bool(),
                custom_ci_config: false,
            },
            ForgeKind::GitHub => RepoSettings {
                default_branch: text("default_branch"),
                ssh_clone_url: text("ssh_url"),
                delete_branch_after_merge: v["delete_branch_on_merge"].as_bool(),
                can_admin: v["permissions"]["admin"].as_bool(),
                can_manage_labels: v["permissions"]["push"].as_bool(),
                required_checks_project_wide: None,
                ci_enabled: None,
                custom_ci_config: false,
            },
            ForgeKind::GitLab => RepoSettings {
                default_branch: text("default_branch"),
                ssh_clone_url: text("ssh_url_to_repo"),
                delete_branch_after_merge: v["remove_source_branch_after_merge"].as_bool(),
                // Maintainer (40) and Owner (50) may change project settings.
                can_admin: gitlab_access(&v).map(|level| level >= 40),
                // Planner (15) and Reporter (20) and up may manage project labels.
                can_manage_labels: gitlab_access(&v).map(|level| level >= 15),
                required_checks_project_wide: v["only_allow_merge_if_pipeline_succeeds"].as_bool(),
                ci_enabled: v["builds_access_level"]
                    .as_str()
                    .map(|level| level != "disabled"),
                custom_ci_config: v["ci_config_path"].as_str().is_some_and(|path| {
                    !matches!(path.trim(), "" | ".gitlab-ci.yml" | "./.gitlab-ci.yml")
                }),
            },
        })
    }

    /// An unprotected branch is `Ok` with `protected == false`, not an error.
    pub async fn rules(&self, repo: &Repo, branch: &str) -> Result<BranchRules, ForgeError> {
        match self.kind {
            ForgeKind::Gitea => {
                let rules = self.get(repo, &["branch_protections"]).await?;
                // Exact name first, else the first glob rule (`release/*`) that matches.
                let name = |r: &serde_json::Value| {
                    r["rule_name"]
                        .as_str()
                        .or_else(|| r["branch_name"].as_str())
                        .unwrap_or_default()
                        .to_owned()
                };
                let rule = rules.as_array().and_then(|all| {
                    all.iter().find(|r| name(r) == branch).or_else(|| {
                        all.iter().find(|r| {
                            let n = name(r);
                            super::glob::is_pattern(&n)
                                && super::glob::matches(&n, branch, Some('/'))
                        })
                    })
                });
                Ok(rule.map_or_else(unprotected, gitea_rules))
            }
            ForgeKind::GitHub => match self.get(repo, &["branches", branch, "protection"]).await {
                Ok(v) => Ok(github_rules(&v, branch)),
                Err(ForgeError::NotFound) => Ok(unprotected()),
                Err(err) => Err(err),
            },
            ForgeKind::GitLab => {
                let required = self.settings(repo).await?.required_checks_project_wide;
                match self.get(repo, &["protected_branches", branch]).await {
                    Ok(v) => Ok(BranchRules {
                        protected: true,
                        required_checks: required,
                        rule: Some(branch.to_owned()),
                        direct_push: gitlab_pushers(&v),
                        force_push: v["allow_force_push"].as_bool().map(|on| {
                            if on {
                                gitlab_pushers(&v).unwrap_or(Pushers::Writers)
                            } else {
                                Pushers::Nobody
                            }
                        }),
                        ..BranchRules::default()
                    }),
                    Err(ForgeError::NotFound) => Ok(BranchRules {
                        protected: false,
                        required_checks: required,
                        ..BranchRules::default()
                    }),
                    Err(err) => Err(err),
                }
            }
        }
    }

    pub async fn apply(&self, repo: &Repo, fix: &SettingFix) -> Result<(), ForgeError> {
        if let SettingFix::ProtectBranch(branch) = fix {
            return self.protect(repo, branch).await;
        }
        if let SettingFix::RequireCheck { branch, context } = fix {
            return self.require_check(repo, branch, context).await;
        }
        if let SettingFix::AllowMerge { branch, login } = fix {
            return self.allow_merge(repo, branch, login).await;
        }
        if let SettingFix::AddRequiredCheck { branch, context } = fix {
            return self.add_required_check(repo, branch, context).await;
        }
        if let SettingFix::ForbidForcePush(branch) = fix {
            return self.forbid_force_push(repo, branch).await;
        }
        if let SettingFix::ForbidDirectPush(branch) = fix {
            return self.forbid_direct_push(repo, branch).await;
        }
        if let SettingFix::AllowDirectPushBy { branch, login } = fix {
            return self.allow_direct_push_by(repo, branch, login).await;
        }
        if let SettingFix::RemoveRequiredChecks { branch, contexts } = fix {
            return self.remove_required_checks(repo, branch, contexts).await;
        }
        let body = self.setting_body(fix)?;
        let method = if self.kind == ForgeKind::GitLab {
            Method::PUT
        } else {
            Method::PATCH
        };
        self.http
            .send(method, self.url(repo, &[])?, Some(&body))
            .await?;
        Ok(())
    }

    fn setting_body(&self, fix: &SettingFix) -> Result<Value, ForgeError> {
        let kind = self.kind;
        match fix {
            SettingFix::DeleteBranchAfterMerge(on) => {
                let key = match kind {
                    ForgeKind::Gitea => "default_delete_branch_after_merge",
                    ForgeKind::GitHub => "delete_branch_on_merge",
                    ForgeKind::GitLab => "remove_source_branch_after_merge",
                };
                Ok(json!({ key: on }))
            }
            SettingFix::AllowMergeMethod(method) => {
                let key = match (kind, method) {
                    (ForgeKind::Gitea, MergeMethod::Merge) => "allow_merge_commits",
                    (ForgeKind::Gitea, MergeMethod::Squash) => "allow_squash_merge",
                    (ForgeKind::Gitea, MergeMethod::Rebase) => "allow_rebase",
                    (ForgeKind::Gitea, MergeMethod::FastForward) => "allow_fast_forward_only_merge",
                    (ForgeKind::GitHub, MergeMethod::Merge) => "allow_merge_commit",
                    (ForgeKind::GitHub, MergeMethod::Squash) => "allow_squash_merge",
                    (ForgeKind::GitHub, MergeMethod::Rebase) => "allow_rebase_merge",
                    _ => return Err(super::unsupported()),
                };
                Ok(json!({ key: true }))
            }
            SettingFix::ProtectBranch(_)
            | SettingFix::RequireCheck { .. }
            | SettingFix::AddRequiredCheck { .. }
            | SettingFix::ForbidForcePush(_)
            | SettingFix::ForbidDirectPush(_)
            | SettingFix::AllowDirectPushBy { .. }
            | SettingFix::RemoveRequiredChecks { .. }
            | SettingFix::AllowMerge { .. } => Err(super::unsupported()),
        }
    }

    async fn require_check(
        &self,
        repo: &Repo,
        branch: &str,
        context: &str,
    ) -> Result<(), ForgeError> {
        if self.rules(repo, branch).await?.required_checks == Some(true) {
            return Ok(());
        }
        let send = |method: Method, suffix: Vec<&str>, body: Value| {
            let url = self.url(repo, &suffix);
            async move { self.http.send(method, url?, Some(&body)).await.map(|_| ()) }
        };
        match self.kind {
            ForgeKind::Gitea => {
                let checks =
                    json!({"enable_status_check": true, "status_check_contexts": [context]});
                if self.rules(repo, branch).await?.protected {
                    send(Method::PATCH, vec!["branch_protections", branch], checks).await
                } else {
                    let mut body = gitea_new_rule(branch);
                    body["enable_status_check"] = json!(true);
                    body["status_check_contexts"] = json!([context]);
                    send(Method::POST, vec!["branch_protections"], body).await
                }
            }
            ForgeKind::GitHub => {
                let checks = json!({"strict": false, "contexts": [context]});
                let patched = send(
                    Method::PATCH,
                    vec!["branches", branch, "protection", "required_status_checks"],
                    checks.clone(),
                )
                .await;
                match patched {
                    Err(ForgeError::NotFound) => {
                        send(
                            Method::PUT,
                            vec!["branches", branch, "protection"],
                            github_new_rule(checks),
                        )
                        .await
                    }
                    other => other,
                }
            }
            ForgeKind::GitLab => {
                send(
                    Method::PUT,
                    vec![],
                    json!({"only_allow_merge_if_pipeline_succeeds": true}),
                )
                .await
            }
        }
    }

    /// See [`SettingFix::AddRequiredCheck`].
    async fn add_required_check(
        &self,
        repo: &Repo,
        branch: &str,
        context: &str,
    ) -> Result<(), ForgeError> {
        if self.kind == ForgeKind::GitLab {
            return Err(super::unsupported());
        }
        let rules = self.rules(repo, branch).await?;
        let held = rules.required_contexts.clone().unwrap_or_default();
        // A Forgejo/Gitea rule with status checks but no names requires every status reported:
        // naming one would loosen it to that one.
        let all_required =
            self.kind == ForgeKind::Gitea && held.is_empty() && rules.required_checks == Some(true);
        if all_required || held.iter().any(|name| requires(name, context)) {
            return Ok(());
        }
        let (method, suffix, body) = match (self.kind, rules.protected) {
            (ForgeKind::Gitea, true) => {
                let mut contexts = held;
                contexts.push(context.to_owned());
                (
                    Method::PATCH,
                    vec![
                        "branch_protections".to_owned(),
                        rules.rule.ok_or(ForgeError::NotFound)?,
                    ],
                    json!({"enable_status_check": true, "status_check_contexts": contexts}),
                )
            }
            (ForgeKind::Gitea, false) => {
                let mut body = gitea_new_rule(branch);
                body["enable_status_check"] = json!(true);
                body["status_check_contexts"] = json!([context]);
                (Method::POST, vec!["branch_protections".to_owned()], body)
            }
            // Adds to the list; refused (404) when the rule has no status checks at all.
            (_, true) if rules.required_checks == Some(true) => (
                Method::POST,
                [
                    "branches",
                    branch,
                    "protection",
                    "required_status_checks",
                    "contexts",
                ]
                .map(str::to_owned)
                .to_vec(),
                json!({ "contexts": [context] }),
            ),
            (_, true) => return Err(super::unsupported()),
            (_, false) => (
                Method::PUT,
                ["branches", branch, "protection"]
                    .map(str::to_owned)
                    .to_vec(),
                github_new_rule(json!({"strict": false, "contexts": [context]})),
            ),
        };
        let suffix: Vec<&str> = suffix.iter().map(String::as_str).collect();
        self.http
            .send(method, self.url(repo, &suffix)?, Some(&body))
            .await?;
        Ok(())
    }

    /// See [`SettingFix::ForbidForcePush`]. A branch without a rule, or whose rule forbids it
    /// already, is left alone.
    async fn forbid_force_push(&self, repo: &Repo, branch: &str) -> Result<(), ForgeError> {
        if self.kind == ForgeKind::GitHub {
            return Err(super::unsupported());
        }
        let rules = self.rules(repo, branch).await?;
        if !rules.protected || rules.force_push == Some(Pushers::Nobody) {
            return Ok(());
        }
        let (method, suffix, body) = if self.kind == ForgeKind::Gitea {
            (
                Method::PATCH,
                vec![
                    "branch_protections".to_owned(),
                    rules.rule.ok_or(ForgeError::NotFound)?,
                ],
                json!({"enable_force_push": false}),
            )
        } else {
            (
                Method::PATCH,
                vec!["protected_branches".to_owned(), branch.to_owned()],
                json!({"allow_force_push": false}),
            )
        };
        let suffix: Vec<&str> = suffix.iter().map(String::as_str).collect();
        self.http
            .send(method, self.url(repo, &suffix)?, Some(&body))
            .await?;
        Ok(())
    }

    /// See [`SettingFix::ForbidDirectPush`]. A branch without a rule, or whose rule lets nobody
    /// push already, is left alone.
    async fn forbid_direct_push(&self, repo: &Repo, branch: &str) -> Result<(), ForgeError> {
        if self.kind != ForgeKind::Gitea {
            return Err(super::unsupported());
        }
        let rules = self.rules(repo, branch).await?;
        if !rules.protected || rules.direct_push == Some(Pushers::Nobody) {
            return Ok(());
        }
        let suffix = [
            "branch_protections",
            &rules.rule.ok_or(ForgeError::NotFound)?,
        ];
        let body = json!({"enable_push": false, "enable_push_whitelist": false,
            "push_whitelist_usernames": [], "push_whitelist_teams": []});
        self.http
            .send(Method::PATCH, self.url(repo, &suffix)?, Some(&body))
            .await?;
        Ok(())
    }

    /// See [`SettingFix::AllowDirectPushBy`].
    async fn allow_direct_push_by(
        &self,
        repo: &Repo,
        branch: &str,
        login: &str,
    ) -> Result<(), ForgeError> {
        if self.kind != ForgeKind::Gitea {
            return Err(super::unsupported());
        }
        let rules = self.rules(repo, branch).await?;
        if !rules.protected {
            return Ok(());
        }
        let suffix = [
            "branch_protections",
            &rules.rule.ok_or(ForgeError::NotFound)?,
        ];
        let body = json!({"enable_push": true, "enable_push_whitelist": true,
            "push_whitelist_usernames": [login], "push_whitelist_teams": []});
        self.http
            .send(Method::PATCH, self.url(repo, &suffix)?, Some(&body))
            .await?;
        Ok(())
    }

    /// See [`SettingFix::RemoveRequiredChecks`]. Names the rule does not require are ignored;
    /// a rule left without any named check stops requiring status checks (on Forgejo/Gitea a
    /// rule with checks but no names would require every status reported).
    async fn remove_required_checks(
        &self,
        repo: &Repo,
        branch: &str,
        contexts: &[String],
    ) -> Result<(), ForgeError> {
        if self.kind == ForgeKind::GitLab {
            return Err(super::unsupported());
        }
        let rules = self.rules(repo, branch).await?;
        let held = rules.required_contexts.clone().unwrap_or_default();
        let (dropped, kept): (Vec<String>, Vec<String>) =
            held.into_iter().partition(|name| contexts.contains(name));
        if !rules.protected || dropped.is_empty() {
            return Ok(());
        }
        let (method, suffix, body) = if self.kind == ForgeKind::Gitea {
            (
                Method::PATCH,
                vec![
                    "branch_protections".to_owned(),
                    rules.rule.ok_or(ForgeError::NotFound)?,
                ],
                json!({"enable_status_check": !kept.is_empty(), "status_check_contexts": kept}),
            )
        } else {
            (
                Method::DELETE,
                [
                    "branches",
                    branch,
                    "protection",
                    "required_status_checks",
                    "contexts",
                ]
                .map(str::to_owned)
                .to_vec(),
                json!({ "contexts": dropped }),
            )
        };
        let suffix: Vec<&str> = suffix.iter().map(String::as_str).collect();
        self.http
            .send(method, self.url(repo, &suffix)?, Some(&body))
            .await?;
        Ok(())
    }

    /// See [`SettingFix::AllowMerge`]. GitLab has no per-account merge list (its roles decide):
    /// unsupported there.
    async fn allow_merge(&self, repo: &Repo, branch: &str, login: &str) -> Result<(), ForgeError> {
        if self.kind == ForgeKind::GitLab {
            return Err(super::unsupported());
        }
        let rules = self.rules(repo, branch).await?;
        if rules.may_merge(login) != Some(false) {
            return Ok(());
        }
        let (method, suffix, body) = if self.kind == ForgeKind::Gitea {
            let mut allowed = rules.merge_allowlist.unwrap_or_default();
            allowed.push(login.to_owned());
            (
                Method::PATCH,
                vec![
                    "branch_protections".to_owned(),
                    rules.rule.ok_or(ForgeError::NotFound)?,
                ],
                json!({ "merge_whitelist_usernames": allowed }),
            )
        } else {
            (
                Method::POST,
                ["branches", branch, "protection", "restrictions", "users"]
                    .map(str::to_owned)
                    .to_vec(),
                json!({ "users": [login] }),
            )
        };
        let suffix: Vec<&str> = suffix.iter().map(String::as_str).collect();
        self.http
            .send(method, self.url(repo, &suffix)?, Some(&body))
            .await?;
        Ok(())
    }

    async fn protect(&self, repo: &Repo, branch: &str) -> Result<(), ForgeError> {
        if self.rules(repo, branch).await?.protected {
            return Ok(());
        }
        let (method, suffix, body) = match self.kind {
            ForgeKind::Gitea => (
                Method::POST,
                vec!["branch_protections"],
                gitea_new_rule(branch),
            ),
            ForgeKind::GitHub => (
                Method::PUT,
                vec!["branches", branch, "protection"],
                github_new_rule(Value::Null),
            ),
            // Nobody pushes past a merge request; Developers and up still merge.
            ForgeKind::GitLab => (
                Method::POST,
                vec!["protected_branches"],
                json!({
                    "name": branch,
                    "push_access_level": 0,
                    "merge_access_level": 30,
                    "allow_force_push": false,
                }),
            ),
        };
        self.http
            .send(method, self.url(repo, &suffix)?, Some(&body))
            .await?;
        Ok(())
    }
}

/// Approvals among `reviews` (oldest first, as Forgejo/Gitea and GitHub list them): one per
/// reviewer whose latest deciding review approves. `forgejo` also skips reviews that do not count
/// for the protection there (not official, stale or dismissed).
pub(super) fn approvals(reviews: &[Value], forgejo: bool) -> u32 {
    let mut latest: Vec<(String, bool)> = Vec::new();
    for review in reviews {
        let Some(login) = review["user"]["login"].as_str() else {
            continue;
        };
        let state = review["state"].as_str().unwrap_or_default();
        let deciding = matches!(state, "APPROVED" | "REQUEST_CHANGES" | "CHANGES_REQUESTED")
            || (state == "DISMISSED" && !forgejo);
        if !deciding {
            continue;
        }
        let counts = state == "APPROVED"
            && (!forgejo
                || (review["official"].as_bool() != Some(false)
                    && review["stale"].as_bool() != Some(true)
                    && review["dismissed"].as_bool() != Some(true)));
        match latest
            .iter_mut()
            .find(|(l, _)| l.eq_ignore_ascii_case(login))
        {
            Some(entry) => entry.1 = counts,
            None => latest.push((login.to_owned(), counts)),
        }
    }
    u32::try_from(latest.iter().filter(|(_, ok)| *ok).count()).unwrap_or(u32::MAX)
}

/// An unprotected branch on Forgejo/Gitea and GitHub: nothing restricts the merge.
fn unprotected() -> BranchRules {
    BranchRules {
        required_checks: Some(false),
        required_contexts: Some(Vec::new()),
        required_approvals: Some(0),
        block_outdated: Some(false),
        direct_push: Some(Pushers::Writers),
        force_push: Some(Pushers::Writers),
        ..BranchRules::default()
    }
}

/// The runners of one runner listing: Forgejo's plain list with label names, or Gitea's
/// `{"runners": [...]}` with label objects. A runner without a status counts as online.
fn gitea_runners(listed: &Value) -> Vec<CiRunner> {
    let all = listed.as_array().or_else(|| listed["runners"].as_array());
    all.into_iter()
        .flatten()
        .map(|r| CiRunner {
            labels: r["labels"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|l| l.as_str().or_else(|| l["name"].as_str()))
                .map(str::to_owned)
                .collect(),
            online: r["status"].as_str() != Some("offline"),
        })
        .collect()
}

/// A new Forgejo/Gitea rule for `branch`: nobody pushes or force-pushes to it, changes arrive
/// through pull requests. A merge through the forge is no push and still goes through (the merge
/// allowlist and the status checks decide it), so the autopilot's merges keep working.
fn gitea_new_rule(branch: &str) -> Value {
    json!({"rule_name": branch, "enable_push": false, "enable_force_push": false})
}

/// A new GitHub branch protection with the status checks `checks` (`null` for none). Changes
/// arrive through pull requests (no approval required), for admins as well, so nobody pushes
/// past them; merges through the API are no pushes and still go through.
fn github_new_rule(checks: Value) -> Value {
    json!({
        "required_status_checks": checks,
        "enforce_admins": true,
        "required_pull_request_reviews": {"required_approving_review_count": 0},
        "restrictions": null,
        "allow_force_pushes": false,
        "allow_deletions": false,
    })
}

/// Whether the required check `name` (a glob on Forgejo/Gitea) asks for the status `context`.
#[must_use]
pub fn requires(name: &str, context: &str) -> bool {
    name == context || super::glob::matches(name, context, None)
}

/// Who a Forgejo/Gitea rule lets write in one way: `switch` turns it on, `allowlist` limits it to
/// the accounts and teams under `users` and `teams`. `None` when the forge does not report the
/// switch.
fn gitea_pushers(
    rule: &Value,
    switch: &str,
    allowlist: &str,
    users: &str,
    teams: &str,
) -> Option<Pushers> {
    let on = rule[switch].as_bool()?;
    Some(if !on {
        Pushers::Nobody
    } else if rule[allowlist].as_bool() == Some(true) {
        let mut names = strings(&rule[users]);
        names.extend(strings(&rule[teams]));
        Pushers::named(names)
    } else {
        Pushers::Writers
    })
}

/// Who may push to a GitLab protected branch: the roles, accounts and groups it lists by their
/// description ("No one" is level 0).
fn gitlab_pushers(v: &Value) -> Option<Pushers> {
    let levels = v["push_access_levels"].as_array()?;
    let names = levels
        .iter()
        .filter(|l| {
            l["access_level"].as_u64().is_some_and(|n| n > 0)
                || !l["user_id"].is_null()
                || !l["group_id"].is_null()
        })
        .map(|l| {
            l["access_level_description"]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect();
    Some(Pushers::named(names))
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn count(value: &Value) -> u32 {
    value
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0)
}

/// The merge rules of one Forgejo/Gitea branch protection rule.
fn gitea_rules(rule: &Value) -> BranchRules {
    let on = |key: &str| rule[key].as_bool() == Some(true);
    let checks = on("enable_status_check");
    let restricted = on("enable_merge_whitelist");
    BranchRules {
        protected: true,
        required_checks: Some(checks),
        rule: rule["rule_name"]
            .as_str()
            .or_else(|| rule["branch_name"].as_str())
            .map(str::to_owned),
        merge_allowlist: restricted.then(|| strings(&rule["merge_whitelist_usernames"])),
        merge_teams: if restricted {
            strings(&rule["merge_whitelist_teams"])
        } else {
            Vec::new()
        },
        required_contexts: Some(if checks {
            strings(&rule["status_check_contexts"])
        } else {
            Vec::new()
        }),
        required_approvals: Some(count(&rule["required_approvals"])),
        block_outdated: Some(on("block_on_outdated_branch")),
        direct_push: gitea_pushers(
            rule,
            "enable_push",
            "enable_push_whitelist",
            "push_whitelist_usernames",
            "push_whitelist_teams",
        ),
        // Before Forgejo/Gitea 1.22 a protected branch never took a force-push.
        force_push: gitea_pushers(
            rule,
            "enable_force_push",
            "enable_force_push_allowlist",
            "force_push_allowlist_usernames",
            "force_push_allowlist_teams",
        )
        .or_else(|| rule["enable_push"].is_boolean().then_some(Pushers::Nobody)),
    }
}

/// The merge rules of a GitHub classic branch protection. Its push restrictions (organisation
/// repositories) also decide who may merge; apps on them are not read.
fn github_rules(v: &Value, branch: &str) -> BranchRules {
    let checks = &v["required_status_checks"];
    let mut contexts = strings(&checks["contexts"]);
    for name in checks["checks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["context"].as_str())
    {
        if !contexts.iter().any(|n| n == name) {
            contexts.push(name.to_owned());
        }
    }
    let restrictions = &v["restrictions"];
    let names = |key: &str, field: &str| -> Vec<String> {
        restrictions[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|u| u[field].as_str().map(str::to_owned))
            .collect()
    };
    let restricted = restrictions.is_object();
    BranchRules {
        protected: true,
        required_checks: Some(!contexts.is_empty()),
        rule: Some(branch.to_owned()),
        merge_allowlist: restricted.then(|| names("users", "login")),
        merge_teams: if restricted {
            names("teams", "slug")
        } else {
            Vec::new()
        },
        required_approvals: Some(count(
            &v["required_pull_request_reviews"]["required_approving_review_count"],
        )),
        block_outdated: Some(checks["strict"].as_bool() == Some(true)),
        required_contexts: Some(contexts),
        direct_push: Some(github_direct_push(v, restricted, &names)),
        force_push: v["allow_force_pushes"]["enabled"].as_bool().map(|on| {
            if on {
                Pushers::Writers
            } else {
                Pushers::Nobody
            }
        }),
    }
}

/// Who may push to a GitHub branch past pull requests. A rule that asks for pull requests takes
/// no direct push but from the accounts allowed to bypass it; push restrictions name who may push
/// otherwise. Without `enforce_admins` the rule does not hold for repository admins.
fn github_direct_push(
    v: &Value,
    restricted: bool,
    names: &dyn Fn(&str, &str) -> Vec<String>,
) -> Pushers {
    let reviews = &v["required_pull_request_reviews"];
    let mut pushers = if reviews.is_object() {
        let bypass = &reviews["bypass_pull_request_allowances"];
        let listed = |key: &str, field: &str| -> Vec<String> {
            bypass[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|u| u[field].as_str().map(str::to_owned))
                .collect()
        };
        let mut bypassing = listed("users", "login");
        bypassing.extend(listed("teams", "slug"));
        bypassing.extend(listed("apps", "slug"));
        bypassing
    } else if restricted {
        let mut pushers = names("users", "login");
        pushers.extend(names("teams", "slug"));
        pushers
    } else {
        return Pushers::Writers;
    };
    if v["enforce_admins"]["enabled"].as_bool() != Some(true) {
        pushers.insert(0, "admins".to_owned());
    }
    Pushers::named(pushers)
}

/// Highest access level of the token's user on a GitLab project (own or through the group).
fn gitlab_access(project: &Value) -> Option<u64> {
    ["project_access", "group_access"]
        .iter()
        .filter_map(|key| project["permissions"][key]["access_level"].as_u64())
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Dataport (2026-11-30): the rule Gitoodo created let every writer push to the base
    /// branch past pull requests. A new rule lets nobody push, on every forge.
    #[test]
    fn a_new_rule_lets_nobody_push_past_pull_requests() {
        let gitea = gitea_new_rule("dev");
        assert_eq!(gitea["enable_push"], json!(false));
        assert_eq!(gitea["enable_force_push"], json!(false));
        let github = github_new_rule(Value::Null);
        // A pull request is required (no approval), and admins are held to it too.
        assert_eq!(
            github["required_pull_request_reviews"],
            json!({"required_approving_review_count": 0})
        );
        assert_eq!(github["enforce_admins"], json!(true));
        assert_eq!(github["allow_force_pushes"], json!(false));
    }

    #[test]
    fn runner_lists_of_forgejo_and_gitea_are_read_alike() {
        let forgejo = json!([
            {"id": 1, "name": "nas", "status": "idle", "labels": ["nas-gate", "nas-gate-light"]},
            {"id": 2, "name": "win", "status": "offline", "labels": ["lab-win"]},
        ]);
        let gitea = json!({"total_count": 1, "runners": [
            {"id": 3, "name": "ubu", "status": "online", "labels": [{"id": 1, "name": "ubuntu-latest"}]},
            {"id": 4, "name": "new", "labels": ["docker"]},
        ]});
        let labels = |v: &Value| -> Vec<(Vec<String>, bool)> {
            gitea_runners(v)
                .into_iter()
                .map(|r| (r.labels, r.online))
                .collect()
        };
        assert_eq!(
            labels(&forgejo),
            vec![
                (vec!["nas-gate".into(), "nas-gate-light".into()], true),
                (vec!["lab-win".into()], false),
            ]
        );
        assert_eq!(
            labels(&gitea),
            vec![
                (vec!["ubuntu-latest".into()], true),
                (vec!["docker".into()], true),
            ]
        );
        assert!(labels(&json!({"message": "x"})).is_empty());
    }
}
