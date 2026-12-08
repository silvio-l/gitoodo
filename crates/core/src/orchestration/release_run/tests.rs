use super::*;
use crate::forge::ForgeError;
use crate::forge::maintenance::ManagedIssue;
use crate::forge::release::{ForgeRelease, ReleaseEdit, ReleasePull, RepoFile, TagRef, TagTaken};
use crate::forge::settings::RepoSettings;
use crate::model::{Comment, Issue, IssueQuery, LabelCount, User};
use crate::orchestration::trust::Permission;
use async_trait::async_trait;
use std::collections::HashMap;

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER: &str = "fedcba9876543210fedcba9876543210fedcba98";

#[derive(Default)]
struct World {
    milestones: Vec<Milestone>,
    issues: Vec<ManagedIssue>,
    pulls: Vec<ReleasePull>,
    heads: HashMap<String, String>,
    tags: Vec<TagRef>,
    releases: Vec<ForgeRelease>,
    files: HashMap<(String, String), String>,
    pull_heads: Vec<String>,
    /// Tag dates by tag name.
    dates: HashMap<String, String>,
    /// What the forge says when two commits are compared.
    ahead: Option<u64>,
    /// Calls that fail with a 500 while named here.
    fail: HashSet<&'static str>,
    /// The token's user and role on the repository; unknown (no user) when `None`.
    role: Option<Permission>,
    /// The scopes the forge says the token lacks.
    lacking: Vec<String>,
}

#[derive(Default)]
struct Fake {
    world: Mutex<World>,
    calls: Mutex<Vec<String>>,
}

impl Fake {
    fn log(&self, call: &'static str, what: String) -> Result<(), ForgeError> {
        self.calls.lock().unwrap().push(format!("{call} {what}"));
        if self.world.lock().unwrap().fail.contains(call) {
            return Err(ForgeError::server(500));
        }
        Ok(())
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn writes(&self) -> Vec<String> {
        const WRITES: [&str; 8] = [
            "edit_milestone",
            "create_tag",
            "move_tag",
            "create_release",
            "edit_release",
            "commit_file",
            "open_pull",
            "set_milestone",
        ];
        self.calls()
            .into_iter()
            .filter(|c| WRITES.iter().any(|w| c.starts_with(&format!("{w} "))))
            .collect()
    }

    fn count(&self, call: &str) -> usize {
        self.calls()
            .iter()
            .filter(|c| c.starts_with(&format!("{call} ")))
            .count()
    }

    fn fail(&self, call: &'static str, on: bool) {
        let mut world = self.world.lock().unwrap();
        if on {
            world.fail.insert(call);
        } else {
            world.fail.remove(call);
        }
    }
}

#[async_trait]
impl ForgeAdapter for Fake {
    async fn current_user(&self) -> Result<User, ForgeError> {
        if self.world.lock().unwrap().role.is_none() {
            return Err(ForgeError::NotFound);
        }
        Ok(User {
            login: "me".into(),
            display_name: None,
            avatar_url: None,
        })
    }
    async fn user_permission(&self, _: &Repo, _: &str) -> Result<Permission, ForgeError> {
        self.world.lock().unwrap().role.ok_or(ForgeError::NotFound)
    }
    async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
        Ok(self.world.lock().unwrap().lacking.clone())
    }
    async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
        Ok(Vec::new())
    }
    async fn list_issues(&self, _: &Repo, _: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
        Ok(Vec::new())
    }
    async fn get_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<Issue, ForgeError> {
        Err(ForgeError::NotFound)
    }
    async fn list_comments(
        &self,
        _: &Repo,
        _: u64,
        _: IssueKind,
    ) -> Result<Vec<Comment>, ForgeError> {
        Ok(Vec::new())
    }
    async fn post_comment(
        &self,
        _: &Repo,
        _: u64,
        _: IssueKind,
        _: &str,
    ) -> Result<Comment, ForgeError> {
        Err(ForgeError::NotFound)
    }
    async fn close_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<(), ForgeError> {
        Err(ForgeError::NotFound)
    }
    async fn label_counts(&self, _: &Repo, _: &[String]) -> Result<Vec<LabelCount>, ForgeError> {
        Ok(Vec::new())
    }
    async fn milestones(&self, _: &Repo) -> Result<Vec<Milestone>, ForgeError> {
        self.log("milestones", String::new())?;
        Ok(self.world.lock().unwrap().milestones.clone())
    }
    async fn milestone_issues(
        &self,
        _: &Repo,
        m: &Milestone,
    ) -> Result<Vec<ManagedIssue>, ForgeError> {
        self.log("milestone_issues", m.title.clone())?;
        let world = self.world.lock().unwrap();
        Ok(world
            .issues
            .iter()
            .filter(|i| i.milestone == Some(m.id))
            .cloned()
            .collect())
    }
    async fn merged_pulls(&self, _: &Repo, _: &Milestone) -> Result<Vec<ReleasePull>, ForgeError> {
        self.log("merged_pulls", String::new())?;
        Ok(self.world.lock().unwrap().pulls.clone())
    }
    async fn repo_settings(&self, _: &Repo) -> Result<RepoSettings, ForgeError> {
        Ok(RepoSettings {
            default_branch: Some("main".into()),
            ..RepoSettings::default()
        })
    }
    async fn branch_head(&self, _: &Repo, branch: &str) -> Result<Option<String>, ForgeError> {
        self.log("branch_head", branch.to_owned())?;
        Ok(self.world.lock().unwrap().heads.get(branch).cloned())
    }
    async fn edit_milestone(
        &self,
        _: &Repo,
        m: &Milestone,
        edit: &MilestoneEdit,
    ) -> Result<Milestone, ForgeError> {
        self.log(
            "edit_milestone",
            format!("{} title={:?} open={:?}", m.id, edit.title, edit.open),
        )?;
        let mut world = self.world.lock().unwrap();
        let slot = world
            .milestones
            .iter_mut()
            .find(|x| x.id == m.id)
            .ok_or(ForgeError::NotFound)?;
        if let Some(title) = &edit.title {
            slot.title.clone_from(title);
        }
        if let Some(open) = edit.open {
            slot.open = open;
        }
        Ok(slot.clone())
    }
    async fn set_milestone(&self, _: &Repo, n: u64, to: Option<u64>) -> Result<(), ForgeError> {
        self.log("set_milestone", format!("#{n} {to:?}"))?;
        let mut world = self.world.lock().unwrap();
        if let Some(i) = world.issues.iter_mut().find(|i| i.issue.number == n) {
            i.milestone = to;
        }
        Ok(())
    }
    async fn add_labels(
        &self,
        _: &Repo,
        n: u64,
        _: IssueKind,
        labels: &[String],
    ) -> Result<(), ForgeError> {
        self.log("add_labels", format!("#{n} {}", labels.join(",")))
    }
    async fn tag(&self, _: &Repo, name: &str) -> Result<Option<TagRef>, ForgeError> {
        self.log("tag", name.to_owned())?;
        let world = self.world.lock().unwrap();
        Ok(world.tags.iter().find(|t| t.name == name).cloned())
    }
    async fn create_tag(&self, _: &Repo, new: &NewTag) -> Result<TagRef, ForgeError> {
        self.log(
            "create_tag",
            format!("{} {} {:?}", new.name, new.commit, new.message),
        )?;
        let tag = TagRef {
            name: new.name.clone(),
            commit: new.commit.clone(),
        };
        self.world.lock().unwrap().tags.push(tag.clone());
        Ok(tag)
    }
    async fn tag_names(&self, _: &Repo) -> Result<Vec<String>, ForgeError> {
        self.log("tag_names", String::new())?;
        let world = self.world.lock().unwrap();
        Ok(world.tags.iter().map(|t| t.name.clone()).collect())
    }
    async fn tag_date(&self, _: &Repo, name: &str) -> Result<Option<String>, ForgeError> {
        self.log("tag_date", name.to_owned())?;
        Ok(self.world.lock().unwrap().dates.get(name).cloned())
    }
    async fn commits_ahead(
        &self,
        _: &Repo,
        base: &str,
        head: &str,
    ) -> Result<Option<u64>, ForgeError> {
        self.log("commits_ahead", format!("{base}...{head}"))?;
        Ok(self.world.lock().unwrap().ahead)
    }
    async fn move_tag(&self, _: &Repo, new: &NewTag) -> Result<TagRef, ForgeError> {
        self.log("move_tag", format!("{} {}", new.name, new.commit))?;
        let mut world = self.world.lock().unwrap();
        let slot = world
            .tags
            .iter_mut()
            .find(|t| t.name == new.name)
            .ok_or(ForgeError::NotFound)?;
        slot.commit.clone_from(&new.commit);
        Ok(slot.clone())
    }
    async fn release_by_tag(
        &self,
        _: &Repo,
        tag: &str,
    ) -> Result<Option<ForgeRelease>, ForgeError> {
        self.log("release_by_tag", tag.to_owned())?;
        let world = self.world.lock().unwrap();
        Ok(world.releases.iter().find(|r| r.tag == tag).cloned())
    }
    async fn create_release(&self, _: &Repo, new: &NewRelease) -> Result<ForgeRelease, ForgeError> {
        self.log(
            "create_release",
            format!(
                "{} draft={} prerelease={}",
                new.tag, new.draft, new.prerelease
            ),
        )?;
        let release = ForgeRelease {
            id: 7,
            tag: new.tag.clone(),
            name: new.name.clone(),
            body: new.body.clone(),
            draft: new.draft,
            prerelease: new.prerelease,
            html_url: format!("http://x/o/r/releases/{}", new.tag),
        };
        let mut world = self.world.lock().unwrap();
        if new.target.is_some() && !world.tags.iter().any(|t| t.name == new.tag) {
            world.tags.push(TagRef {
                name: new.tag.clone(),
                commit: new.target.clone().unwrap_or_default(),
            });
        }
        world.releases.push(release.clone());
        Ok(release)
    }
    async fn edit_release(
        &self,
        _: &Repo,
        release: &ForgeRelease,
        edit: &ReleaseEdit,
    ) -> Result<ForgeRelease, ForgeError> {
        self.log("edit_release", release.tag.clone())?;
        let mut out = release.clone();
        if let Some(body) = &edit.body {
            out.body.clone_from(body);
        }
        Ok(out)
    }
    async fn file_at(
        &self,
        _: &Repo,
        path: &str,
        git_ref: &str,
    ) -> Result<Option<RepoFile>, ForgeError> {
        self.log("file_at", format!("{path}@{git_ref}"))?;
        let world = self.world.lock().unwrap();
        Ok(world
            .files
            .get(&(git_ref.to_owned(), path.to_owned()))
            .map(|content| RepoFile {
                content: content.clone(),
                sha: "blob".into(),
            }))
    }
    async fn commit_file(&self, _: &Repo, commit: &FileCommit) -> Result<(), ForgeError> {
        self.log(
            "commit_file",
            format!("{} on {} from {}", commit.path, commit.branch, commit.base),
        )?;
        let mut world = self.world.lock().unwrap();
        world.heads.insert(commit.branch.clone(), OTHER.into());
        world.files.insert(
            (commit.branch.clone(), commit.path.clone()),
            commit.content.clone(),
        );
        Ok(())
    }
    async fn open_pull_heads(&self, _: &Repo) -> Result<Vec<String>, ForgeError> {
        self.log("open_pull_heads", String::new())?;
        Ok(self.world.lock().unwrap().pull_heads.clone())
    }
    async fn open_pull(&self, _: &Repo, new: &NewPull) -> Result<Issue, ForgeError> {
        self.log("open_pull", format!("{} -> {}", new.head, new.base))?;
        self.world.lock().unwrap().pull_heads.push(new.head.clone());
        Ok(issue(42, &[], false, IssueKind::Pull))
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

fn issue(number: u64, labels: &[&str], open: bool, kind: IssueKind) -> Issue {
    Issue {
        repo: "o/r".into(),
        number,
        kind,
        title: format!("Item {number}"),
        body: String::new(),
        labels: labels.iter().map(|l| (*l).to_owned()).collect(),
        assignees: Vec::new(),
        author: "a".into(),
        last_commenter: None,
        comments: 0,
        open,
        updated_at: OffsetDateTime::UNIX_EPOCH,
        html_url: format!("http://x/o/r/issues/{number}"),
    }
}

fn managed(number: u64, labels: &[&str], open: bool, milestone: u64) -> ManagedIssue {
    ManagedIssue {
        issue: issue(number, labels, open, IssueKind::Issue),
        milestone: Some(milestone),
        milestone_title: None,
        created_at: OffsetDateTime::UNIX_EPOCH,
        closed_at: None,
        issue_type: None,
    }
}

fn milestone(id: u64, title: &str, open: bool) -> Milestone {
    Milestone {
        id,
        title: title.into(),
        open,
        ..Milestone::default()
    }
}

/// A forge with release 1.2.0 (milestone 5, two closed issues, one merged pull) and the next
/// release 1.3.0 (milestone 6).
fn world() -> Fake {
    let fake = Fake::default();
    {
        let mut w = fake.world.lock().unwrap();
        w.milestones = vec![milestone(5, "1.2.0", true), milestone(6, "1.3.0", true)];
        w.issues = vec![
            managed(10, &["feature"], false, 5),
            managed(11, &["bug"], false, 5),
            managed(20, &[], true, 6),
        ];
        w.pulls = vec![ReleasePull {
            number: 12,
            title: "Item 12".into(),
            labels: vec!["breaking".into()],
            html_url: "http://x/o/r/pulls/12".into(),
        }];
        w.heads.insert("main".into(), HEAD.into());
    }
    fake
}

struct Bench {
    fake: Fake,
    kind: ForgeKind,
    steps: Vec<ReleaseStep>,
    version: VersionConfig,
    profile: Profile,
    dir: tempfile::TempDir,
    repo: Repo,
    checkout: ScriptPlace,
    book: ConfirmationBook,
    integration: Option<String>,
    release_branch: Option<String>,
}

fn no_inherit(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|_| name == "PATH")
}

