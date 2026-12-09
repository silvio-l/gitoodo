//! Forge adapter that logs every write to the forge-write activity log (#568). Reads and the
//! results pass through unchanged; a write is recorded with its outcome after it ran.

use super::*;
use std::path::PathBuf;

pub struct AuditedAdapter {
    inner: Box<dyn ForgeAdapter>,
    state_dir: PathBuf,
    reason: String,
}

impl AuditedAdapter {
    /// `reason` names who writes and why (`classifier`, `dispatcher: merge`); it lands in every
    /// record.
    #[must_use]
    pub fn new(inner: Box<dyn ForgeAdapter>, state_dir: PathBuf, reason: &str) -> Self {
        Self {
            inner,
            state_dir,
            reason: reason.to_owned(),
        }
    }

    fn log<T>(
        &self,
        repo: &str,
        item: Option<u64>,
        action: &str,
        detail: Option<String>,
        result: &Result<T, ForgeError>,
    ) {
        crate::forge_log::record_in(
            &self.state_dir,
            &crate::forge_log::WriteRecord::new(
                repo,
                item,
                action,
                detail,
                &self.reason,
                result.is_ok(),
            ),
        );
    }
}

#[async_trait]
impl ForgeAdapter for AuditedAdapter {
    async fn is_forgejo(&self) -> Result<bool, ForgeError> {
        self.inner.is_forgejo().await
    }

    async fn managed_issues(
        &self,
        repo: &Repo,
    ) -> Result<Vec<maintenance::ManagedIssue>, ForgeError> {
        self.inner.managed_issues(repo).await
    }

    async fn recent_threads(
        &self,
        repo: &Repo,
        since: time::OffsetDateTime,
    ) -> Result<Vec<crate::metrics::loops::ThreadHead>, ForgeError> {
        self.inner.recent_threads(repo, since).await
    }

    async fn recent_threads_page(
        &self,
        repo: &Repo,
        since: time::OffsetDateTime,
        page: u32,
    ) -> Result<crate::metrics::loops::ListingPage<crate::metrics::loops::ThreadHead>, ForgeError>
    {
        self.inner.recent_threads_page(repo, since, page).await
    }

    async fn repo_comments_page(
        &self,
        repo: &Repo,
        since: time::OffsetDateTime,
        page: u32,
    ) -> Result<crate::metrics::loops::ListingPage<(u64, Comment)>, ForgeError> {
        self.inner.repo_comments_page(repo, since, page).await
    }

    async fn closed_issue_times(
        &self,
        repo: &Repo,
        since: time::OffsetDateTime,
    ) -> Result<Vec<crate::metrics::IssueTimes>, ForgeError> {
        self.inner.closed_issue_times(repo, since).await
    }

    async fn milestones(&self, repo: &Repo) -> Result<Vec<maintenance::Milestone>, ForgeError> {
        self.inner.milestones(repo).await
    }

    async fn repo_labels(&self, repo: &Repo) -> Result<Vec<maintenance::RepoLabel>, ForgeError> {
        self.inner.repo_labels(repo).await
    }

    async fn candidates(
        &self,
        repo: Option<&Repo>,
        catalog: candidates::Catalog,
        query: &str,
    ) -> Result<candidates::Candidates, ForgeError> {
        self.inner.candidates(repo, catalog, query).await
    }

    async fn put_repo_label(
        &self,
        repo: &Repo,
        existing: Option<&maintenance::RepoLabel>,
        label: &maintenance::LabelSpec,
    ) -> Result<(), ForgeError> {
        let result = self.inner.put_repo_label(repo, existing, label).await;
        self.log(
            repo.full_name.as_str(),
            None,
            "label_define",
            Some(label.name.clone()),
            &result,
        );
        result
    }

    async fn delete_repo_label(
        &self,
        repo: &Repo,
        label: &maintenance::RepoLabel,
    ) -> Result<(), ForgeError> {
        let result = self.inner.delete_repo_label(repo, label).await;
        self.log(
            repo.full_name.as_str(),
            None,
            "label_delete",
            Some(label.spec.name.clone()),
            &result,
        );
        result
    }

