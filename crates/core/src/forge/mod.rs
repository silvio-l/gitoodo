//! Forge adapters: one trait, one implementation per API family.

pub mod attachments;
pub mod audit;
pub mod branches;
pub mod candidates;
pub mod check_logs;
pub mod comment_cache;
pub mod error;
pub mod gitea;
pub mod github;
pub mod gitlab;
pub mod glob;
pub mod host_gate;
pub mod http;
mod issue_listing;
pub mod maintenance;
pub mod once;
mod open_items;
pub mod pulls;
pub mod read_cache;
pub mod release;
pub mod repo_delete;
pub mod resolve;
pub mod review;
pub mod rights;
pub mod runner_api;
pub mod scopes;
pub mod search;
pub mod settings;
pub mod setup;
pub mod stats;
pub mod system_accounts;
pub mod url;
pub mod worker_setup;

use async_trait::async_trait;

use crate::orchestration::trust::Permission;

pub use error::ForgeError;
pub use http::RetryPolicy;

use crate::model::{
    Comment, FailedCheck, ForgeKind, Issue, IssueEdit, IssueKind, IssueQuery, LabelCount,
    MergeMethod, MergeOptions, NewIssue, NewPull, PullState, PullStatus, Repo, RequiredChecks,
    User,
};

/// Everything the app needs from a forge. Reads, plus the write calls the workflow needs: comment,
/// close, reopen, label, assign, create/edit issues, open and merge pulls. URLs in the returned models are
/// exactly as the API reported them; run them through [`url::rewrite_origin`] before showing or
/// opening them. Refusals (conflict, branch protection, unknown label) come back as
/// [`ForgeError::Rejected`] with the forge's reason.
#[async_trait]
pub trait ForgeAdapter: Send + Sync {
    /// Distinguish the two servers that share the Gitea API.
    async fn is_forgejo(&self) -> Result<bool, ForgeError> {
        Ok(false)
    }

    /// Complete issue history and milestone membership for daemon reconciliation.
    async fn managed_issues(
        &self,
        repo: &Repo,
    ) -> Result<Vec<maintenance::ManagedIssue>, ForgeError> {
        let _ = repo;
        Err(unsupported())
    }

    /// Open and close times of the issues closed since `since`, for the overview metrics.
    async fn closed_issue_times(
        &self,
        repo: &Repo,
        since: time::OffsetDateTime,
    ) -> Result<Vec<crate::metrics::IssueTimes>, ForgeError> {
        let _ = (repo, since);
        Err(unsupported())
    }

    /// Issues and pulls in any state touched since `since`, for the loop metrics (#702).
    async fn recent_threads(
        &self,
        repo: &Repo,
        since: time::OffsetDateTime,
    ) -> Result<Vec<crate::metrics::loops::ThreadHead>, ForgeError> {
        let _ = (repo, since);
        Err(unsupported())
    }

    /// Page `page` (1-based) of [`Self::recent_threads`]. The default reads everything as the
    /// only page.
    async fn recent_threads_page(
        &self,
        repo: &Repo,
        since: time::OffsetDateTime,
        page: u32,
    ) -> Result<crate::metrics::loops::ListingPage<crate::metrics::loops::ThreadHead>, ForgeError>
    {
        let items = if page == 1 {
            self.recent_threads(repo, since).await?
        } else {
            Vec::new()
        };
        Ok(crate::metrics::loops::ListingPage {
            items,
            total: None,
            has_next: false,
        })
    }

    /// Page `page` (1-based) of the comments on all issues and pulls of `repo` changed since
    /// `since`, each with its thread number, so the loop metrics need not read every thread
    /// (#337). Unsupported by default: callers then read the comments thread by thread.
    async fn repo_comments_page(
        &self,
        repo: &Repo,
        since: time::OffsetDateTime,
        page: u32,
    ) -> Result<crate::metrics::loops::ListingPage<(u64, Comment)>, ForgeError> {
        let _ = (repo, since, page);
        Err(unsupported())
    }

    async fn milestones(&self, repo: &Repo) -> Result<Vec<maintenance::Milestone>, ForgeError> {
        let _ = repo;
        Err(unsupported())
    }

    async fn repo_labels(&self, repo: &Repo) -> Result<Vec<maintenance::RepoLabel>, ForgeError> {
        let _ = repo;
        Err(unsupported())
    }

    /// Picker candidates (#728): see [`candidates::Catalog`]; `repo` is `None` for account-wide
    /// lists.
    async fn candidates(
        &self,
        repo: Option<&Repo>,
        catalog: candidates::Catalog,
        query: &str,
    ) -> Result<candidates::Candidates, ForgeError> {
        let _ = (repo, catalog, query);
        Err(unsupported())
    }

    /// Create or correct a repository label. `existing` identifies a repo-owned label.
    async fn put_repo_label(
        &self,
        repo: &Repo,
        existing: Option<&maintenance::RepoLabel>,
        label: &maintenance::LabelSpec,
    ) -> Result<(), ForgeError> {
        let _ = (repo, existing, label);
        Err(unsupported())
    }

    async fn delete_repo_label(
        &self,
        repo: &Repo,
        label: &maintenance::RepoLabel,
    ) -> Result<(), ForgeError> {
        let _ = (repo, label);
        Err(unsupported())
    }