fn bench(steps: Vec<ReleaseStep>) -> Bench {
    let dir = tempfile::tempdir().unwrap();
    Bench {
        fake: world(),
        kind: ForgeKind::Gitea,
        steps,
        version: VersionConfig::default(),
        profile: Profile::default(),
        checkout: ScriptPlace::Checkout(dir.path().to_path_buf()),
        dir,
        repo: repo(),
        book: ConfirmationBook::default(),
        integration: None,
        release_branch: None,
    }
}

impl Bench {
    fn setup(&self) -> Setup<'_> {
        Setup {
            adapter: &self.fake,
            kind: self.kind,
            account: "acc",
            repo: &self.repo,
            steps: &self.steps,
            version: &self.version,
            profile: &self.profile,
            state_dir: self.dir.path(),
            integration: self.integration.as_deref(),
            release_branch: self.release_branch.as_deref(),
        }
    }

    fn env<'a>(
        &'a self,
        inherit: &'a (dyn Fn(&str) -> Option<OsString> + Send + Sync),
    ) -> RunEnv<'a> {
        RunEnv {
            adapter: &self.fake,
            kind: self.kind,
            repo: &self.repo,
            checkout: &self.checkout,
            state_dir: self.dir.path(),
            inherit,
            step_ended: None,
        }
    }

    /// What the app does: the preview issues a token, "Complete" redeems it, then the steps run.
    async fn complete_confirmed(&self, request: &CompleteRequest) -> ReleaseRun {
        let plan = prepare(&self.setup(), request).await.unwrap();
        let token = self.book.issue(&plan.fingerprint).unwrap();
        let (run, proof) = complete(&self.setup(), request, &self.book, Some(&token))
            .await
            .unwrap();
        drive(&self.env(&no_inherit), &run.id, proof.as_ref())
            .await
            .unwrap()
    }

    fn token_for(&self, run: &ReleaseRun) -> String {
        self.book.issue(&run.event.fingerprint).unwrap()
    }
}

fn request() -> CompleteRequest {
    CompleteRequest {
        milestone: 5,
        version: "1.2.0".into(),
        commit: None,
        move_open: None,
        tag: None,
    }
}

fn states(run: &ReleaseRun) -> Vec<StepState> {
    run.steps.iter().map(|s| s.state).collect()
}

// --- configuration ------------------------------------------------------------------------------

#[test]
fn the_default_steps_are_close_notes_tag_and_draft_release() {
    let steps = default_steps();
    let kinds: Vec<_> = steps.iter().map(ReleaseStep::kind).collect();
    assert_eq!(
        kinds,
        ["close_milestone", "notes", "create_tag", "create_release"]
    );
    assert!(validate(&steps).is_empty());
    assert_eq!(steps[3], ReleaseStep::CreateRelease { draft: true });
    let irreversible: Vec<_> = steps.iter().map(ReleaseStep::irreversible).collect();
    assert_eq!(irreversible, [false, false, true, true]);
}

#[test]
fn steps_read_from_json_with_their_defaults() {
    let steps: Vec<ReleaseStep> = serde_json::from_str(
        r#"[{"kind":"create_release"},{"kind":"command","name":"Publish","command":"make publish"}]"#,
    )
    .unwrap();
    assert_eq!(steps[0], ReleaseStep::CreateRelease { draft: true });
    assert_eq!(
        steps[1],
        ReleaseStep::Command {
            name: "Publish".into(),
            command: "make publish".into(),
            timeout_secs: DEFAULT_COMMAND_TIMEOUT_SECS,
            irreversible: true,
        }
    );
    assert!(
        steps[1].irreversible(),
        "a command counts as irreversible unless said otherwise"
    );
}

#[test]
fn invalid_step_lists_are_refused_with_the_field() {
    let problems = validate(&[
        ReleaseStep::CloseMilestone,
        ReleaseStep::CloseMilestone,
        ReleaseStep::Notes {
            changelog: Some("../CHANGELOG.md".into()),
        },
        ReleaseStep::Command {
            name: " ".into(),
            command: String::new(),
            timeout_secs: 0,
            irreversible: false,
        },
    ]);
    let found: Vec<_> = problems
        .iter()
        .map(|p| (p.step, p.field.as_str(), p.code.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (Some(1), "kind", "duplicate"),
            (Some(2), "changelog", "path"),
            (Some(3), "name", "empty"),
            (Some(3), "command", "empty"),
            (Some(3), "timeout_secs", "range"),
        ]
    );
    let many = vec![ReleaseStep::CloseMilestone; 1]
        .into_iter()
        .chain((0..MAX_STEPS).map(|n| ReleaseStep::Command {
            name: format!("c{n}"),
            command: "true".into(),
            timeout_secs: 5,
            irreversible: false,
        }))
        .collect::<Vec<_>>();
    assert_eq!(validate(&many)[0].code, "too_many");
}

