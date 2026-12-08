use super::*;
use crate::forge::ForgeError;
use crate::forge::release::{ForgeRelease, TagRef};
use crate::model::{Comment, Issue, IssueKind, IssueQuery, LabelCount, User};
use async_trait::async_trait;
use std::sync::Mutex;
use time::OffsetDateTime;

#[derive(Default)]
struct Memory {
    milestones: Vec<Milestone>,
    issues: Vec<ManagedIssue>,
    tags: Vec<TagRef>,
    releases: Vec<ForgeRelease>,
    /// Every write, in order.
    writes: Vec<String>,
    /// The tag deletion fails.
    tag_refused: bool,
}

#[derive(Default)]
struct Forge(Mutex<Memory>);

fn repo() -> Repo {
    Repo {
        full_name: "o/r".into(),
        owner: "o".into(),
        size_kb: None,
        forge_id: 1,
        html_url: "http://forge/o/r".into(),
    }
}

#[async_trait]
impl ForgeAdapter for Forge {
    async fn current_user(&self) -> Result<User, ForgeError> {
        Ok(User {
            login: "me".into(),
            display_name: None,
            avatar_url: None,
        })
    }
    async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
        Ok(Vec::new())
    }
    async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
        Ok(vec![repo()])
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
        unreachable!("removing a release writes no comment")
    }
    async fn close_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<(), ForgeError> {
        unreachable!("removing a release closes no issue")
    }
    async fn label_counts(&self, _: &Repo, _: &[String]) -> Result<Vec<LabelCount>, ForgeError> {
        Ok(Vec::new())
    }
    async fn managed_issues(&self, _: &Repo) -> Result<Vec<ManagedIssue>, ForgeError> {
        Ok(self.0.lock().unwrap().issues.clone())
    }
    async fn milestones(&self, _: &Repo) -> Result<Vec<Milestone>, ForgeError> {
        Ok(self.0.lock().unwrap().milestones.clone())
    }
    async fn milestone_issues(
        &self,
        _: &Repo,
        milestone: &Milestone,
    ) -> Result<Vec<ManagedIssue>, ForgeError> {
        let m = self.0.lock().unwrap();
        Ok(m.issues
            .iter()
            .filter(|i| i.milestone == Some(milestone.id))
            .cloned()
            .collect())
    }
    async fn set_milestone(
        &self,
        _: &Repo,
        number: u64,
        milestone: Option<u64>,
    ) -> Result<(), ForgeError> {
        let mut m = self.0.lock().unwrap();
        m.writes.push(format!("milestone #{number} {milestone:?}"));
        if let Some(i) = m.issues.iter_mut().find(|i| i.issue.number == number) {
            i.milestone = milestone;
        }
        Ok(())
    }
    async fn add_labels(
        &self,
        _: &Repo,
        number: u64,
        _: IssueKind,
        labels: &[String],
    ) -> Result<(), ForgeError> {
        let mut m = self.0.lock().unwrap();
        m.writes
            .push(format!("label #{number} +{}", labels.join(",")));
        if let Some(i) = m.issues.iter_mut().find(|i| i.issue.number == number) {
            i.issue.labels.extend(labels.iter().cloned());
        }
        Ok(())
    }
    async fn remove_label(
        &self,
        _: &Repo,
        number: u64,
        _: IssueKind,
        label: &str,
    ) -> Result<(), ForgeError> {
        let mut m = self.0.lock().unwrap();
        m.writes.push(format!("label #{number} -{label}"));
        if let Some(i) = m.issues.iter_mut().find(|i| i.issue.number == number) {
            i.issue.labels.retain(|l| l != label);
        }
        Ok(())
    }
    async fn create_milestone(&self, _: &Repo, title: &str) -> Result<(), ForgeError> {
        self.0
            .lock()
            .unwrap()
            .writes
            .push(format!("create milestone {title}"));
        Ok(())
    }
    async fn close_milestone(&self, _: &Repo, id: u64) -> Result<(), ForgeError> {
        let mut m = self.0.lock().unwrap();
        m.writes.push(format!("close milestone {id}"));
        if let Some(found) = m.milestones.iter_mut().find(|x| x.id == id) {
            found.open = false;
        }
        Ok(())
    }
    async fn delete_milestone(&self, _: &Repo, milestone: &Milestone) -> Result<(), ForgeError> {
        let mut m = self.0.lock().unwrap();
        m.writes.push(format!("delete milestone {}", milestone.id));
        m.milestones.retain(|x| x.id != milestone.id);
        // As every forge does: its issues lose the link.
        for i in &mut m.issues {
            if i.milestone == Some(milestone.id) {
                i.milestone = None;
            }
        }
        Ok(())
    }
    async fn tag(&self, _: &Repo, name: &str) -> Result<Option<TagRef>, ForgeError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .tags
            .iter()
            .find(|t| t.name == name)
            .cloned())
    }
    async fn delete_tag(&self, _: &Repo, name: &str) -> Result<(), ForgeError> {
        let mut m = self.0.lock().unwrap();
        if m.tag_refused {
            return Err(ForgeError::Forbidden {
                missing_scope: None,
            });
        }
        m.writes.push(format!("delete tag {name}"));
        m.tags.retain(|t| t.name != name);
        Ok(())
    }
    async fn release_by_tag(
        &self,
        _: &Repo,
        tag: &str,
    ) -> Result<Option<ForgeRelease>, ForgeError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .releases
            .iter()
            .find(|r| r.tag == tag)
            .cloned())
    }
}