    async fn search_items(
        &self,
        repo: &Repo,
        word: &str,
    ) -> Result<Vec<search::FoundItem>, ForgeError> {
        self.inner.search_items(repo, word).await
    }

    async fn label_usage(&self, repo: &Repo, label: &str) -> Result<u64, ForgeError> {
        self.inner.label_usage(repo, label).await
    }

    async fn repo_current_name(&self, full_name: &str) -> Result<Option<String>, ForgeError> {
        self.inner.repo_current_name(full_name).await
    }

    async fn repo_settings(&self, repo: &Repo) -> Result<settings::RepoSettings, ForgeError> {
        self.inner.repo_settings(repo).await
    }

    async fn ci_runners(&self, repo: &Repo) -> Result<settings::CiRunners, ForgeError> {
        self.inner.ci_runners(repo).await
    }

    async fn branch_rules(
        &self,
        repo: &Repo,
        branch: &str,
    ) -> Result<settings::BranchRules, ForgeError> {
        self.inner.branch_rules(repo, branch).await
    }

    async fn apply_setting(
        &self,
        repo: &Repo,
        fix: &settings::SettingFix,
    ) -> Result<(), ForgeError> {
        let result = self.inner.apply_setting(repo, fix).await;
        self.log(
            repo.full_name.as_str(),
            None,
            "setting_apply",
            None,
            &result,
        );
        result
    }

    async fn create_repo(&self, new: &setup::NewRepo) -> Result<Repo, ForgeError> {
        let result = self.inner.create_repo(new).await;
        self.log("", None, "repo_create", Some(new.name.clone()), &result);
        result
    }

    async fn repo_file_exists(
        &self,
        repo: &Repo,
        path: &str,
        branch: &str,
    ) -> Result<bool, ForgeError> {
        self.inner.repo_file_exists(repo, path, branch).await
    }

    async fn put_repo_file(
        &self,
        repo: &Repo,
        path: &str,
        branch: &str,
        content: &str,
        message: &str,
    ) -> Result<(), ForgeError> {
        let result = self
            .inner
            .put_repo_file(repo, path, branch, content, message)
            .await;
        self.log(
            repo.full_name.as_str(),
            None,
            "file_put",
            Some(path.to_owned()),
            &result,
        );
        result
    }

    async fn close_milestone(&self, repo: &Repo, id: u64) -> Result<(), ForgeError> {
        let result = self.inner.close_milestone(repo, id).await;
        self.log(
            repo.full_name.as_str(),
            None,
            "milestone_close",
            Some(id.to_string()),
            &result,
        );
        result
    }

    async fn set_milestone(
        &self,
        repo: &Repo,
        number: u64,
        milestone: Option<u64>,
    ) -> Result<(), ForgeError> {
        let result = self.inner.set_milestone(repo, number, milestone).await;
        self.log(
            repo.full_name.as_str(),
            Some(number),
            "milestone_set",
            Some(milestone.map_or_else(|| "none".to_owned(), |m| m.to_string())),
            &result,
        );
        result
    }

    async fn create_milestone(&self, repo: &Repo, title: &str) -> Result<(), ForgeError> {
        let result = self.inner.create_milestone(repo, title).await;
        self.log(
            repo.full_name.as_str(),
            None,
            "milestone_create",
            Some(title.to_owned()),
            &result,
        );
        result
    }

    async fn create_milestone_with(
        &self,
        repo: &Repo,
        spec: &release::MilestoneSpec,
    ) -> Result<maintenance::Milestone, ForgeError> {
        let result = self.inner.create_milestone_with(repo, spec).await;
        self.log(
            repo.full_name.as_str(),
            None,
            "milestone_create",
            Some(spec.title.clone()),
            &result,
        );
        result
    }

    async fn edit_milestone(
        &self,
        repo: &Repo,
        milestone: &maintenance::Milestone,
        edit: &release::MilestoneEdit,
    ) -> Result<maintenance::Milestone, ForgeError> {
        let result = self.inner.edit_milestone(repo, milestone, edit).await;
        self.log(
            repo.full_name.as_str(),
            None,
            "milestone_edit",
            Some(format!("{}: {}", milestone.title, edit.summary())),
            &result,
        );
        result
    }