// --- completion -----------------------------------------------------------------------------

#[tokio::test]
async fn a_missing_right_refuses_the_plan_before_anything_is_written() {
    let b = bench(default_steps());
    b.fake.world.lock().unwrap().role = Some(Permission::Read);
    let err = prepare(&b.setup(), &request()).await.unwrap_err();
    let CompletionError::Refused(Refusal::MissingRights { rights }) = err else {
        panic!("expected missing rights, got {err:?}");
    };
    let keys: Vec<_> = rights.iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["rights.issues", "rights.releases"]);
    assert!(rights[1].need.contains("write:repository"), "{rights:?}");
    let err = complete(&b.setup(), &request(), &b.book, None)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        CompletionError::Refused(Refusal::MissingRights { .. })
    ));
    assert!(b.fake.writes().is_empty(), "{:?}", b.fake.writes());
}

#[tokio::test]
async fn only_the_rights_of_the_configured_steps_count() {
    let b = bench(vec![ReleaseStep::CreateTag { message: None }]);
    {
        let mut world = b.fake.world.lock().unwrap();
        world.role = Some(Permission::Write);
        world.lacking = vec!["write:repository".into()];
    }
    let err = prepare(&b.setup(), &request()).await.unwrap_err();
    let CompletionError::Refused(Refusal::MissingRights { rights }) = err else {
        panic!("expected missing rights, got {err:?}");
    };
    assert_eq!(rights.len(), 1);
    assert_eq!(rights[0].key, "rights.releases");
    let b = bench(vec![ReleaseStep::CloseMilestone]);
    {
        let mut world = b.fake.world.lock().unwrap();
        world.role = Some(Permission::Write);
        world.lacking = vec!["write:repository".into()];
    }
    prepare(&b.setup(), &request()).await.unwrap();
}

#[tokio::test]
async fn a_role_the_forge_does_not_reveal_does_not_refuse() {
    let b = bench(default_steps());
    prepare(&b.setup(), &request()).await.unwrap();
    b.fake.world.lock().unwrap().role = Some(Permission::Unknown);
    prepare(&b.setup(), &request()).await.unwrap();
}

#[tokio::test]
async fn completion_is_refused_while_issues_are_open_and_lists_them() {
    let b = bench(default_steps());
    b.fake
        .world
        .lock()
        .unwrap()
        .issues
        .push(managed(13, &[], true, 5));
    let err = prepare(&b.setup(), &request()).await.unwrap_err();
    let CompletionError::Refused(Refusal::OpenIssues { open, targets }) = err else {
        panic!("expected open issues, got {err:?}");
    };
    assert_eq!(
        open,
        [OpenIssue {
            number: 13,
            title: "Item 13".into()
        }]
    );
    assert_eq!(
        targets,
        [MilestoneRef {
            id: 6,
            title: "1.3.0".into()
        }]
    );
    let err = complete(&b.setup(), &request(), &b.book, None)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        CompletionError::Refused(Refusal::OpenIssues { .. })
    ));
    assert!(b.fake.writes().is_empty());
    assert!(
        runs(b.dir.path(), None, None).is_empty(),
        "no event without completion"
    );
}

#[tokio::test]
async fn open_issues_move_to_the_next_release_when_asked() {
    let b = bench(vec![ReleaseStep::CloseMilestone]);
    b.fake
        .world
        .lock()
        .unwrap()
        .issues
        .push(managed(13, &[], true, 5));
    let to_other = CompleteRequest {
        move_open: Some(MoveOpen::Milestone { id: 5 }),
        ..request()
    };
    let err = prepare(&b.setup(), &to_other).await.unwrap_err();
    assert!(matches!(
        err,
        CompletionError::Refused(Refusal::BadTarget { .. })
    ));

    let to_next = CompleteRequest {
        move_open: Some(MoveOpen::Milestone { id: 6 }),
        ..request()
    };
    let (run, _) = complete(&b.setup(), &to_next, &b.book, None).await.unwrap();
    assert_eq!(b.fake.writes(), ["set_milestone #13 Some(6)"]);
    assert_eq!(run.items.len(), 3, "the moved issue is not in the notes");

    let b = bench(vec![ReleaseStep::CloseMilestone]);
    b.fake
        .world
        .lock()
        .unwrap()
        .issues
        .push(managed(13, &[], true, 5));
    let to_label = CompleteRequest {
        move_open: Some(MoveOpen::NextLabel),
        ..request()
    };
    complete(&b.setup(), &to_label, &b.book, None)
        .await
        .unwrap();
    assert!(
        b.fake
            .calls()
            .contains(&"set_milestone #13 None".to_owned())
    );
    assert!(
        b.fake
            .calls()
            .contains(&"add_labels #13 release:next".to_owned())
    );
}

#[tokio::test]
async fn the_version_and_the_milestone_are_checked() {
    let b = bench(default_steps());
    for bad in ["", "next", "1.2.0 beta"] {
        let err = prepare(
            &b.setup(),
            &CompleteRequest {
                version: bad.into(),
                ..request()
            },
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, CompletionError::Refused(Refusal::BadVersion { .. })),
            "{bad:?}: {err:?}"
        );
    }
    b.fake
        .world
        .lock()
        .unwrap()
        .milestones
        .push(milestone(7, "Backlog", true));
    let err = prepare(
        &b.setup(),
        &CompleteRequest {
            milestone: 7,
            ..request()
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err,
        CompletionError::Refused(Refusal::NotARelease { .. })
    ));
    let err = prepare(
        &b.setup(),
        &CompleteRequest {
            milestone: 99,
            ..request()
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err,
        CompletionError::Refused(Refusal::MilestoneNotFound)
    ));
    let err = prepare(
        &b.setup(),
        &CompleteRequest {
            commit: Some("main".into()),
            ..request()
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err,
        CompletionError::Refused(Refusal::BadCommit { .. })
    ));
}

/// The base branch and commit the plan of a version 1.2.1 tags, with `develop` and `release/1.0`
/// on the forge next to the default branch `main` (#2713).
async fn plan_with(integration: Option<&str>, release: Option<&str>) -> (Option<String>, String) {
    const DEV: &str = "d00d000000000000000000000000000000000001";
    const REL: &str = "e11e000000000000000000000000000000000002";
    let mut b = bench(default_steps());
    {
        let mut w = b.fake.world.lock().unwrap();
        w.heads.insert("develop".into(), DEV.into());
        w.heads.insert("release/1.0".into(), REL.into());
    }
    b.integration = integration.map(str::to_owned);
    b.release_branch = release.map(str::to_owned);
    let plan = prepare(
        &b.setup(),
        &CompleteRequest {
            version: "1.2.1".into(),
            ..request()
        },
    )
    .await
    .unwrap();
    (plan.base, plan.commit.unwrap())
}

#[tokio::test]
async fn a_release_is_tagged_on_the_target_branch_without_a_release_branch() {
    let (base, commit) = plan_with(Some("develop"), None).await;
    assert_eq!(base.as_deref(), Some("develop"));
    assert_eq!(commit, "d00d000000000000000000000000000000000001");
    let (base, commit) = plan_with(None, None).await;
    assert_eq!(
        base.as_deref(),
        Some("main"),
        "no setting follows the default"
    );
    assert_eq!(commit, HEAD);
}

#[tokio::test]
async fn a_release_is_tagged_on_the_release_branch_when_one_is_set() {
    let (base, commit) = plan_with(Some("develop"), Some("release/1.0")).await;
    assert_eq!(base.as_deref(), Some("release/1.0"));
    assert_eq!(commit, "e11e000000000000000000000000000000000002");
}

#[tokio::test]
async fn the_plan_shows_the_steps_and_takes_the_base_head_or_a_chosen_commit() {
    let b = bench(default_steps());
    let plan = prepare(
        &b.setup(),
        &CompleteRequest {
            version: "1.2.1".into(),
            ..request()
        },
    )
    .await
    .unwrap();
    assert_eq!(plan.base.as_deref(), Some("main"));
    assert_eq!(plan.commit.as_deref(), Some(HEAD));
    assert_eq!(plan.tag, "1.2.1");
    assert!(plan.needs_confirmation);
    let summaries: Vec<_> = plan.steps.iter().map(|s| s.summary.as_str()).collect();
    assert_eq!(
        summaries,
        [
            "Rename the milestone 1.2.0 to 1.2.1 and close it",
            "Notes from 2 issue(s) and 1 pull request(s)",
            "Create the annotated tag 1.2.1 on commit 0123456789",
            "Create the forge release 1.2.1 as a draft",
        ]
    );
    let chosen = prepare(
        &b.setup(),
        &CompleteRequest {
            commit: Some(OTHER.to_ascii_uppercase()),
            ..request()
        },
    )
    .await
    .unwrap();
    assert_eq!(chosen.commit.as_deref(), Some(OTHER));
    assert_ne!(chosen.fingerprint, plan.fingerprint);
    assert!(b.fake.writes().is_empty(), "the preview writes nothing");
}

// --- confirmation -----------------------------------------------------------------------------