    /// Merged pull requests that fixed `issue` ([`branches::BranchAdmin::fixing_pulls`]); none
    /// where the forge cannot tell.
    async fn fixing_pulls(
        &self,
        repo: &Repo,
        issue: u64,
        mentioned: &[u64],
    ) -> Result<Vec<branches::FixPull>, ForgeError> {
        let _ = (repo, issue, mentioned);
        Ok(Vec::new())
    }

    /// Issues and pull requests of `repo` in any state that `word` finds ([`search::Search`],
    /// #2368); none where the forge cannot search.
    async fn search_items(
        &self,
        repo: &Repo,
        word: &str,
    ) -> Result<Vec<search::FoundItem>, ForgeError> {
        let _ = (repo, word);
        Ok(Vec::new())
    }

    /// Issues and pulls in any state that carry the repository label `label` (#386).
    async fn label_usage(&self, repo: &Repo, label: &str) -> Result<u64, ForgeError> {
        let _ = (repo, label);
        Err(unsupported())
    }

    /// The name the forge gives the repository called `full_name` now: the new name after a
    /// rename or move, `None` when no repository answers to it (#2524).
    async fn repo_current_name(&self, full_name: &str) -> Result<Option<String>, ForgeError> {
        let _ = full_name;
        Err(unsupported())
    }

    /// The CI runners that may take the repository's jobs (Forgejo/Gitea Actions), so a workflow
    /// Gitoodo writes names a runner that exists.
    async fn ci_runners(&self, repo: &Repo) -> Result<settings::CiRunners, ForgeError> {
        let _ = repo;
        Err(unsupported())
    }

    /// Default branch, branch deletion after merge and the token's admin right (#380).
    async fn repo_settings(&self, repo: &Repo) -> Result<settings::RepoSettings, ForgeError> {
        let _ = repo;
        Err(unsupported())
    }

    /// Protection of `branch`; an unprotected branch is `Ok` with `protected == false`.
    async fn branch_rules(
        &self,
        repo: &Repo,
        branch: &str,
    ) -> Result<settings::BranchRules, ForgeError> {
        let _ = (repo, branch);
        Err(unsupported())
    }

    /// Changes one repository setting; idempotent. A setting the forge cannot change is
    /// [`ForgeError::Rejected`] with status 501.
    async fn apply_setting(
        &self,
        repo: &Repo,
        fix: &settings::SettingFix,
    ) -> Result<(), ForgeError> {
        let _ = (repo, fix);
        Err(unsupported())
    }

    /// Creates a repository (with an initial commit on `new.default_branch`) in an organisation
    /// or group, or in the token's own account (#398).
    async fn create_repo(&self, new: &setup::NewRepo) -> Result<Repo, ForgeError> {
        let _ = new;
        Err(unsupported())
    }

    /// Whether `path` exists on `branch`. A forge without file access is status 501.
    async fn repo_file_exists(
        &self,
        repo: &Repo,
        path: &str,
        branch: &str,
    ) -> Result<bool, ForgeError> {
        let _ = (repo, path, branch);
        Err(unsupported())
    }

    /// Creates `path` on `branch` with one commit; an existing file is left alone.
    async fn put_repo_file(
        &self,
        repo: &Repo,
        path: &str,
        branch: &str,
        content: &str,
        message: &str,
    ) -> Result<(), ForgeError> {
        let _ = (repo, path, branch, content, message);
        Err(unsupported())
    }

    /// Closes the milestone `id` (the identifier [`maintenance::Milestone::id`] carries).
    async fn close_milestone(&self, repo: &Repo, id: u64) -> Result<(), ForgeError> {
        let _ = (repo, id);
        Err(unsupported())
    }

    /// Creates an open milestone called `title`.
    async fn create_milestone(&self, repo: &Repo, title: &str) -> Result<(), ForgeError> {
        let _ = (repo, title);
        Err(unsupported())
    }

    async fn set_milestone(
        &self,
        repo: &Repo,
        number: u64,
        milestone: Option<u64>,
    ) -> Result<(), ForgeError> {
        let _ = (repo, number, milestone);
        Err(unsupported())
    }

    /// Creates an open milestone with description and due date and returns it (#1140).
    async fn create_milestone_with(
        &self,
        repo: &Repo,
        spec: &release::MilestoneSpec,
    ) -> Result<maintenance::Milestone, ForgeError> {
        let _ = (repo, spec);
        Err(unsupported())
    }

    /// Renames, re-describes, re-dates, closes or reopens `milestone` and returns it as the forge
    /// has it now. A GitLab group milestone is refused ([`maintenance::GROUP_MILESTONE`]).
    async fn edit_milestone(
        &self,
        repo: &Repo,
        milestone: &maintenance::Milestone,
        edit: &release::MilestoneEdit,
    ) -> Result<maintenance::Milestone, ForgeError> {
        let _ = (repo, milestone, edit);
        Err(unsupported())
    }

    /// Deletes `milestone` (#1476); the forge drops it from its issues itself. A GitLab group
    /// milestone is refused ([`maintenance::GROUP_MILESTONE`]). Only after the user confirmed it
    /// in the app (`orchestration::release_remove`).
    async fn delete_milestone(
        &self,
        repo: &Repo,
        milestone: &maintenance::Milestone,
    ) -> Result<(), ForgeError> {
        let _ = (repo, milestone);
        Err(unsupported())
    }