    async fn milestone_issues(
        &self,
        repo: &Repo,
        milestone: &maintenance::Milestone,
    ) -> Result<Vec<maintenance::ManagedIssue>, ForgeError> {
        self.inner.milestone_issues(repo, milestone).await
    }

    async fn delete_milestone(
        &self,
        repo: &Repo,
        milestone: &maintenance::Milestone,
    ) -> Result<(), ForgeError> {
        let result = self.inner.delete_milestone(repo, milestone).await;
        self.log(
            repo.full_name.as_str(),
            None,
            "milestone_delete",
            Some(milestone.title.clone()),
            &result,
        );
        result
    }

    async fn delete_tag(&self, repo: &Repo, name: &str) -> Result<(), ForgeError> {
        let result = self.inner.delete_tag(repo, name).await;
        self.log(
            repo.full_name.as_str(),
            None,
            "tag_delete",
            Some(name.to_owned()),
            &result,
        );
        result
    }

    async fn tag(&self, repo: &Repo, name: &str) -> Result<Option<release::TagRef>, ForgeError> {
        self.inner.tag(repo, name).await
    }

    async fn tag_names(&self, repo: &Repo) -> Result<Vec<String>, ForgeError> {
        self.inner.tag_names(repo).await
    }

    async fn create_tag(
        &self,
        repo: &Repo,
        new: &release::NewTag,
    ) -> Result<release::TagRef, ForgeError> {
        let result = self.inner.create_tag(repo, new).await;
        self.log(
            repo.full_name.as_str(),
            None,
            "tag_create",
            Some(format!("{} @ {}", new.name, new.commit)),
            &result,
        );
        result
    }

    async fn tag_date(&self, repo: &Repo, name: &str) -> Result<Option<String>, ForgeError> {
        self.inner.tag_date(repo, name).await
    }

    async fn commits_ahead(
        &self,
        repo: &Repo,
        base: &str,
        head: &str,
    ) -> Result<Option<u64>, ForgeError> {
        self.inner.commits_ahead(repo, base, head).await
    }

    async fn changed_files(
        &self,
        repo: &Repo,
        base: &str,
        head: &str,
    ) -> Result<Option<Vec<String>>, ForgeError> {
        self.inner.changed_files(repo, base, head).await
    }

    async fn move_tag(
        &self,
        repo: &Repo,
        new: &release::NewTag,
    ) -> Result<release::TagRef, ForgeError> {
        let result = self.inner.move_tag(repo, new).await;
        self.log(
            repo.full_name.as_str(),
            None,
            "tag_move",
            Some(format!("{} @ {}", new.name, new.commit)),
            &result,
        );
        result
    }

    async fn release_by_tag(
        &self,
        repo: &Repo,
        tag: &str,
    ) -> Result<Option<release::ForgeRelease>, ForgeError> {
        self.inner.release_by_tag(repo, tag).await
    }

    async fn create_release(
        &self,
        repo: &Repo,
        new: &release::NewRelease,
    ) -> Result<release::ForgeRelease, ForgeError> {
        let result = self.inner.create_release(repo, new).await;
        let kind = if new.draft { "draft" } else { "published" };
        self.log(
            repo.full_name.as_str(),
            None,
            "release_create",
            Some(format!("{} ({kind})", new.tag)),
            &result,
        );
        result
    }

    async fn edit_release(
        &self,
        repo: &Repo,
        release: &release::ForgeRelease,
        edit: &release::ReleaseEdit,
    ) -> Result<release::ForgeRelease, ForgeError> {
        let result = self.inner.edit_release(repo, release, edit).await;
        self.log(
            repo.full_name.as_str(),
            None,
            "release_edit",
            Some(format!("{}: {}", release.tag, edit.summary())),
            &result,
        );
        result
    }