#[tokio::test]
async fn irreversible_steps_need_the_apps_confirmation() {
    let b = bench(default_steps());
    let err = complete(&b.setup(), &request(), &b.book, None)
        .await
        .unwrap_err();
    let CompletionError::Refused(Refusal::NeedsConfirmation { steps }) = err else {
        panic!("expected a confirmation request, got {err:?}");
    };
    assert_eq!(steps.len(), 2, "tag and release: {steps:?}");
    // A guessed token, a token of another book (another process: the CLI, the MCP server, a
    // service) and a token for another plan confirm nothing.
    let other_process = ConfirmationBook::default();
    let foreign = other_process.issue(&prepare(&b.setup(), &request()).await.unwrap().fingerprint);
    for token in [
        Some("0123456789abcdef0123456789abcdef".to_owned()),
        foreign,
        b.book.issue("another plan"),
    ] {
        let err = complete(&b.setup(), &request(), &b.book, token.as_deref())
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            CompletionError::Refused(Refusal::NeedsConfirmation { .. })
        ));
    }
    assert!(
        b.fake.writes().is_empty(),
        "nothing written without confirmation"
    );
    assert!(
        runs(b.dir.path(), None, None).is_empty(),
        "no event without confirmation"
    );
}

#[tokio::test]
async fn a_confirmation_is_void_when_the_plan_changed() {
    let b = bench(default_steps());
    let plan = prepare(&b.setup(), &request()).await.unwrap();
    let token = b.book.issue(&plan.fingerprint).unwrap();
    // Someone pushes to the base branch between preview and "Complete".
    b.fake
        .world
        .lock()
        .unwrap()
        .heads
        .insert("main".into(), OTHER.into());
    let err = complete(&b.setup(), &request(), &b.book, Some(&token))
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        CompletionError::Refused(Refusal::NeedsConfirmation { .. })
    ));
    assert!(b.fake.writes().is_empty());
}

#[tokio::test]
async fn without_irreversible_steps_no_confirmation_is_needed() {
    let b = bench(vec![
        ReleaseStep::CloseMilestone,
        ReleaseStep::Notes { changelog: None },
    ]);
    let plan = prepare(&b.setup(), &request()).await.unwrap();
    assert!(!plan.needs_confirmation);
    let (run, proof) = complete(&b.setup(), &request(), &b.book, None)
        .await
        .unwrap();
    assert!(proof.is_none());
    let run = drive(&b.env(&no_inherit), &run.id, None).await.unwrap();
    assert_eq!(run.status, RunStatus::Done);
}

#[tokio::test]
async fn a_run_without_proof_stops_before_an_irreversible_step() {
    // The stored run is all a CLI, the MCP or a service could reach; driving it without the
    // app's proof does the reversible steps and waits at the first irreversible one.
    let b = bench(default_steps());
    let plan = prepare(&b.setup(), &request()).await.unwrap();
    let token = b.book.issue(&plan.fingerprint).unwrap();
    let (run, _proof) = complete(&b.setup(), &request(), &b.book, Some(&token))
        .await
        .unwrap();
    let text = std::fs::read_to_string(b.dir.path().join(STATE_FILE)).unwrap();
    assert!(!text.contains(&token), "the token is never stored");
    let run = drive(&b.env(&no_inherit), &run.id, None).await.unwrap();
    assert_eq!(
        states(&run),
        [
            StepState::Done,
            StepState::Done,
            StepState::Pending,
            StepState::Pending
        ]
    );
    assert_eq!(run.status, RunStatus::Pending);
    assert!(run.steps[2].result.contains("confirmation"));
    assert_eq!(b.fake.count("create_tag"), 0);
    // Skipping or retrying into the irreversible steps needs a new token, too.
    let err = retry(b.dir.path(), &run.id, 2, &b.book, None).unwrap_err();
    assert!(matches!(
        err,
        CompletionError::Refused(Refusal::NeedsConfirmation { .. })
    ));
    let err = skip(b.dir.path(), &run.id, 2, &b.book, None).unwrap_err();
    assert!(matches!(
        err,
        CompletionError::Refused(Refusal::NeedsConfirmation { .. })
    ));
    let (_, proof) = retry(b.dir.path(), &run.id, 2, &b.book, Some(&b.token_for(&run))).unwrap();
    let run = drive(&b.env(&no_inherit), &run.id, proof.as_ref())
        .await
        .unwrap();
    assert_eq!(run.status, RunStatus::Done);
}

// --- running ------------------------------------------------------------------------------------

#[tokio::test]
async fn the_steps_run_in_order_and_raise_the_event() {
    let b = bench(default_steps());
    let run = b
        .complete_confirmed(&CompleteRequest {
            version: "1.2.1".into(),
            ..request()
        })
        .await;
    assert_eq!(run.status, RunStatus::Done, "{:#?}", run.steps);
    assert_eq!(run.event.version, "1.2.1");
    assert_eq!(
        run.event.milestone,
        MilestoneRef {
            id: 5,
            title: "1.2.0".into()
        }
    );
    assert_eq!(run.event.commit.as_deref(), Some(HEAD));
    assert_eq!(
        b.fake.writes(),
        [
            "edit_milestone 5 title=Some(\"1.2.1\") open=Some(false)".to_owned(),
            format!("create_tag 1.2.1 {HEAD} Some(\"Release 1.2.1\")"),
            "create_release 1.2.1 draft=true prerelease=false".to_owned(),
        ]
    );
    let notes = run.notes.clone().unwrap();
    let release = b.fake.world.lock().unwrap().releases[0].clone();
    assert_eq!(release.body, notes);
    assert_eq!(
        run.steps[3].link.as_deref(),
        Some("http://x/o/r/releases/1.2.1")
    );
    assert!(run.steps.iter().all(|s| s.attempts == 1));
    let err = prepare(&b.setup(), &request()).await.unwrap_err();
    assert!(
        matches!(err, CompletionError::Refused(Refusal::Closed { .. })),
        "{err:?}"
    );
}

#[tokio::test]
async fn a_release_is_completed_once() {
    let b = bench(vec![ReleaseStep::Notes { changelog: None }]);
    let (run, _) = complete(&b.setup(), &request(), &b.book, None)
        .await
        .unwrap();
    let err = complete(&b.setup(), &request(), &b.book, None)
        .await
        .unwrap_err();
    let CompletionError::Refused(Refusal::AlreadyCompleted { run: id }) = err else {
        panic!("{err:?}");
    };
    assert_eq!(id, run.id);
}

#[tokio::test]
async fn a_failed_step_stops_the_chain_and_retry_runs_only_it() {
    let b = bench(default_steps());
    b.fake.fail("create_tag", true);
    let run = b.complete_confirmed(&request()).await;
    assert_eq!(
        states(&run),
        [
            StepState::Done,
            StepState::Done,
            StepState::Failed,
            StepState::Pending
        ]
    );
    assert_eq!(run.status, RunStatus::Failed);
    assert!(
        run.steps[2].result.contains("500"),
        "{}",
        run.steps[2].result
    );
    assert_eq!(b.fake.count("create_release"), 0);

    // Only the failed step can be retried; done steps never run again.
    let err = retry(b.dir.path(), &run.id, 0, &b.book, None).unwrap_err();
    assert!(matches!(
        err,
        CompletionError::Refused(Refusal::NotRetryable { .. })
    ));
    let err = retry(b.dir.path(), &run.id, 3, &b.book, Some(&b.token_for(&run))).unwrap_err();
    assert!(matches!(
        err,
        CompletionError::Refused(Refusal::NotRetryable { .. })
    ));

    b.fake.fail("create_tag", false);
    let (_, proof) = retry(b.dir.path(), &run.id, 2, &b.book, Some(&b.token_for(&run))).unwrap();
    let run = drive(&b.env(&no_inherit), &run.id, proof.as_ref())
        .await
        .unwrap();
    assert_eq!(run.status, RunStatus::Done);
    assert_eq!(run.steps[2].attempts, 2);
    assert_eq!(
        b.fake.count("edit_milestone"),
        1,
        "the milestone was closed once"
    );
    assert_eq!(b.fake.count("create_release"), 1);
}

#[tokio::test]
async fn skip_goes_past_a_failed_step() {
    let b = bench(default_steps());
    b.fake.fail("edit_milestone", true);
    let run = b.complete_confirmed(&request()).await;
    assert_eq!(run.steps[0].state, StepState::Failed);
    let (_, proof) = skip(b.dir.path(), &run.id, 0, &b.book, Some(&b.token_for(&run))).unwrap();
    let run = drive(&b.env(&no_inherit), &run.id, proof.as_ref())
        .await
        .unwrap();
    assert_eq!(
        states(&run),
        [
            StepState::Skipped,
            StepState::Done,
            StepState::Done,
            StepState::Done
        ]
    );
    assert_eq!(run.status, RunStatus::Done);
    let err = skip(b.dir.path(), &run.id, 1, &b.book, None).unwrap_err();
    assert!(matches!(
        err,
        CompletionError::Refused(Refusal::NotRetryable { .. })
    ));
    // The release names the milestone as it still is: not renamed, not closed.
    assert_eq!(b.fake.world.lock().unwrap().milestones[0].title, "1.2.0");
}