    /// The issues (no pulls) of `milestone` in any state, every page.
    async fn milestone_issues(
        &self,
        repo: &Repo,
        milestone: &maintenance::Milestone,
    ) -> Result<Vec<maintenance::ManagedIssue>, ForgeError> {
        let _ = (repo, milestone);
        Err(unsupported())
    }

    /// The tag `name` and the commit it points at; `None` when there is no such tag.
    async fn tag(&self, repo: &Repo, name: &str) -> Result<Option<release::TagRef>, ForgeError> {
        let _ = (repo, name);
        Err(unsupported())
    }

    /// The names of the repository's tags, every page, for the last released version (#1142).
    async fn tag_names(&self, repo: &Repo) -> Result<Vec<String>, ForgeError> {
        let _ = repo;
        Err(unsupported())
    }

    /// Creates a tag on a commit (annotated with a message). See [`release::ensure_tag`] for the
    /// idempotent form.
    async fn create_tag(
        &self,
        repo: &Repo,
        new: &release::NewTag,
    ) -> Result<release::TagRef, ForgeError> {
        let _ = (repo, new);
        Err(unsupported())
    }

    /// Deletes the tag `name` (#1476). Only for a tag Gitoodo made for a release that was never
    /// published; `orchestration::release_remove` checks that.
    async fn delete_tag(&self, repo: &Repo, name: &str) -> Result<(), ForgeError> {
        let _ = (repo, name);
        Err(unsupported())
    }

    /// When tag `name` was made (RFC 3339): the tagger's date of an annotated tag, else its
    /// commit's date; `None` without a tag or a date.
    async fn tag_date(&self, repo: &Repo, name: &str) -> Result<Option<String>, ForgeError> {
        let _ = (repo, name);
        Err(unsupported())
    }

    /// How many commits `head` has that `base` has not; `None` when the forge cannot compare.
    async fn commits_ahead(
        &self,
        repo: &Repo,
        base: &str,
        head: &str,
    ) -> Result<Option<u64>, ForgeError> {
        let _ = (repo, base, head);
        Err(unsupported())
    }

    /// The paths of a forge comparison of `base...head` (both SHAs); `None` when the forge
    /// cannot compare them (#1576). Not the net change on every forge, see
    /// [`release::ReleaseApi::changed_files`]; for a pull request use [`Self::pull_files`].
    async fn changed_files(
        &self,
        repo: &Repo,
        base: &str,
        head: &str,
    ) -> Result<Option<Vec<String>>, ForgeError> {
        let _ = (repo, base, head);
        Err(unsupported())
    }

    /// Replaces the tag `new.name` with one on `new.commit`. Only for a tag without a release;
    /// see [`release::replace_tag`] for the checked form.
    async fn move_tag(
        &self,
        repo: &Repo,
        new: &release::NewTag,
    ) -> Result<release::TagRef, ForgeError> {
        let _ = (repo, new);
        Err(unsupported())
    }

    /// The release of `tag`, drafts included; `None` when there is none.
    async fn release_by_tag(
        &self,
        repo: &Repo,
        tag: &str,
    ) -> Result<Option<release::ForgeRelease>, ForgeError> {
        let _ = (repo, tag);
        Err(unsupported())
    }

    /// Creates a forge release (a draft where supported; GitLab has none). See
    /// [`release::ensure_release`] for the idempotent form.
    async fn create_release(
        &self,
        repo: &Repo,
        new: &release::NewRelease,
    ) -> Result<release::ForgeRelease, ForgeError> {
        let _ = (repo, new);
        Err(unsupported())
    }

    /// Changes name, notes, draft or pre-release state of `release`.
    async fn edit_release(
        &self,
        repo: &Repo,
        release: &release::ForgeRelease,
        edit: &release::ReleaseEdit,
    ) -> Result<release::ForgeRelease, ForgeError> {
        let _ = (repo, release, edit);
        Err(unsupported())
    }

    /// The merged pull requests of `milestone`, for the release notes (#1145).
    async fn merged_pulls(
        &self,
        repo: &Repo,
        milestone: &maintenance::Milestone,
    ) -> Result<Vec<release::ReleasePull>, ForgeError> {
        let _ = (repo, milestone);
        Err(unsupported())
    }

    /// The head commit of `branch`; `None` when there is no such branch (#1145).
    async fn branch_head(&self, repo: &Repo, branch: &str) -> Result<Option<String>, ForgeError> {
        let _ = (repo, branch);
        Err(unsupported())
    }

    /// The text file `path` on `git_ref`; `None` when it does not exist there (#1145).
    async fn file_at(
        &self,
        repo: &Repo,
        path: &str,
        git_ref: &str,
    ) -> Result<Option<release::RepoFile>, ForgeError> {
        let _ = (repo, path, git_ref);
        Err(unsupported())
    }

    /// The entries at the top of the repository on `git_ref` (#2062), one page. A forge without
    /// file access is status 501.
    async fn root_entries(
        &self,
        repo: &Repo,
        git_ref: &str,
    ) -> Result<Vec<release::RepoEntry>, ForgeError> {
        let _ = (repo, git_ref);
        Err(unsupported())
    }