fn milestone(id: u64, title: &str) -> Milestone {
    Milestone {
        id,
        title: title.into(),
        open: true,
        ..Milestone::default()
    }
}

fn issue(number: u64, open: bool, milestone: Option<u64>, labels: &[&str]) -> ManagedIssue {
    ManagedIssue {
        issue: Issue {
            repo: "o/r".into(),
            number,
            kind: IssueKind::Issue,
            title: format!("Issue {number}"),
            body: String::new(),
            labels: labels.iter().map(|l| (*l).to_owned()).collect(),
            assignees: vec![],
            author: "me".into(),
            last_commenter: None,
            comments: 0,
            open,
            updated_at: OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        },
        milestone,
        milestone_title: None,
        created_at: OffsetDateTime::UNIX_EPOCH,
        closed_at: None,
        issue_type: None,
    }
}

/// A state folder of its own per test.
fn state(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "gitoodo-release-remove-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Writes one run of milestone `id` (status from its steps) into the state folder.
fn put_run(dir: &Path, id: u64, version: &str, tagged: bool, status: &str, discarded: bool) {
    let tag_state = if tagged { "done" } else { "pending" };
    let run = serde_json::json!({
        "id": format!("run-{id}-{status}"),
        "event": {
            "account": "acc",
            "repo": "o/r",
            "milestone": {"id": id, "title": version},
            "version": version,
            "tag": version,
            "base": "main",
            "commit": "abcdef1234567",
            "at": "2026-11-19T10:00:00Z",
            "fingerprint": "f",
        },
        "items": [],
        "steps": [
            {"step": {"kind": "close_milestone"}, "irreversible": false, "summary": "close",
             "state": "done"},
            {"step": {"kind": "create_tag"}, "irreversible": true, "summary": "tag",
             "state": tag_state},
            {"step": {"kind": "create_release", "draft": true}, "irreversible": true,
             "summary": "release", "state": "failed"},
        ],
        "status": status,
        "updated_at": "2026-11-19T10:00:00Z",
    });
    serde_json::from_value::<ReleaseRun>(run.clone()).expect("a run as the store keeps it");
    let file = if discarded {
        serde_json::json!({"runs": [], "discarded": [
            {"run": run, "at": "2026-11-19T11:00:00Z", "reopened": true}
        ]})
    } else {
        serde_json::json!({"runs": [run]})
    };
    std::fs::write(dir.join(release_run::STATE_FILE), file.to_string()).unwrap();
}

fn forge_with(milestones: Vec<Milestone>, issues: Vec<ManagedIssue>) -> Forge {
    Forge(Mutex::new(Memory {
        milestones,
        issues,
        ..Memory::default()
    }))
}

fn request(milestone: u64, mode: Mode, open_to: Destination) -> Request {
    Request {
        milestone,
        mode,
        open_to,
        unlink_closed: false,
        delete_tag: false,
    }
}

async fn run_remove(forge: &Forge, dir: &Path, request: Request) -> Removal {
    remove(
        forge,
        ForgeKind::Gitea,
        "",
        &Profile::default(),
        dir,
        "acc",
        "o/r",
        request,
        &|_| {},
    )
    .await
    .unwrap()
}

/// The example of #1476: v1.0.0 next to v0.1.0. Its open issues go to v0.1.0, which is next
/// once v1.0.0 is gone; its closed issues lose the link; the milestone is deleted.
#[tokio::test]
async fn deleting_a_release_moves_its_open_issues_and_unlinks_the_closed() {
    let dir = state("delete");
    let forge = forge_with(
        vec![milestone(3, "v0.1.0"), milestone(6, "v1.0.0")],
        vec![
            issue(1, true, Some(6), &["release:next"]),
            issue(2, true, Some(6), &[]),
            issue(3, false, Some(6), &[]),
            issue(4, true, Some(3), &[]),
        ],
    );
    let seen = preview(&forge, ForgeKind::Gitea, "", &dir, "acc", "o/r", 6)
        .await
        .unwrap();
    assert_eq!(seen.title, "v1.0.0");
    assert!(!seen.next, "v0.1.0 is next (lower version)");
    assert_eq!(seen.open.len(), 2);
    assert_eq!(seen.closed, 1);
    assert_eq!(seen.next_after.as_deref(), Some("v0.1.0"));
    assert_eq!(seen.others.len(), 1);
    assert_eq!(seen.refusal, None);
    assert_eq!(seen.tag, None);
    assert!(
        forge.0.lock().unwrap().writes.is_empty(),
        "the preview writes nothing"
    );

    let done = run_remove(&forge, &dir, request(6, Mode::Delete, Destination::Next)).await;
    let Removal::Done(outcome) = done else {
        panic!("refused: {done:?}");
    };
    assert_eq!(outcome.moved, [1, 2]);
    let m = forge.0.lock().unwrap();
    assert!(m.milestones.iter().all(|x| x.id != 6));
    let where_ = |n: u64| m.issues.iter().find(|i| i.issue.number == n).unwrap();
    assert_eq!(where_(1).milestone, Some(3));
    assert!(
        where_(1).issue.labels.is_empty(),
        "release:next goes once it has a milestone"
    );
    assert_eq!(where_(2).milestone, Some(3));
    assert_eq!(where_(3).milestone, None, "closed issues lose the link");
    assert!(m.writes.iter().all(|w| !w.starts_with("create")));
    // The moves come before the delete.
    assert_eq!(m.writes.last().unwrap(), "delete milestone 6");
}

/// #1512: the row follows the removal step by step, and the note names where the issues went.
#[tokio::test]
async fn a_removal_reports_its_steps_and_where_the_issues_went() {
    let dir = state("progress");
    let forge = forge_with(
        vec![milestone(3, "v0.1.0"), milestone(6, "v1.0.0")],
        (1..=6).map(|n| issue(n, true, Some(6), &[])).collect(),
    );
    let steps = std::sync::Mutex::new(Vec::new());
    let done = remove(
        &forge,
        ForgeKind::Gitea,
        "",
        &Profile::default(),
        &dir,
        "acc",
        "o/r",
        request(6, Mode::Delete, Destination::Next),
        &|p| steps.lock().unwrap().push(p),
    )
    .await
    .unwrap();
    let Removal::Done(outcome) = done else {
        panic!("refused: {done:?}");
    };
    assert_eq!(
        outcome.moved,
        [1, 2, 3, 4, 5, 6],
        "in order, though written a few at once"
    );
    assert_eq!(outcome.moved_to.as_deref(), Some("v0.1.0"));
    let steps = steps.into_inner().unwrap();
    let mut expected = vec![Progress::Move { done: 0, total: 6 }];
    expected.extend((1..=6).map(|done| Progress::Move { done, total: 6 }));
    expected.push(Progress::Milestone);
    assert_eq!(steps, expected);
}

/// The only release goes: "next release" is the next release without a version then
/// (`release:next`); "no release" takes the issues out of every release.
#[tokio::test]
async fn without_another_release_next_means_the_label_and_none_means_out() {
    let dir = state("label");
    let forge = forge_with(
        vec![milestone(6, "v1.0.0")],
        vec![issue(1, true, Some(6), &[]), issue(2, true, Some(6), &[])],
    );
    let seen = preview(&forge, ForgeKind::Gitea, "", &dir, "acc", "o/r", 6)
        .await
        .unwrap();
    assert!(seen.next);
    assert_eq!(seen.next_after, None);
    run_remove(&forge, &dir, request(6, Mode::Delete, Destination::Next)).await;
    for i in &forge.0.lock().unwrap().issues {
        assert_eq!(i.milestone, None);
        assert_eq!(i.issue.labels, ["release:next"], "#{}", i.issue.number);
    }

    let forge = forge_with(
        vec![milestone(6, "v1.0.0")],
        vec![issue(1, true, Some(6), &["release:next"])],
    );
    run_remove(&forge, &dir, request(6, Mode::Delete, Destination::None)).await;
    let m = forge.0.lock().unwrap();
    assert_eq!(m.issues[0].milestone, None);
    assert!(m.issues[0].issue.labels.is_empty());
}

/// Closing keeps the milestone and its closed issues, unless asked to unlink them.
#[tokio::test]
async fn closing_keeps_the_closed_issues_unless_asked() {
    let dir = state("close");
    let make = || {
        forge_with(
            vec![milestone(3, "v0.1.0"), milestone(6, "v1.0.0")],
            vec![issue(1, true, Some(6), &[]), issue(2, false, Some(6), &[])],
        )
    };
    let forge = make();
    let target = Destination::Release { id: 3 };
    run_remove(&forge, &dir, request(6, Mode::Close, target)).await;
    {
        let m = forge.0.lock().unwrap();
        assert!(m.milestones.iter().any(|x| x.id == 6 && !x.open));
        assert_eq!(m.issues[0].milestone, Some(3));
        assert_eq!(m.issues[1].milestone, Some(6), "the closed issue keeps it");
    }
    let forge = make();
    let mut unlink = request(6, Mode::Close, target);
    unlink.unlink_closed = true;
    let Removal::Done(outcome) = run_remove(&forge, &dir, unlink).await else {
        panic!("refused");
    };
    assert_eq!(outcome.unlinked, [2]);
    assert_eq!(forge.0.lock().unwrap().issues[1].milestone, None);
}

/// The open issues cannot go into the release that goes, nor into one that is not open.
#[tokio::test]
async fn the_destination_must_be_another_open_release() {
    let dir = state("dest");
    for id in [6, 99] {
        let forge = forge_with(
            vec![milestone(6, "v1.0.0")],
            vec![issue(1, true, Some(6), &[])],
        );
        let err = remove(
            &forge,
            ForgeKind::Gitea,
            "",
            &Profile::default(),
            &dir,
            "acc",
            "o/r",
            request(6, Mode::Delete, Destination::Release { id }),
            &|_| {},
        )
        .await
        .unwrap_err();
        assert!(matches!(err, AnswerError::Invalid(_)), "{err:?}");
        assert!(forge.0.lock().unwrap().writes.is_empty(), "nothing written");
    }
}

/// Refusals: a GitLab group milestone, a run in progress, a published release (delete only),
/// an unknown or closed milestone. Nothing is written then.
#[tokio::test]
async fn refusals_write_nothing() {
    let dir = state("refuse");
    let mut group = milestone(6, "v1.0.0");
    group.group_id = Some(9);
    let forge = forge_with(vec![group], vec![issue(1, true, Some(6), &[])]);
    let refused = remove(
        &forge,
        ForgeKind::GitLab,
        "",
        &Profile::default(),
        &dir,
        "acc",
        "o/r",
        request(6, Mode::Close, Destination::Next),
        &|_| {},
    )
    .await
    .unwrap();
    assert_eq!(
        refused,
        Removal::Refused {
            refusal: Refusal::GroupMilestone
        }
    );
    assert!(forge.0.lock().unwrap().writes.is_empty());

    // A run that waits or failed blocks both ways; a discarded one does not.
    put_run(&dir, 6, "v1.0.0", false, "failed", false);
    let forge = forge_with(vec![milestone(6, "v1.0.0")], vec![]);
    for mode in [Mode::Delete, Mode::Close] {
        let refused = run_remove(&forge, &dir, request(6, mode, Destination::Next)).await;
        assert_eq!(
            refused,
            Removal::Refused {
                refusal: Refusal::RunActive {
                    version: "v1.0.0".into()
                }
            }
        );
    }
    put_run(&dir, 6, "v1.0.0", false, "failed", true);
    let seen = preview(&forge, ForgeKind::Gitea, "", &dir, "acc", "o/r", 6)
        .await
        .unwrap();
    assert_eq!(seen.refusal, None);

    // Published: closing is fine, deleting is refused.
    let dir = state("published");
    let forge = forge_with(vec![milestone(6, "v1.0.0")], vec![]);
    forge.0.lock().unwrap().releases.push(ForgeRelease {
        id: 1,
        tag: "v1.0.0".into(),
        name: "v1.0.0".into(),
        body: String::new(),
        draft: false,
        prerelease: false,
        html_url: String::new(),
    });
    let refused = run_remove(&forge, &dir, request(6, Mode::Delete, Destination::Next)).await;
    assert_eq!(
        refused,
        Removal::Refused {
            refusal: Refusal::Published {
                tag: "v1.0.0".into()
            }
        }
    );
    assert!(forge.0.lock().unwrap().writes.is_empty());
    assert!(matches!(
        run_remove(&forge, &dir, request(6, Mode::Close, Destination::Next)).await,
        Removal::Done(_)
    ));

    for id in [6, 42] {
        let mut closed = milestone(6, "v1.0.0");
        closed.open = false;
        let forge = forge_with(vec![closed], vec![]);
        let refused = run_remove(&forge, &dir, request(id, Mode::Delete, Destination::Next)).await;
        assert_eq!(
            refused,
            Removal::Refused {
                refusal: Refusal::NotFound
            }
        );
    }
}

/// The tag of a run that never published goes along when asked; a tag with a release, on
/// another commit, or one Gitoodo did not make stays.
#[tokio::test]
async fn only_the_own_unpublished_tag_is_offered_and_deleted() {
    let dir = state("tag");
    put_run(&dir, 6, "v1.0.0", true, "failed", true);
    let make = |commit: &str| {
        let forge = forge_with(vec![milestone(6, "v1.0.0")], vec![]);
        forge.0.lock().unwrap().tags.push(TagRef {
            name: "v1.0.0".into(),
            commit: commit.into(),
        });
        forge
    };
    let forge = make("abcdef1234567890");
    let seen = preview(&forge, ForgeKind::Gitea, "", &dir, "acc", "o/r", 6)
        .await
        .unwrap();
    assert_eq!(seen.tag.as_deref(), Some("v1.0.0"));
    let mut asked = request(6, Mode::Delete, Destination::Next);
    asked.delete_tag = true;
    let Removal::Done(outcome) = run_remove(&forge, &dir, asked).await else {
        panic!("refused");
    };
    assert_eq!(outcome.tag_deleted.as_deref(), Some("v1.0.0"));
    assert!(forge.0.lock().unwrap().tags.is_empty());

    // Not asked: it stays.
    let forge = make("abcdef1234567890");
    run_remove(&forge, &dir, request(6, Mode::Delete, Destination::Next)).await;
    assert_eq!(forge.0.lock().unwrap().tags.len(), 1);

    // Someone made it again on another commit: never offered.
    let forge = make("1234567abcdef");
    let seen = preview(&forge, ForgeKind::Gitea, "", &dir, "acc", "o/r", 6)
        .await
        .unwrap();
    assert_eq!(seen.tag, None);
    run_remove(&forge, &dir, asked).await;
    assert_eq!(forge.0.lock().unwrap().tags.len(), 1);

    // A draft release of the tag: the release can be deleted, the tag is not offered.
    let forge = make("abcdef1234567890");
    forge.0.lock().unwrap().releases.push(ForgeRelease {
        id: 1,
        tag: "v1.0.0".into(),
        name: "v1.0.0".into(),
        body: String::new(),
        draft: true,
        prerelease: false,
        html_url: String::new(),
    });
    let seen = preview(&forge, ForgeKind::Gitea, "", &dir, "acc", "o/r", 6)
        .await
        .unwrap();
    assert_eq!(seen.delete_refusal, None);
    assert_eq!(seen.tag, None);

    // A tag without any run of Gitoodo: never offered.
    let dir = state("tag-foreign");
    let forge = make("abcdef1234567890");
    let seen = preview(&forge, ForgeKind::Gitea, "", &dir, "acc", "o/r", 6)
        .await
        .unwrap();
    assert_eq!(seen.tag, None);

    // The forge refuses the tag: the release is gone all the same, the outcome says so.
    let dir = state("tag-refused");
    put_run(&dir, 6, "v1.0.0", true, "failed", true);
    let forge = make("abcdef1234567890");
    forge.0.lock().unwrap().tag_refused = true;
    let Removal::Done(outcome) = run_remove(&forge, &dir, asked).await else {
        panic!("refused");
    };
    assert_eq!(outcome.tag_failed.as_deref(), Some("v1.0.0"));
    assert!(forge.0.lock().unwrap().milestones.is_empty());
}

/// More open issues than one membership change takes still all move.
#[tokio::test]
async fn many_open_issues_move_in_batches() {
    let dir = state("many");
    let issues = (1..=150).map(|n| issue(n, true, Some(6), &[])).collect();
    let forge = forge_with(vec![milestone(3, "v0.1.0"), milestone(6, "v1.0.0")], issues);
    let Removal::Done(outcome) = run_remove(
        &forge,
        &dir,
        request(6, Mode::Delete, Destination::Release { id: 3 }),
    )
    .await
    else {
        panic!("refused");
    };
    assert_eq!(outcome.moved.len(), 150);
    assert!(
        forge
            .0
            .lock()
            .unwrap()
            .issues
            .iter()
            .all(|i| i.milestone == Some(3))
    );
}

/// With a tag prefix the published release of the milestone's tag is found under the prefixed
/// name (#2086), and a title that has the prefix already is not prefixed twice.
#[tokio::test]
async fn a_published_release_is_found_under_the_prefixed_tag() {
    for title in ["1.0.0", "v1.0.0"] {
        let dir = state(&format!("prefixed-{title}"));
        let forge = forge_with(vec![milestone(6, title)], vec![]);
        forge.0.lock().unwrap().releases.push(ForgeRelease {
            id: 1,
            tag: "v1.0.0".into(),
            name: "1.0.0".into(),
            body: String::new(),
            draft: false,
            prerelease: false,
            html_url: String::new(),
        });
        let seen = preview(&forge, ForgeKind::Gitea, "v", &dir, "acc", "o/r", 6)
            .await
            .unwrap();
        assert_eq!(
            seen.delete_refusal,
            Some(Refusal::Published {
                tag: "v1.0.0".into()
            }),
            "{title}"
        );
    }
}