#[tokio::test]
async fn progress_survives_a_restart_and_an_interrupted_step_fails() {
    let b = bench(default_steps());
    b.fake.fail("create_tag", true);
    let run = b.complete_confirmed(&request()).await;
    // Pretend the app died while the tag step ran.
    update(b.dir.path(), |file| {
        file.runs[0].steps[2].state = StepState::Running;
        file.runs[0].settle();
    })
    .unwrap();
    assert_eq!(runs(b.dir.path(), None, None)[0].status, RunStatus::Running);
    assert_eq!(recover(b.dir.path()).unwrap(), 1);
    let after = run_from_disk(b.dir.path(), &run.id);
    assert_eq!(after.steps[2].state, StepState::Failed);
    assert!(after.steps[2].result.starts_with("interrupted"));
    assert_eq!(after.steps[0].state, StepState::Done);
    assert_eq!(after.event, run.event);
    assert_eq!(runs(b.dir.path(), Some("acc"), Some("o/r")).len(), 1);
    assert!(runs(b.dir.path(), Some("acc"), Some("o/other")).is_empty());
}

fn run_from_disk(dir: &Path, id: &str) -> ReleaseRun {
    let file: RunFile =
        serde_json::from_str(&std::fs::read_to_string(dir.join(STATE_FILE)).unwrap()).unwrap();
    file.runs.into_iter().find(|r| r.id == id).unwrap()
}

#[tokio::test]
async fn tag_and_release_that_exist_already_are_not_created_again() {
    let b = bench(default_steps());
    {
        let mut w = b.fake.world.lock().unwrap();
        w.tags.push(TagRef {
            name: "1.2.0".into(),
            commit: HEAD.into(),
        });
        w.releases.push(ForgeRelease {
            id: 3,
            tag: "1.2.0".into(),
            name: "1.2.0".into(),
            body: "old".into(),
            draft: false,
            prerelease: false,
            html_url: "http://x/o/r/releases/1.2.0".into(),
        });
    }
    let run = b.complete_confirmed(&request()).await;
    assert_eq!(run.status, RunStatus::Done, "{:#?}", run.steps);
    assert_eq!(b.fake.count("create_tag"), 0);
    assert_eq!(b.fake.count("create_release"), 0);
    assert!(
        run.steps[2].result.contains("already"),
        "{}",
        run.steps[2].result
    );
    assert!(
        run.steps[3].result.contains("published already"),
        "{}",
        run.steps[3].result
    );
}

/// Tag 1.2.0 made outside Gitoodo three days ago on an older commit, 350 commits behind.
fn taken_tag(b: &Bench) {
    let mut w = b.fake.world.lock().unwrap();
    w.tags.push(TagRef {
        name: "1.2.0".into(),
        commit: OTHER.into(),
    });
    w.dates
        .insert("1.2.0".into(), "2026-11-16T09:00:00+01:00".into());
    w.ahead = Some(350);
}

fn published(tag: &str) -> ForgeRelease {
    ForgeRelease {
        id: 3,
        tag: tag.into(),
        name: tag.into(),
        body: String::new(),
        draft: false,
        prerelease: false,
        html_url: format!("http://x/o/r/releases/{tag}"),
    }
}

fn taken_of(err: CompletionError) -> (TagTaken, Option<String>) {
    match err {
        CompletionError::Refused(Refusal::TagTaken { taken, next }) => (*taken, next),
        other => panic!("not a taken tag: {other}"),
    }
}

#[tokio::test]
async fn a_taken_tag_is_found_before_anything_is_written() {
    let b = bench(default_steps());
    taken_tag(&b);
    let err = prepare(&b.setup(), &request()).await.unwrap_err();
    let (taken, next) = taken_of(err);
    assert_eq!(taken.tag, "1.2.0");
    assert_eq!(taken.commit, OTHER);
    assert_eq!(taken.wanted, HEAD);
    assert_eq!(taken.date.as_deref(), Some("2026-11-16T09:00:00+01:00"));
    assert_eq!(taken.behind, Some(350));
    assert_eq!(taken.release, None);
    // 1.3.0 is the next milestone's title, so it is no choice either; 1.2.1 is free.
    assert_eq!(next.as_deref(), Some("1.2.1"));

    // Completing is refused the same way: the milestone stays open, nothing is written.
    let err = complete(&b.setup(), &request(), &b.book, Some("x"))
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        CompletionError::Refused(Refusal::TagTaken { .. })
    ));
    assert_eq!(b.fake.writes(), Vec::<String>::new());
    assert!(runs(b.dir.path(), None, None).is_empty());
}

#[tokio::test]
async fn a_tag_already_on_the_commit_is_fine_and_a_plan_without_tag_steps_never_looks() {
    let b = bench(default_steps());
    b.fake.world.lock().unwrap().tags.push(TagRef {
        name: "1.2.0".into(),
        commit: HEAD.into(),
    });
    let plan = prepare(&b.setup(), &request()).await.unwrap();
    assert_eq!(plan.tag_taken, None);
    assert_eq!(plan.commit.as_deref(), Some(HEAD));

    let b = bench(vec![
        ReleaseStep::CloseMilestone,
        ReleaseStep::Notes { changelog: None },
    ]);
    taken_tag(&b);
    prepare(&b.setup(), &request()).await.unwrap();
    assert_eq!(b.fake.count("tag"), 0);
}

#[tokio::test]
async fn a_published_tag_only_offers_the_next_version() {
    let b = bench(default_steps());
    taken_tag(&b);
    {
        let mut w = b.fake.world.lock().unwrap();
        w.releases.push(published("1.2.0"));
        w.tags.push(TagRef {
            name: "v1.2.1".into(),
            commit: OTHER.into(),
        });
    }
    for choice in [None, Some(TagChoice::UseExisting), Some(TagChoice::Replace)] {
        let req = CompleteRequest {
            tag: choice,
            ..request()
        };
        let (taken, next) = taken_of(prepare(&b.setup(), &req).await.unwrap_err());
        assert!(taken.release.is_some(), "{choice:?}");
        // v1.2.1 is a tag already (compared without the v).
        assert_eq!(next.as_deref(), Some("1.2.2"), "{choice:?}");
    }
    let err = prepare(&b.setup(), &request()).await.unwrap_err();
    assert!(err.to_string().contains("next free version"), "{err}");
    assert!(!err.to_string().contains("move"), "{err}");
}

#[tokio::test]
async fn the_existing_tag_is_released_as_it_is() {
    let b = bench(default_steps());
    taken_tag(&b);
    let req = CompleteRequest {
        tag: Some(TagChoice::UseExisting),
        ..request()
    };
    let plan = prepare(&b.setup(), &req).await.unwrap();
    assert_eq!(plan.commit.as_deref(), Some(OTHER));
    assert_eq!(plan.tag_choice, Some(TagChoice::UseExisting));
    assert!(plan.tag_taken.is_some());
    assert!(plan.steps[2].summary.starts_with("Use the existing tag"));
    let run = b.complete_confirmed(&req).await;
    assert_eq!(run.status, RunStatus::Done, "{:#?}", run.steps);
    assert_eq!(b.fake.count("create_tag"), 0);
    assert_eq!(b.fake.count("move_tag"), 0);
    assert_eq!(run.event.commit.as_deref(), Some(OTHER));
}

#[tokio::test]
async fn the_tag_moves_only_when_chosen() {
    let b = bench(default_steps());
    taken_tag(&b);
    let req = CompleteRequest {
        tag: Some(TagChoice::Replace),
        ..request()
    };
    let plan = prepare(&b.setup(), &req).await.unwrap();
    assert_eq!(plan.replaces.as_deref(), Some(OTHER));
    assert_eq!(plan.commit.as_deref(), Some(HEAD));
    assert!(plan.steps[2].summary.starts_with("Move the tag"));
    let plain = prepare(
        &b.setup(),
        &CompleteRequest {
            tag: None,
            ..request()
        },
    )
    .await;
    assert!(plain.is_err(), "without the choice it is refused");

    let run = b.complete_confirmed(&req).await;
    assert_eq!(run.status, RunStatus::Done, "{:#?}", run.steps);
    assert_eq!(b.fake.count("move_tag"), 1);
    assert!(
        run.steps[2].result.starts_with("moved the tag"),
        "{}",
        run.steps[2].result
    );
    let w = b.fake.world.lock().unwrap();
    assert_eq!(w.tags[0].commit, HEAD);
}

/// A run whose tag step met a tag made between the preview and the step: the milestone is
/// closed, the step failed with the facts.
async fn conflicted(b: &Bench) -> ReleaseRun {
    let plan = prepare(&b.setup(), &request()).await.unwrap();
    let token = b.book.issue(&plan.fingerprint).unwrap();
    let (run, proof) = complete(&b.setup(), &request(), &b.book, Some(&token))
        .await
        .unwrap();
    taken_tag(b);
    drive(&b.env(&no_inherit), &run.id, proof.as_ref())
        .await
        .unwrap()
}

#[tokio::test]
async fn a_tag_on_another_commit_fails_the_step_with_the_choices() {
    let b = bench(default_steps());
    let run = conflicted(&b).await;
    assert_eq!(
        states(&run),
        [
            StepState::Done,
            StepState::Done,
            StepState::Failed,
            StepState::Pending
        ]
    );
    assert_eq!(b.fake.count("create_tag"), 0);
    let conflict = run.steps[2].conflict.clone().unwrap();
    assert_eq!(conflict.taken.behind, Some(350));
    assert_eq!(conflict.next.as_deref(), Some("1.2.1"));
    let text = &run.steps[2].result;
    assert!(
        !text.contains(OTHER) && !text.contains(HEAD),
        "no full SHAs: {text}"
    );
    // Still on disk after a restart.
    assert_eq!(
        run_from_disk(b.dir.path(), &run.id).steps[2].conflict,
        Some(conflict)
    );
}