    /// The complete top-level tree of a commit, used to identify context files without following
    /// symlinks or relying on the browsing limit.
    async fn context_root_entries(
        &self,
        repo: &Repo,
        commit: &str,
    ) -> Result<Vec<release::RepoEntry>, ForgeError> {
        self.root_entries(repo, commit).await
    }
    /// The entries of a repository directory at a revision, for read-only browsing.
    async fn directory_entries(
        &self,
        repo: &Repo,
        git_ref: &str,
        path: &str,
    ) -> Result<Vec<release::RepoEntry>, ForgeError> {
        if path.is_empty() {
            self.root_entries(repo, git_ref).await
        } else {
            Err(unsupported())
        }
    }

    /// Writes one file as one commit on a new branch from the base (#1145); never on the base.
    async fn commit_file(
        &self,
        repo: &Repo,
        commit: &release::FileCommit,
    ) -> Result<(), ForgeError> {
        let _ = (repo, commit);
        Err(unsupported())
    }

    /// Writes several files as one change on a new branch from the base (#2241); never on the
    /// base.
    async fn commit_files(
        &self,
        repo: &Repo,
        commit: &release::FilesCommit,
    ) -> Result<(), ForgeError> {
        let _ = (repo, commit);
        Err(unsupported())
    }

    /// The permission `login` really holds on the repository (spec 5.3). Callers treat an error
    /// as [`Permission::Unknown`] (untrusted).
    async fn user_permission(&self, repo: &Repo, login: &str) -> Result<Permission, ForgeError> {
        let _ = (repo, login);
        Err(unsupported())
    }

    /// Login of whoever last added one of `labels` to pull request `number`, from its label
    /// events ([`pulls::label_adder`]). `None` where the forge keeps no such record, or none
    /// names one: the care order of a pull request whose author was deleted then stays refused.
    async fn label_adder(
        &self,
        repo: &Repo,
        number: u64,
        labels: &[String],
    ) -> Result<Option<String>, ForgeError> {
        let _ = (repo, number, labels);
        Ok(None)
    }

    /// When commit `sha` of `repo` was made ([`pulls::commit_date`]): how long a pull request's
    /// branch has rested. `None` where the forge does not say.
    async fn commit_date(
        &self,
        repo: &Repo,
        sha: &str,
    ) -> Result<Option<time::OffsetDateTime>, ForgeError> {
        let _ = (repo, sha);
        Ok(None)
    }

