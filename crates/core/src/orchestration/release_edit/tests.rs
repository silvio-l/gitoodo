use super::*;
use crate::forge::ForgeError;
use crate::forge::maintenance::ManagedIssue;
use crate::model::{Comment, Issue, IssueKind, IssueQuery, LabelCount, Repo, User};
use async_trait::async_trait;
use std::sync::Mutex;

#[derive(Default)]
struct Forge {
    milestones: Mutex<Vec<Milestone>>,
    edits: Mutex<Vec<String>>,
    /// Tag name and commit; `None`: the tags cannot be read.
    tags: Option<Vec<(String, String)>>,
}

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
        unreachable!("editing a release writes no comment")
    }
    async fn close_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<(), ForgeError> {
        unreachable!("editing a release closes no issue")
    }
    async fn label_counts(&self, _: &Repo, _: &[String]) -> Result<Vec<LabelCount>, ForgeError> {
        Ok(Vec::new())
    }
    async fn managed_issues(&self, _: &Repo) -> Result<Vec<ManagedIssue>, ForgeError> {
        Ok(Vec::new())
    }
    async fn milestones(&self, _: &Repo) -> Result<Vec<Milestone>, ForgeError> {
        Ok(self.milestones.lock().unwrap().clone())
    }
    async fn tag(
        &self,
        _: &Repo,
        name: &str,
    ) -> Result<Option<crate::forge::release::TagRef>, ForgeError> {
        let Some(tags) = &self.tags else {
            return Err(ForgeError::NotFound);
        };
        Ok(tags
            .iter()
            .find(|(t, _)| t == name)
            .map(|(t, c)| crate::forge::release::TagRef {
                name: t.clone(),
                commit: c.clone(),
            }))
    }
    async fn edit_milestone(
        &self,
        _: &Repo,
        milestone: &Milestone,
        edit: &MilestoneEdit,
    ) -> Result<Milestone, ForgeError> {
        self.edits
            .lock()
            .unwrap()
            .push(format!("{}: {}", milestone.id, edit.summary()));
        let mut all = self.milestones.lock().unwrap();
        let m = all.iter_mut().find(|m| m.id == milestone.id).unwrap();
        if let Some(title) = &edit.title {
            m.title.clone_from(title);
        }
        if let Some(due) = &edit.due {
            m.due = Some(due.clone());
        } else if edit.clear_due {
            m.due = None;
        }
        if let Some(open) = edit.open {
            m.open = open;
        }
        Ok(m.clone())
    }
}

fn release(id: u64, title: &str, due: Option<&str>) -> Milestone {
    Milestone {
        id,
        title: title.into(),
        open: true,
        due: due.map(Into::into),
        ..Milestone::default()
    }
}

fn forge(milestones: Vec<Milestone>) -> Forge {
    Forge {
        milestones: Mutex::new(milestones),
        ..Forge::default()
    }
}

fn state(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "gitoodo-release-edit-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn request(milestone: u64) -> Request {
    Request {
        milestone,
        title: None,
        due: DueChange::Keep,
        description: None,
        open: None,
        trigger: Trigger::EditDialog,
        confirmed: false,
    }
}

async fn run(f: &Forge, kind: ForgeKind, dir: &Path, r: &Request) -> Edited {
    edit(f, kind, &VersionConfig::default(), dir, "acc", "o/r", r)
        .await
        .unwrap()
}