#[tokio::test]
async fn going_on_under_the_next_version_renames_the_closed_milestone() {
    let b = bench(default_steps());
    let run = conflicted(&b).await;
    let choice = TagResolution::NextVersion {
        version: "1.2.1".into(),
    };
    // Without the app's confirmation nothing changes.
    let err = resolve(&b.env(&no_inherit), &run.id, 2, &choice, &b.book, None)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        CompletionError::Refused(Refusal::NeedsConfirmation { .. })
    ));
    // A taken version is refused with its facts.
    let taken = TagResolution::NextVersion {
        version: "1.2.0".into(),
    };
    let err = resolve(
        &b.env(&no_inherit),
        &run.id,
        2,
        &taken,
        &b.book,
        Some(&b.token_for(&run)),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, CompletionError::Refused(Refusal::BadVersion { .. })),
        "{err}"
    );

    let (resolved, proof) = resolve(
        &b.env(&no_inherit),
        &run.id,
        2,
        &choice,
        &b.book,
        Some(&b.token_for(&run)),
    )
    .await
    .unwrap();
    assert_eq!(resolved.event.version, "1.2.1");
    assert_eq!(resolved.event.tag, "1.2.1");
    assert_eq!(resolved.event.milestone.title, "1.2.1");
    assert_ne!(resolved.event.fingerprint, run.event.fingerprint);
    assert!(resolved.steps[2].summary.contains("1.2.1"));
    assert_eq!(resolved.steps[2].conflict, None);
    let done = drive(&b.env(&no_inherit), &run.id, proof.as_ref())
        .await
        .unwrap();
    assert_eq!(done.status, RunStatus::Done, "{:#?}", done.steps);
    let w = b.fake.world.lock().unwrap();
    let milestone = w.milestones.iter().find(|m| m.id == 5).unwrap();
    assert_eq!(milestone.title, "1.2.1");
    assert!(!milestone.open);
    assert!(w.tags.iter().any(|t| t.name == "1.2.1" && t.commit == HEAD));
    assert!(w.releases.iter().any(|r| r.tag == "1.2.1"));
}

#[tokio::test]
async fn a_run_goes_on_with_the_existing_tag_or_moves_it() {
    let b = bench(default_steps());
    let run = conflicted(&b).await;
    let (_, proof) = resolve(
        &b.env(&no_inherit),
        &run.id,
        2,
        &TagResolution::UseExisting,
        &b.book,
        Some(&b.token_for(&run)),
    )
    .await
    .unwrap();
    let done = drive(&b.env(&no_inherit), &run.id, proof.as_ref())
        .await
        .unwrap();
    assert_eq!(done.status, RunStatus::Done, "{:#?}", done.steps);
    assert_eq!(done.event.commit.as_deref(), Some(OTHER));
    assert_eq!(b.fake.count("move_tag"), 0);

    let b = bench(default_steps());
    let run = conflicted(&b).await;
    let (_, proof) = resolve(
        &b.env(&no_inherit),
        &run.id,
        2,
        &TagResolution::Replace,
        &b.book,
        Some(&b.token_for(&run)),
    )
    .await
    .unwrap();
    let done = drive(&b.env(&no_inherit), &run.id, proof.as_ref())
        .await
        .unwrap();
    assert_eq!(done.status, RunStatus::Done, "{:#?}", done.steps);
    assert_eq!(b.fake.count("move_tag"), 1);
    assert_eq!(b.fake.world.lock().unwrap().tags[0].commit, HEAD);
}

#[tokio::test]
async fn a_tag_with_a_release_is_never_moved_by_a_run() {
    let b = bench(default_steps());
    let run = conflicted(&b).await;
    b.fake
        .world
        .lock()
        .unwrap()
        .releases
        .push(published("1.2.0"));
    for choice in [TagResolution::Replace, TagResolution::UseExisting] {
        let err = resolve(
            &b.env(&no_inherit),
            &run.id,
            2,
            &choice,
            &b.book,
            Some(&b.token_for(&run)),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, CompletionError::Refused(Refusal::TagTaken { .. })),
            "{err}"
        );
    }
    assert_eq!(b.fake.count("move_tag"), 0);
}

#[tokio::test]
async fn an_older_run_gets_the_choices_when_its_tag_is_looked_at_again() {
    let b = bench(default_steps());
    let run = conflicted(&b).await;
    // As a run stored before the check: no facts with the failed step.
    update(b.dir.path(), |file| {
        file.runs[0].steps[2].conflict = None;
    })
    .unwrap();
    let refreshed = refresh_conflict(&b.env(&no_inherit), &run.id)
        .await
        .unwrap();
    assert!(refreshed.steps[2].conflict.is_some());
    // The tag was deleted on the forge meanwhile: a plain retry works again.
    b.fake.world.lock().unwrap().tags.clear();
    let refreshed = refresh_conflict(&b.env(&no_inherit), &run.id)
        .await
        .unwrap();
    assert_eq!(refreshed.steps[2].conflict, None);
    assert_eq!(
        b.fake.writes().iter().filter(|w| w.contains("tag")).count(),
        0
    );
}

#[tokio::test]
async fn a_stuck_run_is_discarded_without_undoing_the_forge() {
    let b = bench(default_steps());
    let run = conflicted(&b).await;
    let writes = b.fake.writes().len();
    let gone = discard(&b.env(&no_inherit), &run.id, false).await.unwrap();
    assert!(!gone.reopened);
    assert!(runs(b.dir.path(), None, None).is_empty());
    assert_eq!(
        discarded(b.dir.path())[0].run.id,
        run.id,
        "the log keeps it"
    );
    assert_eq!(
        b.fake.writes().len(),
        writes,
        "nothing on the forge changed"
    );
    assert!(!b.fake.world.lock().unwrap().milestones[0].open);
    let again = discard(&b.env(&no_inherit), &run.id, false)
        .await
        .unwrap_err();
    assert!(matches!(
        again,
        CompletionError::Refused(Refusal::RunNotFound)
    ));

    // With "reopen" the milestone it closed opens again, and the release can be completed anew.
    let b = bench(default_steps());
    let run = conflicted(&b).await;
    let gone = discard(&b.env(&no_inherit), &run.id, true).await.unwrap();
    assert!(gone.reopened);
    assert!(b.fake.world.lock().unwrap().milestones[0].open);
    let err = prepare(&b.setup(), &request()).await.unwrap_err();
    assert!(
        matches!(err, CompletionError::Refused(Refusal::TagTaken { .. })),
        "{err}"
    );
}

#[tokio::test]
async fn only_a_stuck_run_is_discarded_and_reopen_needs_its_close() {
    let b = bench(default_steps());
    let done = b
        .complete_confirmed(&CompleteRequest {
            version: "1.2.0".into(),
            ..request()
        })
        .await;
    assert_eq!(done.status, RunStatus::Done);
    let err = discard(&b.env(&no_inherit), &done.id, false)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        CompletionError::Refused(Refusal::NotRetryable { .. })
    ));

    let b = bench(vec![
        ReleaseStep::Notes { changelog: None },
        ReleaseStep::CreateTag { message: None },
    ]);
    b.fake.fail("create_tag", true);
    let run = b.complete_confirmed(&request()).await;
    assert_eq!(run.status, RunStatus::Failed);
    let err = discard(&b.env(&no_inherit), &run.id, true)
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        CompletionError::Refused(Refusal::NotRetryable { .. })
    ));
    assert_eq!(
        runs(b.dir.path(), None, None).len(),
        1,
        "nothing was discarded"
    );
}

#[tokio::test]
async fn gitlab_publishes_since_it_has_no_drafts() {
    let mut b = bench(default_steps());
    b.kind = ForgeKind::GitLab;
    let plan = prepare(&b.setup(), &request()).await.unwrap();
    assert!(plan.steps[3].summary.contains("no drafts"));
    assert!(
        plan.notes.contains("(!12)"),
        "merge requests are !n: {}",
        plan.notes
    );
    let run = b.complete_confirmed(&request()).await;
    assert_eq!(run.status, RunStatus::Done);
    assert!(
        b.fake
            .calls()
            .contains(&"create_release 1.2.0 draft=false prerelease=false".to_owned())
    );
}

// --- notes ----------------------------------------------------------------------------------------

#[tokio::test]
async fn notes_group_issues_and_pulls_by_type() {
    let b = bench(vec![ReleaseStep::Notes { changelog: None }]);
    b.fake
        .world
        .lock()
        .unwrap()
        .issues
        .push(managed(14, &["documentation"], false, 5));
    let plan = prepare(&b.setup(), &request()).await.unwrap();
    assert_eq!(
        plan.notes,
        "### Breaking changes\n\n- Item 12 (#12)\n\n### Features\n\n- Item 10 (#10)\n\n\
         ### Fixes\n\n- Item 11 (#11)\n\n### Other changes\n\n- Item 14 (#14)\n"
    );
    assert_eq!(
        notes::render(ForgeKind::Gitea, &[]),
        "No issues or pull requests in this release.\n"
    );
}