    /// When pull request `number` of `repo` was opened ([`pulls::opened`]); `None` where the
    /// forge does not say.
    async fn pull_opened(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Option<time::OffsetDateTime>, ForgeError> {
        let _ = (repo, number);
        Ok(None)
    }

    /// Whether `login` is a member of the organisation owning `repo` (#599: org members are
    /// trusted by default). `false` where the owner is a person or the forge has no such lookup;
    /// GitLab's inherited group members already show in [`Self::user_permission`].
    async fn org_member(&self, repo: &Repo, login: &str) -> Result<bool, ForgeError> {
        let _ = (repo, login);
        Ok(false)
    }

    /// The user the token belongs to (also the token validity check).
    async fn current_user(&self) -> Result<User, ForgeError>;

    /// Required scopes the token lacks. Forges that cannot reveal this return an empty list.
    async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError>;

    /// Optional scopes beyond reading and answering that the token lacks (#978): writing
    /// (Forgejo/Gitea `write:repository`) and creating or deleting repositories (Forgejo/Gitea
    /// `write:organization`, GitHub `delete_repo`); [`scopes::classify`] tells them apart. Kept
    /// apart from [`Self::missing_scopes`], whose non-empty answer means reading or answering
    /// fails. Forges that cannot reveal them (or need nothing beyond `missing_scopes`) return none.
    async fn missing_extra_scopes(&self) -> Result<Vec<String>, ForgeError> {
        Ok(Vec::new())
    }

    /// All repos the token can see (every page).
    async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError>;

    /// Open issues and/or pulls of one repo matching `query` (every page).
    async fn list_issues(&self, repo: &Repo, query: &IssueQuery) -> Result<Vec<Issue>, ForgeError>;

    /// Every open issue and pull of one repo, unfiltered, for the app's sync (#1695). Inside a
    /// read scope Forgejo, Gitea, GitHub and GitLab keep the listing and read only what changed
    /// since the last read ([`open_items`]); by default every call reads every page.
    async fn open_items(&self, repo: &Repo) -> Result<Vec<Issue>, ForgeError> {
        self.list_issues(repo, &IssueQuery::default()).await
    }

    /// Page `page` (from 1) of the repo's closed issues and pulls together, most recently
    /// updated first where the forge can sort so. The repo page lists them on request (#492),
    /// one page at a time instead of every page of a large history.
    async fn closed_page(
        &self,
        repo: &Repo,
        page: u32,
    ) -> Result<crate::model::IssuePage, ForgeError> {
        let _ = (repo, page);
        Err(unsupported())
    }

    /// [`Self::closed_page`] without the count of the whole history (`total` may be `None`):
    /// for lists that only page on, such as the board's done issues (#1458). Saves GitHub its
    /// search requests; elsewhere the count comes with the page anyway.
    async fn closed_page_uncounted(
        &self,
        repo: &Repo,
        page: u32,
    ) -> Result<crate::model::IssuePage, ForgeError> {
        self.closed_page(repo, page).await
    }

    /// One issue or pull by number. `kind` is required because GitLab numbers issues and merge
    /// requests independently (the same `iid` can exist twice).
    async fn get_issue(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
    ) -> Result<Issue, ForgeError>;

    /// Comments of an issue or pull, oldest first (every page).
    async fn list_comments(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
    ) -> Result<Vec<Comment>, ForgeError>;

    /// The issues that block issue `number` by the forge's own dependency feature (Forgejo and
    /// Gitea issue dependencies, GitHub "blocked by", GitLab "is blocked by" links), as
    /// `(full repository name, number)`, open or closed. Empty where the forge or the repository
    /// has no such feature; [`crate::orchestration::dependencies`] treats them like a
    /// `Depends on` line.
    async fn issue_blockers(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Vec<(String, u64)>, ForgeError> {
        let _ = (repo, number);
        Ok(Vec::new())
    }

    /// Removes `blocker` (`(full repository name, number)`, as [`ForgeAdapter::issue_blockers`]
    /// names it) from the forge's own dependencies of issue `number` (#2109: a person's answer to
    /// a cycle question takes the edge out). Succeeds when the forge no longer lists it.
    async fn remove_issue_blocker(
        &self,
        repo: &Repo,
        number: u64,
        blocker: &(String, u64),
    ) -> Result<(), ForgeError> {
        let _ = (repo, number, blocker);
        Err(unsupported())
    }

    async fn post_comment(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        body: &str,
    ) -> Result<Comment, ForgeError>;

    /// Replaces the body of comment `id` on issue or pull `number`, so one note stays one note
    /// (#1493: the resolver's note per run). Same permission as [`ForgeAdapter::post_comment`].
    async fn edit_comment(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        id: u64,
        body: &str,
    ) -> Result<(), ForgeError> {
        let _ = (repo, number, kind, id, body);
        Err(unsupported())
    }

    /// Closes an issue or pull. Needs the same token permission as [`ForgeAdapter::post_comment`].
    async fn close_issue(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
    ) -> Result<(), ForgeError>;

    /// Reopens a closed issue or pull (the undo of [`ForgeAdapter::close_issue`]); same
    /// permission. Succeeds on an issue that is already open.
    async fn reopen_issue(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
    ) -> Result<(), ForgeError> {
        let _ = (repo, number, kind);
        Err(unsupported())
    }

    /// Adds labels (by name) to an issue or pull; labels already set stay. Gitea rejects names
    /// that do not exist in the repo or its organisation; GitHub and GitLab create them.
    async fn add_labels(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        labels: &[String],
    ) -> Result<(), ForgeError> {
        let _ = (repo, number, kind, labels);
        Err(unsupported())
    }

    /// Removes one label by name. Succeeds when the label is not set.
    async fn remove_label(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        label: &str,
    ) -> Result<(), ForgeError> {
        let _ = (repo, number, kind, label);
        Err(unsupported())
    }

    /// Replaces the assignees (logins); an empty list unassigns everybody.
    async fn set_assignees(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        assignees: &[String],
    ) -> Result<(), ForgeError> {
        let _ = (repo, number, kind, assignees);
        Err(unsupported())
    }

    /// Adds `login` to the assignees and keeps everyone already assigned. The default reads the
    /// issue fresh and writes the union (Gitea/Forgejo and GitLab have no additive endpoint);
    /// GitHub adds atomically.
    async fn add_assignee(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        login: &str,
    ) -> Result<(), ForgeError> {
        let issue = self.get_issue(repo, number, kind).await?;
        if issue
            .assignees
            .iter()
            .any(|a| a.eq_ignore_ascii_case(login))
        {
            return Ok(());
        }
        let mut all = issue.assignees;
        all.push(login.to_owned());
        self.set_assignees(repo, number, kind, &all).await
    }

    /// Removes only `login` from the assignees; the others stay. Default as
    /// [`ForgeAdapter::add_assignee`]; GitHub removes atomically.
    async fn remove_assignee(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        login: &str,
    ) -> Result<(), ForgeError> {
        let issue = self.get_issue(repo, number, kind).await?;
        if !issue
            .assignees
            .iter()
            .any(|a| a.eq_ignore_ascii_case(login))
        {
            return Ok(());
        }
        let rest: Vec<String> = issue
            .assignees
            .into_iter()
            .filter(|a| !a.eq_ignore_ascii_case(login))
            .collect();
        self.set_assignees(repo, number, kind, &rest).await
    }

    /// Creates an issue with its labels and assignees.
    async fn create_issue(&self, repo: &Repo, new: &NewIssue) -> Result<Issue, ForgeError> {
        let _ = (repo, new);
        Err(unsupported())
    }

    /// Changes title and/or body of an issue or pull.
    async fn update_issue(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        edit: &IssueEdit,
    ) -> Result<Issue, ForgeError> {
        let _ = (repo, number, kind, edit);
        Err(unsupported())
    }

    /// Opens a pull/merge request; the result has `kind == Pull`.
    async fn open_pull(&self, repo: &Repo, new: &NewPull) -> Result<Issue, ForgeError> {
        let _ = (repo, new);
        Err(unsupported())
    }

    /// Merges a pull/merge request now. A refusal (conflict, failing required checks, protection)
    /// is [`ForgeError::Rejected`]. GitLab has no rebase merge and rejects it.
    ///
    /// With `head_sha` the merge is pinned: the forge refuses it when the head moved since the
    /// checks were read (Gitea `head_commit_id`, GitHub/GitLab `sha`).
    async fn merge_pull(
        &self,
        repo: &Repo,
        number: u64,
        method: MergeMethod,
        head_sha: Option<&str>,
    ) -> Result<(), ForgeError> {
        let _ = (repo, number, method, head_sha);
        Err(unsupported())
    }

    /// Whether the pull request is still open, was merged (by anyone: Gitoodo, auto-merge, a
    /// human) or was closed without a merge.
    async fn pull_state(&self, repo: &Repo, number: u64) -> Result<PullState, ForgeError> {
        let _ = (repo, number);
        Err(unsupported())
    }

    /// Current head commit of the pull request's branch.
    async fn pull_head_sha(&self, repo: &Repo, number: u64) -> Result<String, ForgeError> {
        let _ = (repo, number);
        Err(unsupported())
    }

    /// Target (base) branch name of pull request `number`.
    async fn pull_base_branch(&self, repo: &Repo, number: u64) -> Result<String, ForgeError> {
        let _ = (repo, number);
        Err(unsupported())
    }

    /// How many files the pull request changes against its base (#1880); `None` when the forge
    /// does not say (GitLab counts asynchronously, so it is not trusted for "nothing").
    async fn pull_changed_files(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Option<u64>, ForgeError> {
        let _ = (repo, number);
        Ok(None)
    }

    /// The files pull request `number` changes in net (against its merge base, renames with
    /// both paths), all pages: the list every decision about a pull request uses (#3001).
    /// `None` while the forge has not computed it yet.
    async fn pull_files(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Option<pulls::PullFiles>, ForgeError> {
        let _ = (repo, number);
        Err(unsupported())
    }

    /// Merge methods the repo allows and whether the forge has its own auto-merge.
    async fn merge_options(&self, repo: &Repo) -> Result<MergeOptions, ForgeError> {
        let _ = repo;
        Err(unsupported())
    }

    /// Asks the forge to merge `number` with `method` once its branch protection is satisfied
    /// (GitHub auto-merge, GitLab "merge when pipeline succeeds", Gitea "merge when checks
    /// succeed"). The forge's own rules stay in force; a refusal is [`ForgeError::Rejected`].
    async fn enable_auto_merge(
        &self,
        repo: &Repo,
        number: u64,
        method: MergeMethod,
    ) -> Result<(), ForgeError> {
        let _ = (repo, number, method);
        Err(unsupported())
    }

    /// Whether the pull's head already contains the current head of its target branch.
    async fn is_up_to_date(&self, repo: &Repo, number: u64) -> Result<bool, ForgeError> {
        let _ = (repo, number);
        Err(unsupported())
    }

    /// Asks the forge to rebase the pull's branch onto its target itself (GitLab; only used where
    /// [`MergeOptions::linear`] is set). A branch the forge cannot rebase (conflict) is
    /// [`ForgeError::Rejected`].
    async fn rebase_pull(&self, repo: &Repo, number: u64) -> Result<(), ForgeError> {
        let _ = (repo, number);
        Err(unsupported())
    }

    /// The status checks that gate merging `number`, with their current result.
    async fn required_checks(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<RequiredChecks, ForgeError> {
        let _ = (repo, number);
        Err(unsupported())
    }

    /// The checks reported on commit `sha` (statuses, and GitHub's check runs), read the way
    /// [`ForgeAdapter::required_checks`] reads them on a pull request's head. A commit without
    /// any is an empty list. The merge diagnosis uses it on the base branch's head to tell a
    /// required check that never reports from one that skipped a single commit
    /// ([`crate::merge_block::reported_elsewhere`]). Forges without support return an error.
    async fn commit_checks(
        &self,
        repo: &Repo,
        sha: &str,
    ) -> Result<Vec<crate::model::CheckResult>, ForgeError> {
        let _ = (repo, sha);
        Err(unsupported())
    }

    /// Every state the checks of commit `sha` reported, older ones included (#2137): a check
    /// started again reports anew, and an earlier success on the same commit tells a flaky
    /// failure from a real one ([`crate::flaky`]). Forgejo and Gitea list every status of the
    /// commit, GitHub its statuses and all its check runs. Forges without support list none.
    async fn check_history(
        &self,
        repo: &Repo,
        sha: &str,
    ) -> Result<Vec<crate::model::CheckResult>, ForgeError> {
        let _ = (repo, sha);
        Ok(Vec::new())
    }

    /// Starts CI for the current head of pull request `number` once more, for a required check
    /// that reported on other commits and not on this one ([`crate::merge_block`]). The default,
    /// which Forgejo, Gitea and GitHub use, closes and reopens the pull request: its `reopened`
    /// event starts the pull request workflows anew, where re-running the skipped run would replay
    /// the event that skipped it. A reopen that fails is tried once more, so the pull request is
    /// not left closed. GitLab creates a new pipeline for the merge request instead.
    ///
    /// # Errors
    /// The forge refused or failed the close, the reopen or the pipeline.
    async fn rerun_checks(&self, repo: &Repo, number: u64) -> Result<CheckRerun, ForgeError> {
        self.close_issue(repo, number, IssueKind::Pull).await?;
        if let Err(first) = self.reopen_issue(repo, number, IssueKind::Pull).await {
            tracing::warn!(
                event = "forge.reopen_retry",
                category = first.category(),
                "the pull request was closed and its reopen failed; trying once more"
            );
            self.reopen_issue(repo, number, IssueKind::Pull).await?;
        }
        Ok(CheckRerun::Reopened)
    }

    /// The raw ends of the CI job logs behind `checks` (#1568): at most `max_jobs` logs, each
    /// the last `keep` bytes, read through the forge API ([`check_logs`]). Unredacted: the
    /// caller cleans them ([`crate::failed_checks::excerpt`]) before anyone sees them. A check
    /// whose log is unknown or unreadable is left out; forges without support return none.
    async fn failed_job_logs(
        &self,
        repo: &Repo,
        checks: &[FailedCheck],
        max_jobs: usize,
        keep: usize,
    ) -> Result<Vec<check_logs::JobLog>, ForgeError> {
        let _ = (repo, checks, max_jobs, keep);
        Ok(Vec::new())
    }

    /// Approvals on `number` that count for the branch protection (#942): one per reviewer whose
    /// latest review approves (Forgejo/Gitea: only official, not stale or dismissed ones).
    async fn pull_approvals(&self, repo: &Repo, number: u64) -> Result<u32, ForgeError> {
        let _ = (repo, number);
        Err(unsupported())
    }

    /// Facts of pull request `number` for the repository approval policy (#2135): head SHA,
    /// target branch, PR and commit authors, changed files with line counts, and content-only
    /// diff fingerprint.
    async fn pull_facts(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<crate::approvals::PullFacts, ForgeError> {
        let _ = (repo, number);
        Err(unsupported())
    }

    /// Active approvals on pull request `number` with reviewer login and reviewed commit SHA
    /// (#2135), so the approval policy can check eligibility and diff-change expiration.
    async fn pull_review_approvals(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Vec<crate::approvals::ForgeApproval>, ForgeError> {
        let _ = (repo, number);
        Ok(Vec::new())
    }

    /// Member logins of `team` (`org/team` on GitHub/Forgejo/Gitea, group path on GitLab) for
    /// `from:` rules in `.gitoodo/approvals.yml` (#2135). Empty when unsupported or not found.
    async fn team_members(&self, repo: &Repo, team: &str) -> Result<Vec<String>, ForgeError> {
        let _ = (repo, team);
        Ok(Vec::new())
    }

    /// The review feedback on pull request `number` (#1567): reviews that ask for changes, line
    /// comments and conversation comments, oldest first ([`review::ReviewItem`]).
    async fn review_feedback(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Vec<review::ReviewItem>, ForgeError> {
        let _ = (repo, number);
        Err(unsupported())
    }

    /// Answers `item` on pull request `number` with `body`: in its thread where the forge has
    /// one, else on the conversation ([`review::conversation_reply`]).
    async fn reply_review(
        &self,
        repo: &Repo,
        number: u64,
        item: &review::ReviewItem,
        body: &str,
    ) -> Result<(), ForgeError> {
        let _ = (repo, item);
        let text = review::conversation_reply(item, body);
        self.post_comment(repo, number, IssueKind::Pull, &text)
            .await
            .map(|_| ())
    }

    /// Resolves the thread of `item`; `false` where the forge cannot (no thread, no API).
    async fn resolve_review(
        &self,
        repo: &Repo,
        number: u64,
        item: &review::ReviewItem,
    ) -> Result<bool, ForgeError> {
        let _ = (repo, number, item);
        Ok(false)
    }

    /// Sets the status check `status` on commit `sha` (#2134): a new state replaces the earlier
    /// one of the same context. Forges without support return an error.
    async fn set_commit_status(
        &self,
        repo: &Repo,
        sha: &str,
        status: &review::CommitStatus,
    ) -> Result<(), ForgeError> {
        let _ = (repo, sha, status);
        Err(unsupported())
    }

    /// Posts `notes` as line comments of one review on pull request `number` at head `sha`,
    /// with `body` as the review's text where the forge has one (#2134). The answer says per
    /// note whether it went on its line; a forge that refuses the whole review is asked note
    /// by note. Forges without line comments return an error; the caller lists the notes in
    /// its summary instead.
    async fn post_line_review(
        &self,
        repo: &Repo,
        number: u64,
        sha: &str,
        body: &str,
        notes: &[review::LineNote],
    ) -> Result<Vec<bool>, ForgeError> {
        let _ = (repo, number, sha, body, notes);
        Err(unsupported())
    }

    /// Open-issue count for each of `labels` in `repo`, in the given order.
    async fn label_counts(
        &self,
        repo: &Repo,
        labels: &[String],
    ) -> Result<Vec<LabelCount>, ForgeError>;

    /// Open pull/merge requests of `repo` with linked issues, checks summary and mergeability.
    /// Forges without support return an empty list.
    async fn open_pulls(&self, repo: &Repo) -> Result<Vec<PullStatus>, ForgeError> {
        let _ = repo;
        Ok(Vec::new())
    }

    /// Remote branches named `<prefix>/…` (#771). Forges without support list none, so the
    /// remote cleanup does nothing there.
    async fn list_branches(
        &self,
        repo: &Repo,
        prefix: &str,
    ) -> Result<Vec<branches::RemoteBranch>, ForgeError> {
        let _ = (repo, prefix);
        Ok(Vec::new())
    }

    /// Head branches of the open pull/merge requests of `repo` (#771).
    async fn open_pull_heads(&self, repo: &Repo) -> Result<Vec<String>, ForgeError> {
        let _ = repo;
        Err(unsupported())
    }

    /// The open and the recently merged pull/merge requests of `repo` with their head branches
    /// (#1543, the Storage page's worktree facts).
    async fn branch_pulls(&self, repo: &Repo) -> Result<Vec<branches::BranchPull>, ForgeError> {
        let _ = repo;
        Err(unsupported())
    }

    /// Numbers of at most `limit` open pull requests into `base`, newest first, read with one
    /// listing call (#942). Forges without support return an error.
    async fn open_pulls_into(
        &self,
        repo: &Repo,
        base: &str,
        limit: usize,
    ) -> Result<Vec<u64>, ForgeError> {
        let _ = (repo, base, limit);
        Err(unsupported())
    }

    /// Deletes the remote branch `branch`; a branch that is gone already is fine (#771).
    async fn delete_remote_branch(&self, repo: &Repo, branch: &str) -> Result<(), ForgeError> {
        let _ = (repo, branch);
        Err(unsupported())
    }

    /// When this forge takes files for an issue (#1459); test doubles have none.
    fn attachment_support(&self) -> attachments::AttachmentSupport {
        attachments::AttachmentSupport::None
    }

    /// Uploads one file for an issue: to issue `number` where the forge attaches files to an
    /// issue ([`attachments::AttachmentSupport::OnIssue`]), else to the project (`number` is
    /// ignored). Never repeated on its own: a second attempt would attach the file twice.
    async fn upload_attachment(
        &self,
        repo: &Repo,
        number: Option<u64>,
        file: &http::MultipartFile<'_>,
    ) -> Result<attachments::Attached, ForgeError> {
        let _ = (repo, number, file);
        Err(unsupported())
    }

    /// The files of issue `number` whose text is `body`: the issue's own files where the forge
    /// lists them, else the upload links in `body`. Empty where the forge has no issue files.
    async fn issue_attachments(
        &self,
        repo: &Repo,
        number: u64,
        body: &str,
    ) -> Result<Vec<attachments::Attached>, ForgeError> {
        let _ = (repo, number, body);
        Ok(Vec::new())
    }

    /// Reads one file of [`ForgeAdapter::issue_attachments`], at most `max` bytes, from the
    /// account's own forge address only.
    async fn download_attachment(
        &self,
        repo: &Repo,
        file: &attachments::Attached,
        max: usize,
    ) -> Result<Vec<u8>, ForgeError> {
        let _ = (repo, file, max);
        Err(unsupported())
    }
}

/// How [`ForgeAdapter::rerun_checks`] started CI anew.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckRerun {
    /// The pull request was closed and reopened (Forgejo, Gitea, GitHub).
    Reopened,
    /// A new pipeline was created for the merge request (GitLab).
    NewPipeline,
}

impl CheckRerun {
    /// Stable name for the log.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Reopened => "reopened",
            Self::NewPipeline => "new_pipeline",
        }
    }
}

/// Default of the write calls: the three real adapters override all of them; test doubles that
/// never write need not.
fn unsupported() -> ForgeError {
    ForgeError::Rejected {
        status: 501,
        message: "not supported by this adapter".to_owned(),
    }
}

/// [`adapter_for`] whose writes are logged to the forge-write activity log (#568) under
/// `reason` (who writes: `classifier`, `dispatcher`, `worker`). Without a state folder the adapter
/// is returned unlogged.
///
/// # Errors
/// `InvalidBaseUrl` for a bad address.
pub fn audited_adapter_for(
    kind: ForgeKind,
    base_url: &str,
    token: &str,
    reason: &str,
) -> Result<Box<dyn ForgeAdapter>, ForgeError> {
    let adapter = adapter_for(kind, base_url, token)?;
    Ok(match crate::paths::state_dir() {
        Ok(dir) => Box::new(audit::AuditedAdapter::new(adapter, dir, reason)),
        Err(_) => adapter,
    })
}

/// Create the adapter for an account.
///
/// # Errors
/// `InvalidBaseUrl` for a bad address.
pub fn adapter_for(
    kind: ForgeKind,
    base_url: &str,
    token: &str,
) -> Result<Box<dyn ForgeAdapter>, ForgeError> {
    match kind {
        ForgeKind::Gitea => Ok(Box::new(
            gitea::GiteaAdapter::new(base_url, token)?.with_retry(RetryPolicy::standard()),
        )),
        ForgeKind::GitHub => Ok(Box::new(
            github::GithubAdapter::new(base_url, token)?.with_retry(RetryPolicy::standard()),
        )),
        ForgeKind::GitLab => Ok(Box::new(
            gitlab::GitLabAdapter::new(base_url, token)?.with_retry(RetryPolicy::standard()),
        )),
    }
}