    async fn merged_pulls(
        &self,
        repo: &Repo,
        milestone: &maintenance::Milestone,
    ) -> Result<Vec<release::ReleasePull>, ForgeError> {
        self.inner.merged_pulls(repo, milestone).await
    }

    async fn branch_head(&self, repo: &Repo, branch: &str) -> Result<Option<String>, ForgeError> {
        self.inner.branch_head(repo, branch).await
    }

    async fn pull_changed_files(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Option<u64>, ForgeError> {
        self.inner.pull_changed_files(repo, number).await
    }

    async fn pull_files(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Option<super::pulls::PullFiles>, ForgeError> {
        self.inner.pull_files(repo, number).await
    }

    async fn file_at(
        &self,
        repo: &Repo,
        path: &str,
        git_ref: &str,
    ) -> Result<Option<release::RepoFile>, ForgeError> {
        self.inner.file_at(repo, path, git_ref).await
    }

    async fn root_entries(
        &self,
        repo: &Repo,
        git_ref: &str,
    ) -> Result<Vec<release::RepoEntry>, ForgeError> {
        self.inner.root_entries(repo, git_ref).await
    }

    async fn context_root_entries(
        &self,
        repo: &Repo,
        commit: &str,
    ) -> Result<Vec<release::RepoEntry>, ForgeError> {
        self.inner.context_root_entries(repo, commit).await
    }

    async fn directory_entries(
        &self,
        repo: &Repo,
        git_ref: &str,
        path: &str,
    ) -> Result<Vec<release::RepoEntry>, ForgeError> {
        self.inner.directory_entries(repo, git_ref, path).await
    }

    async fn commit_file(
        &self,
        repo: &Repo,
        commit: &release::FileCommit,
    ) -> Result<(), ForgeError> {
        let result = self.inner.commit_file(repo, commit).await;
        self.log(
            repo.full_name.as_str(),
            None,
            "file_commit",
            Some(format!("{} on {}", commit.path, commit.branch)),
            &result,
        );
        result
    }

    async fn commit_files(
        &self,
        repo: &Repo,
        commit: &release::FilesCommit,
    ) -> Result<(), ForgeError> {
        let result = self.inner.commit_files(repo, commit).await;
        let paths: Vec<&str> = commit.files.iter().map(|f| f.path.as_str()).collect();
        self.log(
            repo.full_name.as_str(),
            None,
            "files_commit",
            Some(format!("{} on {}", paths.join(", "), commit.branch)),
            &result,
        );
        result
    }

    async fn user_permission(&self, repo: &Repo, login: &str) -> Result<Permission, ForgeError> {
        self.inner.user_permission(repo, login).await
    }

    async fn org_member(&self, repo: &Repo, login: &str) -> Result<bool, ForgeError> {
        self.inner.org_member(repo, login).await
    }

    async fn label_adder(
        &self,
        repo: &Repo,
        number: u64,
        labels: &[String],
    ) -> Result<Option<String>, ForgeError> {
        self.inner.label_adder(repo, number, labels).await
    }

    async fn commit_date(
        &self,
        repo: &Repo,
        sha: &str,
    ) -> Result<Option<time::OffsetDateTime>, ForgeError> {
        self.inner.commit_date(repo, sha).await
    }

    async fn pull_opened(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Option<time::OffsetDateTime>, ForgeError> {
        self.inner.pull_opened(repo, number).await
    }

    async fn current_user(&self) -> Result<User, ForgeError> {
        self.inner.current_user().await
    }

    async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
        self.inner.missing_scopes().await
    }

    async fn missing_extra_scopes(&self) -> Result<Vec<String>, ForgeError> {
        self.inner.missing_extra_scopes().await
    }

    async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
        self.inner.list_repos().await
    }

    async fn list_issues(&self, repo: &Repo, query: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
        self.inner.list_issues(repo, query).await
    }

    async fn open_items(&self, repo: &Repo) -> Result<Vec<Issue>, ForgeError> {
        self.inner.open_items(repo).await
    }

    async fn get_issue(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
    ) -> Result<Issue, ForgeError> {
        self.inner.get_issue(repo, number, kind).await
    }

    async fn closed_page(
        &self,
        repo: &Repo,
        page: u32,
    ) -> Result<crate::model::IssuePage, ForgeError> {
        self.inner.closed_page(repo, page).await
    }

    async fn closed_page_uncounted(
        &self,
        repo: &Repo,
        page: u32,
    ) -> Result<crate::model::IssuePage, ForgeError> {
        self.inner.closed_page_uncounted(repo, page).await
    }

    async fn list_comments(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
    ) -> Result<Vec<Comment>, ForgeError> {
        self.inner.list_comments(repo, number, kind).await
    }

    async fn issue_blockers(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Vec<(String, u64)>, ForgeError> {
        self.inner.issue_blockers(repo, number).await
    }

    async fn remove_issue_blocker(
        &self,
        repo: &Repo,
        number: u64,
        blocker: &(String, u64),
    ) -> Result<(), ForgeError> {
        let result = self.inner.remove_issue_blocker(repo, number, blocker).await;
        self.log(
            repo.full_name.as_str(),
            Some(number),
            "dependency_remove",
            Some(format!("{}#{}", blocker.0, blocker.1)),
            &result,
        );
        result
    }

    async fn post_comment(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        body: &str,
    ) -> Result<Comment, ForgeError> {
        let result = self.inner.post_comment(repo, number, kind, body).await;
        comment_cache::forget(repo, number);
        self.log(
            repo.full_name.as_str(),
            Some(number),
            "comment",
            None,
            &result,
        );
        result
    }

    async fn edit_comment(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        id: u64,
        body: &str,
    ) -> Result<(), ForgeError> {
        let result = self.inner.edit_comment(repo, number, kind, id, body).await;
        comment_cache::forget(repo, number);
        self.log(
            repo.full_name.as_str(),
            Some(number),
            "comment_edit",
            None,
            &result,
        );
        result
    }

    async fn close_issue(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
    ) -> Result<(), ForgeError> {
        let result = self.inner.close_issue(repo, number, kind).await;
        self.log(
            repo.full_name.as_str(),
            Some(number),
            "close",
            None,
            &result,
        );
        result
    }

    async fn reopen_issue(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
    ) -> Result<(), ForgeError> {
        let result = self.inner.reopen_issue(repo, number, kind).await;
        self.log(
            repo.full_name.as_str(),
            Some(number),
            "reopen",
            None,
            &result,
        );
        result
    }

    async fn add_labels(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        labels: &[String],
    ) -> Result<(), ForgeError> {
        let result = self.inner.add_labels(repo, number, kind, labels).await;
        self.log(
            repo.full_name.as_str(),
            Some(number),
            "label_add",
            Some(labels.join(", ")),
            &result,
        );
        result
    }

    async fn remove_label(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        label: &str,
    ) -> Result<(), ForgeError> {
        let result = self.inner.remove_label(repo, number, kind, label).await;
        self.log(
            repo.full_name.as_str(),
            Some(number),
            "label_remove",
            Some(label.to_owned()),
            &result,
        );
        result
    }

    async fn set_assignees(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        assignees: &[String],
    ) -> Result<(), ForgeError> {
        let result = self
            .inner
            .set_assignees(repo, number, kind, assignees)
            .await;
        self.log(
            repo.full_name.as_str(),
            Some(number),
            "assign",
            Some(assignees.join(", ")),
            &result,
        );
        result
    }

    async fn add_assignee(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        login: &str,
    ) -> Result<(), ForgeError> {
        let result = self.inner.add_assignee(repo, number, kind, login).await;
        self.log(
            repo.full_name.as_str(),
            Some(number),
            "assign",
            Some(format!("+{login}")),
            &result,
        );
        result
    }

    async fn remove_assignee(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        login: &str,
    ) -> Result<(), ForgeError> {
        let result = self.inner.remove_assignee(repo, number, kind, login).await;
        self.log(
            repo.full_name.as_str(),
            Some(number),
            "assign",
            Some(format!("-{login}")),
            &result,
        );
        result
    }

    async fn create_issue(&self, repo: &Repo, new: &NewIssue) -> Result<Issue, ForgeError> {
        let result = self.inner.create_issue(repo, new).await;
        self.log(
            repo.full_name.as_str(),
            None,
            "issue_create",
            Some(new.title.clone()),
            &result,
        );
        result
    }

    async fn update_issue(
        &self,
        repo: &Repo,
        number: u64,
        kind: IssueKind,
        edit: &IssueEdit,
    ) -> Result<Issue, ForgeError> {
        let result = self.inner.update_issue(repo, number, kind, edit).await;
        self.log(
            repo.full_name.as_str(),
            Some(number),
            "issue_edit",
            None,
            &result,
        );
        result
    }

    async fn open_pull(&self, repo: &Repo, new: &NewPull) -> Result<Issue, ForgeError> {
        let result = self.inner.open_pull(repo, new).await;
        self.log(
            repo.full_name.as_str(),
            None,
            "pull_open",
            Some(new.title.clone()),
            &result,
        );
        result
    }

    async fn merge_pull(
        &self,
        repo: &Repo,
        number: u64,
        method: MergeMethod,
        head_sha: Option<&str>,
    ) -> Result<(), ForgeError> {
        let result = self.inner.merge_pull(repo, number, method, head_sha).await;
        self.log(
            repo.full_name.as_str(),
            Some(number),
            "merge",
            None,
            &result,
        );
        result
    }

    async fn pull_state(&self, repo: &Repo, number: u64) -> Result<PullState, ForgeError> {
        self.inner.pull_state(repo, number).await
    }

    async fn pull_head_sha(&self, repo: &Repo, number: u64) -> Result<String, ForgeError> {
        self.inner.pull_head_sha(repo, number).await
    }

    async fn pull_base_branch(&self, repo: &Repo, number: u64) -> Result<String, ForgeError> {
        self.inner.pull_base_branch(repo, number).await
    }

    async fn merge_options(&self, repo: &Repo) -> Result<MergeOptions, ForgeError> {
        self.inner.merge_options(repo).await
    }

    async fn enable_auto_merge(
        &self,
        repo: &Repo,
        number: u64,
        method: MergeMethod,
    ) -> Result<(), ForgeError> {
        let result = self.inner.enable_auto_merge(repo, number, method).await;
        self.log(
            repo.full_name.as_str(),
            Some(number),
            "auto_merge",
            None,
            &result,
        );
        result
    }

    async fn is_up_to_date(&self, repo: &Repo, number: u64) -> Result<bool, ForgeError> {
        self.inner.is_up_to_date(repo, number).await
    }

    async fn rebase_pull(&self, repo: &Repo, number: u64) -> Result<(), ForgeError> {
        let result = self.inner.rebase_pull(repo, number).await;
        self.log(
            repo.full_name.as_str(),
            Some(number),
            "rebase",
            None,
            &result,
        );
        result
    }

    async fn required_checks(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<RequiredChecks, ForgeError> {
        self.inner.required_checks(repo, number).await
    }

    async fn commit_checks(
        &self,
        repo: &Repo,
        sha: &str,
    ) -> Result<Vec<crate::model::CheckResult>, ForgeError> {
        self.inner.commit_checks(repo, sha).await
    }

    async fn check_history(
        &self,
        repo: &Repo,
        sha: &str,
    ) -> Result<Vec<crate::model::CheckResult>, ForgeError> {
        self.inner.check_history(repo, sha).await
    }

    async fn rerun_checks(&self, repo: &Repo, number: u64) -> Result<CheckRerun, ForgeError> {
        let result = self.inner.rerun_checks(repo, number).await;
        self.log(
            repo.full_name.as_str(),
            Some(number),
            "checks_rerun",
            result.as_ref().ok().map(|way| way.as_str().to_owned()),
            &result,
        );
        result
    }

    async fn pull_approvals(&self, repo: &Repo, number: u64) -> Result<u32, ForgeError> {
        self.inner.pull_approvals(repo, number).await
    }

    async fn pull_facts(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<crate::approvals::PullFacts, ForgeError> {
        self.inner.pull_facts(repo, number).await
    }

    async fn pull_review_approvals(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Vec<crate::approvals::ForgeApproval>, ForgeError> {
        self.inner.pull_review_approvals(repo, number).await
    }

    async fn team_members(&self, repo: &Repo, team: &str) -> Result<Vec<String>, ForgeError> {
        self.inner.team_members(repo, team).await
    }

    async fn failed_job_logs(
        &self,
        repo: &Repo,
        checks: &[FailedCheck],
        max_jobs: usize,
        keep: usize,
    ) -> Result<Vec<check_logs::JobLog>, ForgeError> {
        self.inner
            .failed_job_logs(repo, checks, max_jobs, keep)
            .await
    }

    async fn review_feedback(
        &self,
        repo: &Repo,
        number: u64,
    ) -> Result<Vec<review::ReviewItem>, ForgeError> {
        self.inner.review_feedback(repo, number).await
    }

    async fn reply_review(
        &self,
        repo: &Repo,
        number: u64,
        item: &review::ReviewItem,
        body: &str,
    ) -> Result<(), ForgeError> {
        let result = self.inner.reply_review(repo, number, item, body).await;
        self.log(
            repo.full_name.as_str(),
            Some(number),
            "review_reply",
            Some(item.id.clone()),
            &result,
        );
        result
    }

    async fn resolve_review(
        &self,
        repo: &Repo,
        number: u64,
        item: &review::ReviewItem,
    ) -> Result<bool, ForgeError> {
        let result = self.inner.resolve_review(repo, number, item).await;
        self.log(
            repo.full_name.as_str(),
            Some(number),
            "review_resolve",
            Some(item.id.clone()),
            &result,
        );
        result
    }

    async fn set_commit_status(
        &self,
        repo: &Repo,
        sha: &str,
        status: &review::CommitStatus,
    ) -> Result<(), ForgeError> {
        let result = self.inner.set_commit_status(repo, sha, status).await;
        self.log(
            repo.full_name.as_str(),
            None,
            "commit_status",
            Some(format!("{} {:?}", status.context, status.state)),
            &result,
        );
        result
    }

    async fn post_line_review(
        &self,
        repo: &Repo,
        number: u64,
        sha: &str,
        body: &str,
        notes: &[review::LineNote],
    ) -> Result<Vec<bool>, ForgeError> {
        let result = self
            .inner
            .post_line_review(repo, number, sha, body, notes)
            .await;
        self.log(
            repo.full_name.as_str(),
            Some(number),
            "review_post",
            Some(format!("{} line comment(s)", notes.len())),
            &result,
        );
        result
    }

    async fn label_counts(
        &self,
        repo: &Repo,
        labels: &[String],
    ) -> Result<Vec<LabelCount>, ForgeError> {
        self.inner.label_counts(repo, labels).await
    }

    async fn open_pulls(&self, repo: &Repo) -> Result<Vec<PullStatus>, ForgeError> {
        self.inner.open_pulls(repo).await
    }

    async fn list_branches(
        &self,
        repo: &Repo,
        prefix: &str,
    ) -> Result<Vec<super::branches::RemoteBranch>, ForgeError> {
        self.inner.list_branches(repo, prefix).await
    }

    async fn open_pull_heads(&self, repo: &Repo) -> Result<Vec<String>, ForgeError> {
        self.inner.open_pull_heads(repo).await
    }

    async fn fixing_pulls(
        &self,
        repo: &Repo,
        issue: u64,
        mentioned: &[u64],
    ) -> Result<Vec<super::branches::FixPull>, ForgeError> {
        self.inner.fixing_pulls(repo, issue, mentioned).await
    }

    async fn branch_pulls(
        &self,
        repo: &Repo,
    ) -> Result<Vec<super::branches::BranchPull>, ForgeError> {
        self.inner.branch_pulls(repo).await
    }

    async fn open_pulls_into(
        &self,
        repo: &Repo,
        base: &str,
        limit: usize,
    ) -> Result<Vec<u64>, ForgeError> {
        self.inner.open_pulls_into(repo, base, limit).await
    }

    async fn delete_remote_branch(&self, repo: &Repo, branch: &str) -> Result<(), ForgeError> {
        let result = self.inner.delete_remote_branch(repo, branch).await;
        self.log(
            repo.full_name.as_str(),
            None,
            "branch_delete",
            Some(branch.to_owned()),
            &result,
        );
        result
    }

    fn attachment_support(&self) -> attachments::AttachmentSupport {
        self.inner.attachment_support()
    }

    async fn upload_attachment(
        &self,
        repo: &Repo,
        number: Option<u64>,
        file: &http::MultipartFile<'_>,
    ) -> Result<attachments::Attached, ForgeError> {
        let result = self.inner.upload_attachment(repo, number, file).await;
        self.log(
            repo.full_name.as_str(),
            number,
            "attachment_upload",
            Some(file.name.to_owned()),
            &result,
        );
        result
    }

    async fn issue_attachments(
        &self,
        repo: &Repo,
        number: u64,
        body: &str,
    ) -> Result<Vec<attachments::Attached>, ForgeError> {
        self.inner.issue_attachments(repo, number, body).await
    }

    async fn download_attachment(
        &self,
        repo: &Repo,
        file: &attachments::Attached,
        max: usize,
    ) -> Result<Vec<u8>, ForgeError> {
        self.inner.download_attachment(repo, file, max).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Comment, LabelCount, User};

    /// Answers the reads and writes the wrapper must pass on; the rest is never called.
    struct Inner;

    #[async_trait]
    impl ForgeAdapter for Inner {
        async fn create_milestone(&self, _: &Repo, _: &str) -> Result<(), ForgeError> {
            Ok(())
        }
        async fn user_permission(&self, _: &Repo, _: &str) -> Result<Permission, ForgeError> {
            Ok(Permission::Write)
        }
        async fn org_member(&self, _: &Repo, _: &str) -> Result<bool, ForgeError> {
            Ok(true)
        }
        async fn current_user(&self) -> Result<User, ForgeError> {
            unreachable!()
        }
        async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
            unreachable!()
        }
        async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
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

    /// Every trait method must be forwarded: a forgotten one falls back to the default
    /// "not supported by this adapter" (501) and stopped a whole account's poll (#337).
    #[test]
    fn every_adapter_method_is_forwarded() {
        let names = |source: &str| -> std::collections::BTreeSet<String> {
            source
                .split("async fn ")
                .skip(1)
                .filter_map(|rest| rest.split(['(', '<']).next())
                .map(str::to_owned)
                .collect()
        };
        let trait_source = include_str!("mod.rs");
        let start = trait_source.find("pub trait ForgeAdapter").unwrap();
        let end = start + trait_source[start..].find("\n}\n").unwrap();
        let wrapper = include_str!("audit.rs");
        let wrapper = &wrapper[..wrapper.find("#[cfg(test)]").unwrap()];
        let missing: Vec<_> = names(&trait_source[start..end])
            .difference(&names(wrapper))
            .cloned()
            .collect();
        assert!(
            missing.is_empty(),
            "AuditedAdapter does not forward {missing:?}"
        );
    }

    /// The wrapper used to fall back to the trait defaults here: creating a milestone after a
    /// "yes" failed with 501 and stopped the whole account poll, and permission lookups made
    /// every author untrusted.
    #[tokio::test]
    async fn passes_milestones_and_trust_lookups_through() {
        let dir = std::env::temp_dir().join(format!("gitoodo-audit-{}", std::process::id()));
        let audited = AuditedAdapter::new(Box::new(Inner), dir.clone(), "test");
        let repo = Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: "http://x/o/r".into(),
        };
        audited.create_milestone(&repo, "v0.1.0").await.unwrap();
        assert_eq!(
            audited.user_permission(&repo, "bob").await.unwrap(),
            Permission::Write
        );
        assert!(audited.org_member(&repo, "bob").await.unwrap());
        let _ = std::fs::remove_dir_all(dir);
    }
}