#[test]
fn a_changelog_section_goes_before_the_last_release() {
    let section = notes::section("1.2.0", "2026-11-19", "### Fixes\n\n- A (#1)\n");
    assert_eq!(section, "## 1.2.0 - 2026-11-19\n\n### Fixes\n\n- A (#1)\n");
    let old = "# Changelog\n\n## Unreleased\n\n- x\n\n## 1.1.0 - 2026-10-01\n\n- y\n";
    let new = notes::insert_section(old, &section);
    assert_eq!(
        new,
        "# Changelog\n\n## Unreleased\n\n- x\n\n## 1.2.0 - 2026-11-19\n\n### Fixes\n\n- A (#1)\n\n\
         ## 1.1.0 - 2026-10-01\n\n- y\n"
    );
    assert!(notes::has_section(&new, "1.2.0"));
    assert!(notes::has_section("## [1.2.0] - x", "1.2.0"));
    assert!(!notes::has_section(&new, "1.2"));
    assert!(notes::insert_section("", &section).starts_with("# Changelog\n\n## 1.2.0"));
}

#[tokio::test]
async fn the_changelog_goes_in_a_pull_request_never_on_the_base() {
    let b = bench(vec![ReleaseStep::Notes {
        changelog: Some("CHANGELOG.md".into()),
    }]);
    b.fake.world.lock().unwrap().files.insert(
        ("main".into(), "CHANGELOG.md".into()),
        "# Changelog\n\n## 1.1.0 - 2026-10-01\n".into(),
    );
    let (run, _) = complete(&b.setup(), &request(), &b.book, None)
        .await
        .unwrap();
    let run = drive(&b.env(&no_inherit), &run.id, None).await.unwrap();
    assert_eq!(run.status, RunStatus::Done, "{:#?}", run.steps);
    assert_eq!(
        b.fake.writes(),
        [
            "commit_file CHANGELOG.md on release/1.2.0-notes from main",
            "open_pull release/1.2.0-notes -> main",
        ]
    );
    let content = b.fake.world.lock().unwrap().files
        [&("release/1.2.0-notes".to_owned(), "CHANGELOG.md".to_owned())]
        .clone();
    assert!(content.contains("## 1.2.0 - "), "{content}");
    assert!(content.find("## 1.2.0").unwrap() < content.find("## 1.1.0").unwrap());
    assert!(
        run.steps[0].result.contains("#42"),
        "{}",
        run.steps[0].result
    );

    // Done again (a retry after a crash): the open pull request is found, nothing is written.
    let writes = b.fake.writes().len();
    update(b.dir.path(), |f| {
        f.runs[0].steps[0].state = StepState::Pending
    })
    .unwrap();
    let run = drive(&b.env(&no_inherit), &run.id, None).await.unwrap();
    assert_eq!(run.status, RunStatus::Done);
    assert_eq!(b.fake.writes().len(), writes);
}

#[tokio::test]
async fn a_changelog_with_the_section_already_is_left_alone() {
    let b = bench(vec![ReleaseStep::Notes {
        changelog: Some("CHANGELOG.md".into()),
    }]);
    b.fake.world.lock().unwrap().files.insert(
        ("main".into(), "CHANGELOG.md".into()),
        "# Changelog\n\n## 1.2.0\n".into(),
    );
    let (run, _) = complete(&b.setup(), &request(), &b.book, None)
        .await
        .unwrap();
    let run = drive(&b.env(&no_inherit), &run.id, None).await.unwrap();
    assert_eq!(run.status, RunStatus::Done);
    assert!(b.fake.writes().is_empty());
}

// --- command steps ------------------------------------------------------------------------------

#[cfg(unix)]
fn command(command: &str, timeout_secs: u64) -> ReleaseStep {
    ReleaseStep::Command {
        name: "Script".into(),
        command: command.into(),
        timeout_secs,
        irreversible: false,
    }
}

#[cfg(unix)]
async fn run_one(
    b: &Bench,
    inherit: &(dyn Fn(&str) -> Option<OsString> + Send + Sync),
) -> ReleaseRun {
    let (run, _) = complete(&b.setup(), &request(), &b.book, None)
        .await
        .unwrap();
    drive(&b.env(inherit), &run.id, None).await.unwrap()
}