#[tokio::test]
async fn moving_the_due_date_writes_once_and_keeps_the_rest() {
    let dir = state("move");
    let f = forge(vec![release(1, "v1.5.5", Some("2026-11-11"))]);
    let r = Request {
        due: DueChange::Set {
            date: "2026-12-01".into(),
        },
        trigger: Trigger::MoveDate,
        ..request(1)
    };
    let Edited::Done(saved) = run(&f, ForgeKind::Gitea, &dir, &r).await else {
        panic!("saved")
    };
    assert_eq!(saved.due.as_deref(), Some("2026-12-01"));
    assert_eq!(saved.title, "v1.5.5");
    assert_eq!(saved.next.as_deref(), Some("v1.5.5"));
    assert_eq!(*f.edits.lock().unwrap(), vec!["1: due=2026-12-01"]);
    // The same again changes nothing and writes nothing.
    run(&f, ForgeKind::Gitea, &dir, &r).await;
    assert_eq!(f.edits.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn renaming_checks_version_collision_and_scheme() {
    let dir = state("rename");
    let f = forge(vec![
        release(1, "v1.5.5", None),
        Milestone {
            open: false,
            ..release(2, "v1.6.0", None)
        },
    ]);
    let named = |title: &str| Request {
        title: Some(title.into()),
        ..request(1)
    };
    assert_eq!(
        run(&f, ForgeKind::Gitea, &dir, &named("Winter")).await,
        Edited::Refused {
            refusal: Refusal::NotVersion
        }
    );
    assert_eq!(
        run(&f, ForgeKind::Gitea, &dir, &named("V1.6.0")).await,
        Edited::Refused {
            refusal: Refusal::Taken {
                title: "v1.6.0".into()
            }
        }
    );
    // A fourth number (a fix of a release) fits SemVer: no warning.
    let fix = named("v1.5.5.1");
    assert!(matches!(
        run(&f, ForgeKind::Gitea, &dir, &fix).await,
        Edited::Done(_)
    ));
    assert_eq!(*f.edits.lock().unwrap(), vec!["1: title=v1.5.5.1"]);
}

#[tokio::test]
async fn a_change_of_the_next_release_is_confirmed_first() {
    let dir = state("next");
    let f = forge(vec![
        release(1, "v1.5.5", Some("2026-11-11")),
        release(2, "v1.6.0", Some("2026-12-15")),
    ]);
    // Moving the next release behind the other one makes v1.6.0 the next.
    let later = Request {
        due: DueChange::Set {
            date: "2027-01-10".into(),
        },
        ..request(1)
    };
    assert_eq!(
        run(&f, ForgeKind::GitHub, &dir, &later).await,
        Edited::Confirm {
            warnings: vec![Warning::NextChanges {
                before: Some("v1.5.5".into()),
                after: Some("v1.6.0".into()),
                tie: false,
            }]
        }
    );
    assert!(f.edits.lock().unwrap().is_empty());
    let Edited::Done(saved) = run(
        &f,
        ForgeKind::GitHub,
        &dir,
        &Request {
            confirmed: true,
            ..later
        },
    )
    .await
    else {
        panic!("saved")
    };
    assert_eq!(saved.next.as_deref(), Some("v1.6.0"));
}

#[tokio::test]
async fn due_dates_clear_only_where_the_forge_can() {
    let dir = state("clear");
    let clear = Request {
        due: DueChange::Clear,
        ..request(1)
    };
    let f = forge(vec![release(1, "v1.5.5", Some("2026-11-11"))]);
    assert_eq!(
        run(&f, ForgeKind::Gitea, &dir, &clear).await,
        Edited::Refused {
            refusal: Refusal::ClearDue
        }
    );
    let Edited::Done(saved) = run(&f, ForgeKind::GitLab, &dir, &clear).await else {
        panic!("saved")
    };
    assert_eq!(saved.due, None);
    let bad = Request {
        due: DueChange::Set {
            date: "11.11.2026".into(),
        },
        ..request(1)
    };
    assert_eq!(
        run(&f, ForgeKind::GitLab, &dir, &bad).await,
        Edited::Refused {
            refusal: Refusal::BadDate
        }
    );
}

#[tokio::test]
async fn group_milestones_and_unknown_ones_are_refused() {
    let dir = state("group");
    let f = forge(vec![Milestone {
        group_id: Some(9),
        ..release(1, "v2.0", None)
    }]);
    let r = Request {
        description: Some("x".into()),
        ..request(1)
    };
    assert_eq!(
        run(&f, ForgeKind::GitLab, &dir, &r).await,
        Edited::Refused {
            refusal: Refusal::GroupMilestone
        }
    );
    assert_eq!(
        run(&f, ForgeKind::GitLab, &dir, &request(7)).await,
        Edited::Refused {
            refusal: Refusal::NotFound
        }
    );
    let view = view(&f, ForgeKind::GitLab, &dir, "acc", "o/r", 1)
        .await
        .unwrap()
        .unwrap();
    assert!(view.group);
    assert!(view.can_clear_due);
}

#[tokio::test]
async fn reopening_a_closed_release_works_and_is_seen() {
    let dir = state("reopen");
    let f = forge(vec![Milestone {
        open: false,
        ..release(1, "v1.5.5", None)
    }]);
    let r = Request {
        open: Some(true),
        trigger: Trigger::Reopen,
        ..request(1)
    };
    // The undo of a close: it becomes the next release again without asking.
    let Edited::Done(saved) = run(&f, ForgeKind::Gitea, &dir, &r).await else {
        panic!("saved")
    };
    assert_eq!(saved.next.as_deref(), Some("v1.5.5"));
    assert!(saved.open);
    assert_eq!(*f.edits.lock().unwrap(), vec!["1: reopen"]);
}

#[tokio::test]
async fn reopening_an_older_release_warns_when_it_becomes_the_next() {
    let dir = state("reopen-closed");
    let f = forge(vec![
        Milestone {
            open: false,
            ..release(1, "v1.4.0", None)
        },
        release(2, "v1.5.0", None),
    ]);
    let r = Request {
        open: Some(true),
        trigger: Trigger::ReopenClosed,
        ..request(1)
    };
    assert_eq!(
        run(&f, ForgeKind::Gitea, &dir, &r).await,
        Edited::Confirm {
            warnings: vec![Warning::NextChanges {
                before: Some("v1.5.0".into()),
                after: Some("v1.4.0".into()),
                tie: false,
            }]
        }
    );
    assert!(f.edits.lock().unwrap().is_empty());
    let Edited::Done(saved) = run(
        &f,
        ForgeKind::Gitea,
        &dir,
        &Request {
            confirmed: true,
            ..r
        },
    )
    .await
    else {
        panic!("saved")
    };
    assert!(saved.open);
    assert_eq!(saved.next.as_deref(), Some("v1.4.0"));
}

#[tokio::test]
async fn a_version_whose_tag_exists_warns_first() {
    let dir = state("tag");
    let mut f = forge(vec![release(1, "v1.5.5", None)]);
    f.tags = Some(vec![("v1.6.0".into(), "0123456789abcdef".into())]);
    let r = Request {
        title: Some("v1.6.0".into()),
        ..request(1)
    };
    assert_eq!(
        run(&f, ForgeKind::GitHub, &dir, &r).await,
        Edited::Confirm {
            warnings: vec![Warning::TagExists {
                tag: "v1.6.0".into(),
                commit: "0123456".into(),
            }]
        }
    );
    assert!(f.edits.lock().unwrap().is_empty());
    let sure = Request {
        confirmed: true,
        ..r
    };
    assert!(matches!(
        run(&f, ForgeKind::GitHub, &dir, &sure).await,
        Edited::Done(_)
    ));
    // A free version, or tags that cannot be read, save at once.
    let free = Request {
        title: Some("v1.6.1".into()),
        ..request(1)
    };
    assert!(matches!(
        run(&f, ForgeKind::GitHub, &dir, &free).await,
        Edited::Done(_)
    ));
    f.tags = None;
    let unread = Request {
        title: Some("v1.6.0".into()),
        ..request(1)
    };
    assert!(matches!(
        run(&f, ForgeKind::GitHub, &dir, &unread).await,
        Edited::Done(_)
    ));
}

#[test]
fn dates_are_checked() {
    assert!(valid_date("2026-12-01"));
    assert!(!valid_date("2026-13-01"));
    assert!(!valid_date("2026-1-01"));
    assert!(!valid_date(""));
}