#[cfg(unix)]
#[tokio::test]
async fn a_command_gets_version_issues_and_notes() {
    let b = bench(vec![command(
        "echo \"v=$GITOODO_RELEASE_VERSION t=$GITOODO_RELEASE_TAG c=$GITOODO_RELEASE_COMMIT r=$GITOODO_REPO\"; \
         grep -c '\"number\"' \"$GITOODO_RELEASE_ISSUES\"; head -1 \"$GITOODO_RELEASE_NOTES_FILE\"; \
         printf '%s' \"$GITOODO_RELEASE_NOTES\" | head -1; pwd",
        30,
    )]);
    let run = run_one(&b, &no_inherit).await;
    let step = &run.steps[0];
    assert_eq!(step.state, StepState::Done, "{step:#?}");
    assert!(
        step.output.contains("v=1.2.0 t=1.2.0 c= r=o/r"),
        "{}",
        step.output
    );
    assert!(
        step.output.contains("\n3\n"),
        "three items: {}",
        step.output
    );
    assert_eq!(
        step.output.matches("### Breaking changes").count(),
        2,
        "{}",
        step.output
    );
    let cwd = std::fs::canonicalize(b.dir.path()).unwrap();
    assert!(
        step.output.contains(cwd.to_str().unwrap()),
        "{}",
        step.output
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_failing_command_fails_the_step_with_its_output() {
    let b = bench(vec![
        command("echo broken >&2; exit 3", 30),
        command("echo never", 30),
    ]);
    let run = run_one(&b, &no_inherit).await;
    assert_eq!(states(&run), [StepState::Failed, StepState::Pending]);
    assert!(run.steps[0].result.contains("exited with 3"));
    assert!(run.steps[0].output.contains("broken"));
}

#[cfg(unix)]
#[tokio::test]
async fn a_command_that_runs_too_long_is_stopped() {
    let b = bench(vec![command("sleep 30", 1)]);
    let started = std::time::Instant::now();
    let run = run_one(&b, &no_inherit).await;
    assert!(started.elapsed() < Duration::from_secs(20));
    assert_eq!(run.steps[0].state, StepState::Failed);
    assert!(
        run.steps[0].result.contains("longer than 1 s"),
        "{}",
        run.steps[0].result
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_command_never_sees_a_token() {
    let b = bench(vec![command("env", 30)]);
    // The process offers a token under every name; only the allow-listed names pass, and
    // those carry harmless values here.
    let offer = |name: &str| -> Option<OsString> {
        if name == "PATH" {
            std::env::var_os("PATH")
        } else if name.contains("TOKEN") || name.starts_with("GIT") || name.ends_with("KEY") {
            Some("secret-token-value".into())
        } else {
            Some("plain".into())
        }
    };
    let run = run_one(&b, &offer).await;
    let step = &run.steps[0];
    assert_eq!(step.state, StepState::Done, "{step:#?}");
    assert!(
        !step.output.contains("secret-token-value"),
        "{}",
        step.output
    );
    assert!(step.output.contains("GITOODO_RELEASE_VERSION=1.2.0"));
}

#[cfg(unix)]
#[tokio::test]
async fn a_command_without_a_checkout_fails_with_the_reason() {
    let mut b = bench(vec![command("true", 30)]);
    b.checkout = ScriptPlace::Not("no local checkout of o/r".into());
    let run = run_one(&b, &no_inherit).await;
    assert_eq!(run.steps[0].state, StepState::Failed);
    assert_eq!(run.steps[0].result, "no local checkout of o/r");
}

#[test]
fn runs_render_for_the_cli() {
    assert_eq!(render(&[]), "no release completed yet");
}

// ---------------------------------------------------------------------------------------------
// The release session by hand (#1146)
// ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn a_release_session_gathers_the_release_open_issues_first_and_writes_nothing() {
    use super::session::{GatherError, ItemState, gather};
    let fake = world();
    fake.world
        .lock()
        .unwrap()
        .issues
        .push(managed(9, &["bug"], true, 5));
    let got = gather(
        &fake,
        ForgeKind::GitLab,
        &repo(),
        &VersionConfig::default(),
        5,
    )
    .await
    .unwrap();
    assert_eq!(got.milestone.title, "1.2.0");
    let order: Vec<(u64, ItemState)> = got.items.iter().map(|i| (i.item.number, i.state)).collect();
    assert_eq!(
        order,
        [
            (9, ItemState::Open),
            (10, ItemState::Closed),
            (11, ItemState::Closed),
            (12, ItemState::Merged),
        ]
    );
    // The notes cover only what is done, with GitLab's merge request reference.
    assert!(got.notes.contains("!12"), "{}", got.notes);
    assert!(!got.notes.contains("#9"), "{}", got.notes);
    assert!(fake.writes().is_empty());
    assert!(matches!(
        gather(
            &fake,
            ForgeKind::Gitea,
            &repo(),
            &VersionConfig::default(),
            99
        )
        .await,
        Err(GatherError::NotFound)
    ));
    fake.world
        .lock()
        .unwrap()
        .milestones
        .push(milestone(7, "Sprint 3", true));
    assert!(matches!(
        gather(
            &fake,
            ForgeKind::Gitea,
            &repo(),
            &VersionConfig::default(),
            7
        )
        .await,
        Err(GatherError::NotARelease(_))
    ));
    fake.fail("milestone_issues", true);
    assert!(matches!(
        gather(
            &fake,
            ForgeKind::Gitea,
            &repo(),
            &VersionConfig::default(),
            5
        )
        .await,
        Err(GatherError::Forge(_))
    ));
}

#[test]
fn the_release_session_task_is_kept_per_repository_and_falls_back_to_the_default() {
    use super::session::{MAX_TASK_CHARS, task_or_default};
    use crate::orchestration::config::Config;
    let mut config = Config::default();
    assert_eq!(config.release_session_task("a", "o/r"), None);
    config
        .set_release_session_task("a", "o/r", Some("  Tag and publish.\r\n".into()))
        .unwrap();
    assert_eq!(
        config.release_session_task("a", "o/r"),
        Some("Tag and publish.")
    );
    assert_eq!(config.release_session_task("a", "o/other"), None);
    assert!(
        config
            .set_release_session_task("a", "o/r", Some("x".repeat(MAX_TASK_CHARS + 1)))
            .is_err()
    );
    let json = serde_json::to_string(&config).unwrap();
    let back: Config = serde_json::from_str(&json).unwrap();
    assert_eq!(
        back.release_session_task("a", "o/r"),
        Some("Tag and publish.")
    );
    config
        .set_release_session_task("a", "o/r", Some("   ".into()))
        .unwrap();
    assert_eq!(config.release_session_task("a", "o/r"), None);
    assert_eq!(
        task_or_default(config.release_session_task("a", "o/r")),
        super::session::DEFAULT_TASK
    );
}

#[tokio::test]
async fn every_ended_step_is_reported_after_it_was_stored() {
    let b = bench(default_steps());
    let plan = prepare(&b.setup(), &request()).await.unwrap();
    let token = b.book.issue(&plan.fingerprint).unwrap();
    let (run, proof) = complete(&b.setup(), &request(), &b.book, Some(&token))
        .await
        .unwrap();
    let seen = std::sync::Mutex::new(Vec::new());
    let dir = b.dir.path().to_path_buf();
    let ended = |run: &ReleaseRun, index: usize| {
        // The step is stored as ended before the app hears of it, so a poll it asks for sees it.
        let stored = super::run(&dir, &run.id).unwrap();
        assert_eq!(stored.steps[index].state, run.steps[index].state);
        seen.lock()
            .unwrap()
            .push((run.steps[index].step.kind(), run.steps[index].state));
    };
    let mut env = b.env(&no_inherit);
    env.step_ended = Some(&ended);
    let done = drive(&env, &run.id, proof.as_ref()).await.unwrap();
    assert_eq!(done.status, RunStatus::Done);
    let seen = seen.into_inner().unwrap();
    assert_eq!(seen.len(), done.steps.len());
    assert_eq!(seen[0], ("close_milestone", StepState::Done));
    assert!(seen.iter().all(|(_, state)| *state == StepState::Done));
}

#[tokio::test]
async fn a_paused_autopilot_is_noted_on_the_run_and_read_back() {
    let b = bench(default_steps());
    let plan = prepare(&b.setup(), &request()).await.unwrap();
    let token = b.book.issue(&plan.fingerprint).unwrap();
    let (run, _) = complete(&b.setup(), &request(), &b.book, Some(&token))
        .await
        .unwrap();
    assert!(!run.event.paused_autopilot);
    // A run that paused nothing carries no field, as older runs do.
    let json = serde_json::to_value(&run.event).unwrap();
    assert!(json.get("paused_autopilot").is_none());
    let noted = note_paused(b.dir.path(), &run.id).unwrap().unwrap();
    assert!(noted.event.paused_autopilot);
    assert!(
        super::run(b.dir.path(), &run.id)
            .unwrap()
            .event
            .paused_autopilot
    );
    // The fingerprint the confirmation is bound to stays the same.
    assert_eq!(noted.event.fingerprint, run.event.fingerprint);
    assert!(note_paused(b.dir.path(), "unknown").unwrap().is_none());
}

// --- tag prefix (#2086) -------------------------------------------------------------------------

fn prefixed(steps: Vec<ReleaseStep>) -> Bench {
    let mut b = bench(steps);
    b.version.tag_prefix = "v".into();
    b
}

#[tokio::test]
async fn the_tag_prefix_names_tag_and_release_while_the_version_stays_plain() {
    for typed in ["1.2.1", "v1.2.1"] {
        let b = prefixed(default_steps());
        let req = CompleteRequest {
            version: typed.into(),
            ..request()
        };
        let plan = prepare(&b.setup(), &req).await.unwrap();
        assert_eq!(plan.version, "1.2.1");
        assert_eq!(plan.tag, "v1.2.1");
        assert!(
            plan.steps[2].summary.contains("tag v1.2.1 on"),
            "{}",
            plan.steps[2].summary
        );
        let run = b.complete_confirmed(&req).await;
        assert_eq!(run.status, RunStatus::Done, "{:#?}", run.steps);
        assert_eq!(run.event.version, "1.2.1");
        assert_eq!(run.event.tag, "v1.2.1");
        assert_eq!(
            b.fake.writes(),
            [
                "edit_milestone 5 title=Some(\"1.2.1\") open=Some(false)".to_owned(),
                format!("create_tag v1.2.1 {HEAD} Some(\"Release 1.2.1\")"),
                "create_release v1.2.1 draft=true prerelease=false".to_owned(),
            ]
        );
    }
}

#[tokio::test]
async fn without_a_tag_prefix_a_v_typed_with_the_version_stays_in_it() {
    let b = bench(default_steps());
    let plan = prepare(
        &b.setup(),
        &CompleteRequest {
            version: "v1.2.1".into(),
            ..request()
        },
    )
    .await
    .unwrap();
    assert_eq!(plan.version, "v1.2.1");
    assert_eq!(plan.tag, "v1.2.1");
}

#[tokio::test]
async fn the_taken_check_looks_at_the_prefixed_tag() {
    // The plain tag of the version is no conflict once the repository tags with a prefix.
    let b = prefixed(default_steps());
    taken_tag(&b);
    let plan = prepare(&b.setup(), &request()).await.unwrap();
    assert_eq!(plan.tag, "v1.2.0");
    assert_eq!(plan.tag_taken, None);

    // The prefixed one is, and the next free version skips the prefixed tags too.
    let b = prefixed(default_steps());
    {
        let mut w = b.fake.world.lock().unwrap();
        for (name, commit) in [("v1.2.0", OTHER), ("v1.2.1", OTHER)] {
            w.tags.push(TagRef {
                name: name.into(),
                commit: commit.into(),
            });
        }
    }
    let (taken, next) = taken_of(prepare(&b.setup(), &request()).await.unwrap_err());
    assert_eq!(taken.tag, "v1.2.0");
    assert_eq!(next.as_deref(), Some("1.2.2"));
}

#[tokio::test]
async fn going_on_under_the_next_version_keeps_the_tag_prefix() {
    let b = prefixed(default_steps());
    let plan = prepare(&b.setup(), &request()).await.unwrap();
    let token = b.book.issue(&plan.fingerprint).unwrap();
    let (run, proof) = complete(&b.setup(), &request(), &b.book, Some(&token))
        .await
        .unwrap();
    b.fake.world.lock().unwrap().tags.push(TagRef {
        name: "v1.2.0".into(),
        commit: OTHER.into(),
    });
    let run = drive(&b.env(&no_inherit), &run.id, proof.as_ref())
        .await
        .unwrap();
    assert_eq!(run.steps[2].state, StepState::Failed);
    let conflict = run.steps[2].conflict.clone().unwrap();
    assert_eq!(conflict.taken.tag, "v1.2.0");
    assert_eq!(conflict.next.as_deref(), Some("1.2.1"));
    let choice = TagResolution::NextVersion {
        version: "1.2.1".into(),
    };
    let (resolved, proof) = resolve(
        &b.env(&no_inherit),
        &run.id,
        2,
        &choice,
        &b.book,
        Some(&b.token_for(&run)),
    )
    .await
    .unwrap();
    assert_eq!(resolved.event.version, "1.2.1");
    assert_eq!(resolved.event.tag, "v1.2.1");
    let done = drive(&b.env(&no_inherit), &run.id, proof.as_ref())
        .await
        .unwrap();
    assert_eq!(done.status, RunStatus::Done, "{:#?}", done.steps);
    let w = b.fake.world.lock().unwrap();
    assert!(
        w.tags
            .iter()
            .any(|t| t.name == "v1.2.1" && t.commit == HEAD)
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_command_gets_the_prefixed_tag_and_the_plain_version() {
    let b = prefixed(vec![command(
        "echo \"v=$GITOODO_RELEASE_VERSION t=$GITOODO_RELEASE_TAG\"",
        30,
    )]);
    let run = run_one(&b, &no_inherit).await;
    let step = &run.steps[0];
    assert_eq!(step.state, StepState::Done, "{step:#?}");
    assert!(step.output.contains("v=1.2.0 t=v1.2.0"), "{}", step.output);
}

#[tokio::test]
async fn a_milestone_titled_like_the_prefixed_tag_keeps_its_title() {
    let b = prefixed(default_steps());
    b.fake.world.lock().unwrap().milestones[0].title = "v1.2.0".into();
    let plan = prepare(&b.setup(), &request()).await.unwrap();
    assert_eq!(plan.steps[0].summary, "Close the milestone v1.2.0");
    let run = b.complete_confirmed(&request()).await;
    assert_eq!(run.status, RunStatus::Done, "{:#?}", run.steps);
    assert_eq!(
        b.fake.writes(),
        [
            "edit_milestone 5 title=None open=Some(false)".to_owned(),
            format!("create_tag v1.2.0 {HEAD} Some(\"Release 1.2.0\")"),
            "create_release v1.2.0 draft=true prerelease=false".to_owned(),
        ]
    );
}
