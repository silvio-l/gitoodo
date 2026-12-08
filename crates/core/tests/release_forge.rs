//! Release management on every forge (#1140): milestones with description, due date and state,
//! the issues of a milestone, tags and forge releases, idempotence, refusals and the audit log,
//! against mock Forgejo/Gitea, GitHub and GitLab servers.

#![expect(clippy::unwrap_used, reason = "test helpers use fixture data")]

use gitoodo_core::forge::audit::AuditedAdapter;
use gitoodo_core::forge::maintenance::{GROUP_MILESTONE, Milestone};
use gitoodo_core::forge::release::{
    self, MilestoneEdit, MilestoneSpec, NewRelease, NewTag, ReleaseError, ReleaseState, TagOutcome,
};
use gitoodo_core::forge::rights::{Right, check_release};
use gitoodo_core::forge::{ForgeAdapter, ForgeError, adapter_for};
use gitoodo_core::model::{ForgeKind, Repo};
use serde_json::{Value, json};
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const TOKEN: &str = "fixture-token-4711";
const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER: &str = "fedcba9876543210fedcba9876543210fedcba98";
const KINDS: [ForgeKind; 3] = [ForgeKind::Gitea, ForgeKind::GitHub, ForgeKind::GitLab];

fn repo() -> Repo {
    Repo {
        full_name: "owner/repo".into(),
        owner: "owner".into(),
        size_kb: None,
        forge_id: 7,
        html_url: String::new(),
    }
}

fn prefix(kind: ForgeKind) -> &'static str {
    match kind {
        ForgeKind::Gitea => "/api/v1/repos/owner/repo",
        ForgeKind::GitHub => "/api/v3/repos/owner/repo",
        ForgeKind::GitLab => "/api/v4/projects/7",
    }
}

async fn setup(kind: ForgeKind) -> (MockServer, Box<dyn ForgeAdapter>) {
    let server = MockServer::start().await;
    let adapter = adapter_for(kind, &server.uri(), TOKEN).unwrap();
    (server, adapter)
}

fn ok(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

/// A milestone as forge `kind` sends it; GitHub's identifier is `number`.
fn milestone_json(kind: ForgeKind, id: u64, title: &str, open: bool, due: Option<&str>) -> Value {
    match kind {
        ForgeKind::GitLab => json!({
            "id": id, "iid": 1, "title": title, "description": "Notes",
            "state": if open { "active" } else { "closed" },
            "due_date": due, "project_id": 7
        }),
        _ => json!({
            "id": if kind == ForgeKind::GitHub { id + 1000 } else { id }, "number": id, "title": title, "description": "Notes",
            "state": if open { "open" } else { "closed" },
            "due_on": due.map(|d| format!("{d}T12:00:00Z"))
        }),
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

// ---------------------------------------------------------------------------------------------
// Milestones
// ---------------------------------------------------------------------------------------------

/// Two pages: the second page is not lost, and description, due date and state are read.
async fn milestones_are_read_with_details_over_pages(kind: ForgeKind) {
    let (server, adapter) = setup(kind).await;
    let size = if kind == ForgeKind::Gitea {
        "limit"
    } else {
        "per_page"
    };
    let first = ok(json!([milestone_json(
        kind,
        3,
        "v1.2.0",
        true,
        Some("2026-12-01")
    )]));
    let first = if kind == ForgeKind::GitLab {
        first.insert_header("x-next-page", "2")
    } else {
        first.insert_header("Link", "<http://unused/?page=2>; rel=\"next\"")
    };
    Mock::given(method("GET"))
        .and(path(format!("{}/milestones", prefix(kind))))
        .and(query_param("page", "1"))
        .and(query_param(size, "50"))
        .respond_with(first)
        .expect(2)
        .mount(&server)
        .await;
    let mut sprint = milestone_json(kind, 4, "Sprint 12", false, None);
    if kind == ForgeKind::GitLab {
        sprint["group_id"] = json!(55);
        sprint["project_id"] = Value::Null;
    }
    let second = ok(json!([sprint]));
    let second = if kind == ForgeKind::GitLab {
        second.insert_header("x-next-page", "")
    } else {
        second
    };
    Mock::given(method("GET"))
        .and(path(format!("{}/milestones", prefix(kind))))
        .and(query_param("page", "2"))
        .respond_with(second)
        .expect(2)
        .mount(&server)
        .await;
    let all = adapter.milestones(&repo()).await.unwrap();
    assert_eq!(all.len(), 2, "{kind:?}");
    assert_eq!(all[0].id, 3);
    assert_eq!(all[0].due.as_deref(), Some("2026-12-01"));
    assert_eq!(all[0].description, "Notes");
    assert!(all[0].open && !all[1].open);
    assert_eq!(
        all[1].group_id,
        (kind == ForgeKind::GitLab).then_some(55),
        "{kind:?}"
    );
    // Only the version milestone is a release.
    let releases = release::release_milestones(adapter.as_ref(), kind, &repo())
        .await
        .unwrap();
    assert_eq!(
        releases
            .iter()
            .map(|(m, v)| (m.id, v.as_str()))
            .collect::<Vec<_>>(),
        [(3, "1.2.0")]
    );
}

async fn milestones_are_created_and_edited(kind: ForgeKind) {
    let (server, adapter) = setup(kind).await;
    let due = if kind == ForgeKind::GitLab {
        json!({"due_date": "2026-12-01"})
    } else {
        json!({"due_on": "2026-12-01T12:00:00Z"})
    };
    let mut create = json!({"title": "v1.3.0", "description": "Winter"});
    create
        .as_object_mut()
        .unwrap()
        .extend(due.as_object().unwrap().clone());
    Mock::given(method("POST"))
        .and(path(format!("{}/milestones", prefix(kind))))
        .and(body_json(create))
        .respond_with(ResponseTemplate::new(201).set_body_json(milestone_json(
            kind,
            9,
            "v1.3.0",
            true,
            Some("2026-12-01"),
        )))
        .expect(1)
        .mount(&server)
        .await;
    let spec = MilestoneSpec {
        title: "v1.3.0".into(),
        description: "Winter".into(),
        due: Some("2026-12-01".into()),
    };
    let created = release::create_milestone(adapter.as_ref(), kind, &repo(), &spec)
        .await
        .unwrap();
    assert_eq!((created.id, created.open), (9, true), "{kind:?}");
    assert_eq!(created.due.as_deref(), Some("2026-12-01"));

    let (edit_method, rename, close, reopen) = match kind {
        ForgeKind::GitLab => (
            "PUT",
            json!({"title": "v1.3.1", "description": "Fixes"}),
            json!({"state_event": "close"}),
            json!({"state_event": "activate"}),
        ),
        _ => (
            "PATCH",
            json!({"title": "v1.3.1", "description": "Fixes"}),
            json!({"state": "closed"}),
            json!({"state": "open"}),
        ),
    };
    let at = format!("{}/milestones/9", prefix(kind));
    for (body, open) in [(rename, true), (close, false), (reopen, true)] {
        Mock::given(method(edit_method))
            .and(path(at.clone()))
            .and(body_json(body))
            .respond_with(ok(milestone_json(kind, 9, "v1.3.1", open, None)))
            .expect(1)
            .mount(&server)
            .await;
    }
    let edit = |title: Option<&str>, open: Option<bool>| MilestoneEdit {
        title: title.map(Into::into),
        description: title.map(|_| "Fixes".into()),
        open,
        ..MilestoneEdit::default()
    };
    let m = milestone(9, "v1.3.0");
    let renamed = release::edit_milestone(
        adapter.as_ref(),
        kind,
        &repo(),
        &m,
        &edit(Some("v1.3.1"), None),
    )
    .await
    .unwrap();
    assert_eq!(renamed.title, "v1.3.1");
    let closed = release::edit_milestone(
        adapter.as_ref(),
        kind,
        &repo(),
        &m,
        &edit(None, Some(false)),
    )
    .await
    .unwrap();
    assert!(!closed.open);
    let reopened =
        release::edit_milestone(adapter.as_ref(), kind, &repo(), &m, &edit(None, Some(true)))
            .await
            .unwrap();
    assert!(reopened.open);
    // Nothing to change sends nothing.
    let same = adapter
        .edit_milestone(&repo(), &m, &MilestoneEdit::default())
        .await
        .unwrap();
    assert_eq!(same, m);
    // A bad date is refused before the forge is asked.
    let bad = MilestoneSpec {
        due: Some("01.12.2026".into()),
        ..spec
    };
    let err = release::create_milestone(adapter.as_ref(), kind, &repo(), &bad)
        .await
        .unwrap_err();
    assert_eq!(err.category(), "invalid", "{err}");
}

async fn milestone_issues_are_filtered(kind: ForgeKind) {
    let (server, adapter) = setup(kind).await;
    let (key, value) = match kind {
        ForgeKind::Gitea => ("milestones", "v1.2.0"),
        ForgeKind::GitHub => ("milestone", "3"),
        ForgeKind::GitLab => ("milestone", "v1.2.0"),
    };
    let issue = json!({
        "number": 5, "iid": 5, "title": "Task", "body": "", "description": "",
        "state": "open", "labels": [], "assignees": [], "comments": 0, "user_notes_count": 0,
        "updated_at": "2026-11-10T12:00:00Z", "created_at": "2026-10-01T12:00:00Z",
        "html_url": "http://forge/owner/repo/issues/5", "web_url": "http://forge/owner/repo/issues/5",
        "milestone": {"id": 3, "number": 3, "title": "v1.2.0"}
    });
    Mock::given(method("GET"))
        .and(path(format!("{}/issues", prefix(kind))))
        .and(query_param(key, value))
        .and(query_param("state", "all"))
        .respond_with(ok(json!([issue])))
        .expect(1)
        .mount(&server)
        .await;
    let items = adapter
        .milestone_issues(&repo(), &milestone(3, "v1.2.0"))
        .await
        .unwrap();
    assert_eq!(items.len(), 1, "{kind:?}");
    assert_eq!(items[0].issue.number, 5);
    assert_eq!(items[0].milestone_title.as_deref(), Some("v1.2.0"));
}

/// A due date moves on every forge and goes away where the forge allows it (#1499).
#[tokio::test]
async fn due_dates_move_and_clear_where_the_forge_can() {
    for kind in KINDS {
        let (server, adapter) = setup(kind).await;
        let edit_method = if kind == ForgeKind::GitLab {
            "PUT"
        } else {
            "PATCH"
        };
        let at = format!("{}/milestones/9", prefix(kind));
        let (moved, cleared) = if kind == ForgeKind::GitLab {
            (json!({"due_date": "2026-12-01"}), json!({"due_date": null}))
        } else {
            (
                json!({"due_on": "2026-12-01T12:00:00Z"}),
                json!({"due_on": null}),
            )
        };
        Mock::given(method(edit_method))
            .and(path(at.clone()))
            .and(body_json(moved))
            .respond_with(ok(milestone_json(
                kind,
                9,
                "v1.3.0",
                true,
                Some("2026-12-01"),
            )))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method(edit_method))
            .and(path(at))
            .and(body_json(cleared))
            .respond_with(ok(milestone_json(kind, 9, "v1.3.0", true, None)))
            .expect(u64::from(release::can_clear_due(kind)))
            .mount(&server)
            .await;
        let m = milestone(9, "v1.3.0");
        let edit = MilestoneEdit {
            due: Some("2026-12-01".into()),
            ..MilestoneEdit::default()
        };
        let dated = release::edit_milestone(adapter.as_ref(), kind, &repo(), &m, &edit)
            .await
            .unwrap();
        assert_eq!(dated.due.as_deref(), Some("2026-12-01"), "{kind:?}");
        let clear = MilestoneEdit {
            clear_due: true,
            ..MilestoneEdit::default()
        };
        assert_eq!(clear.summary(), "due=none");
        let result = release::edit_milestone(adapter.as_ref(), kind, &repo(), &m, &clear).await;
        if release::can_clear_due(kind) {
            assert_eq!(result.unwrap().due, None, "{kind:?}");
        } else {
            assert!(
                result.is_err(),
                "{kind:?}: Forgejo/Gitea cannot clear a due date"
            );
        }
    }
}

#[tokio::test]
async fn milestones_work_on_every_forge() {
    for kind in KINDS {
        milestones_are_read_with_details_over_pages(kind).await;
        milestones_are_created_and_edited(kind).await;
        milestone_issues_are_filtered(kind).await;
    }
}

#[tokio::test]
async fn issues_are_assigned_and_unassigned_on_every_forge() {
    for kind in KINDS {
        let (server, adapter) = setup(kind).await;
        let (verb, assign, unassign) = match kind {
            ForgeKind::Gitea => ("PATCH", json!({"milestone": 3}), json!({"milestone": 0})),
            ForgeKind::GitHub => ("PATCH", json!({"milestone": 3}), json!({"milestone": null})),
            ForgeKind::GitLab => (
                "PUT",
                json!({"milestone_id": 3}),
                json!({"milestone_id": 0}),
            ),
        };
        for body in [assign, unassign] {
            Mock::given(method(verb))
                .and(path(format!("{}/issues/5", prefix(kind))))
                .and(body_json(body))
                .respond_with(ok(json!({})))
                .expect(1)
                .mount(&server)
                .await;
        }
        adapter.set_milestone(&repo(), 5, Some(3)).await.unwrap();
        adapter.set_milestone(&repo(), 5, None).await.unwrap();
    }
}

/// A GitLab group milestone can be read and assigned, but not edited or closed through the
/// project: the refusal says what to do, and an edit sends nothing.
#[tokio::test]
async fn gitlab_group_milestones_are_refused_with_a_clear_message() {
    let (server, adapter) = setup(ForgeKind::GitLab).await;
    Mock::given(method("PUT"))
        .and(path("/api/v4/projects/7/milestones/40"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({"message": "404 Not found"})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v4/projects/7/milestones"))
        .respond_with(ok(json!([
            {"id": 40, "title": "v2.0", "state": "active", "group_id": 55}
        ])))
        .mount(&server)
        .await;
    let group = Milestone {
        group_id: Some(55),
        ..milestone(40, "v2.0")
    };
    let close = MilestoneEdit {
        open: Some(false),
        ..MilestoneEdit::default()
    };
    let err = release::edit_milestone(adapter.as_ref(), ForgeKind::GitLab, &repo(), &group, &close)
        .await
        .unwrap_err();
    assert!(matches!(err, ReleaseError::GroupMilestone), "{err}");
    assert!(err.to_string().contains("group's milestones"));
    let raw = adapter
        .edit_milestone(&repo(), &group, &close)
        .await
        .unwrap_err();
    assert!(matches!(&raw, ForgeError::Rejected { message, .. } if message == GROUP_MILESTONE));
    // The older close by id (hygiene) finds out after the 404 and says the same.
    let err = adapter.close_milestone(&repo(), 40).await.unwrap_err();
    assert!(
        matches!(&err, ForgeError::Rejected { message, .. } if message == GROUP_MILESTONE),
        "{err}"
    );
    // Assigning an issue to it works through the project.
    Mock::given(method("PUT"))
        .and(path("/api/v4/projects/7/issues/5"))
        .and(body_json(json!({"milestone_id": 40})))
        .respond_with(ok(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    adapter.set_milestone(&repo(), 5, Some(40)).await.unwrap();
}

// ---------------------------------------------------------------------------------------------
// Tags
// ---------------------------------------------------------------------------------------------

/// Mounts the read of tag `v1.2.0` on `commit` (or a 404 with `None`).
async fn mount_tag(server: &MockServer, kind: ForgeKind, commit: Option<&str>) {
    let (at, body) = match kind {
        ForgeKind::Gitea => (
            "tags/v1.2.0",
            json!({"name": "v1.2.0", "id": "aaaa", "commit": {"sha": commit}}),
        ),
        ForgeKind::GitLab => (
            "repository/tags/v1.2.0",
            json!({"name": "v1.2.0", "target": "aaaa", "commit": {"id": commit}}),
        ),
        ForgeKind::GitHub => (
            "git/ref/tags/v1.2.0",
            json!({"ref": "refs/tags/v1.2.0", "object": {"sha": commit, "type": "commit"}}),
        ),
    };
    let reply = match commit {
        Some(_) => ok(body),
        None => ResponseTemplate::new(404).set_body_json(json!({"message": "Not Found"})),
    };
    Mock::given(method("GET"))
        .and(path(format!("{}/{at}", prefix(kind))))
        .respond_with(reply)
        .mount(server)
        .await;
}

fn new_tag() -> NewTag {
    NewTag {
        name: "v1.2.0".into(),
        commit: SHA.into(),
        message: Some("Release 1.2.0".into()),
    }
}

/// Request shape of an annotated tag; GitHub needs a tag object and a ref.
async fn mount_tag_create(server: &MockServer, kind: ForgeKind, status: u16) {
    match kind {
        ForgeKind::Gitea => {
            Mock::given(method("POST"))
                .and(path(format!("{}/tags", prefix(kind))))
                .and(body_json(
                    json!({"tag_name": "v1.2.0", "target": SHA, "message": "Release 1.2.0"}),
                ))
                .respond_with(ResponseTemplate::new(status).set_body_json(
                    json!({"name": "v1.2.0", "commit": {"sha": SHA}, "message": "tag exists"}),
                ))
                .expect(1)
                .mount(server)
                .await;
        }
        ForgeKind::GitLab => {
            Mock::given(method("POST"))
                .and(path(format!("{}/repository/tags", prefix(kind))))
                .and(body_json(json!({"tag_name": "v1.2.0", "ref": SHA, "message": "Release 1.2.0"})))
                .respond_with(ResponseTemplate::new(status).set_body_json(
                    json!({"name": "v1.2.0", "commit": {"id": SHA}, "message": "Tag v1.2.0 already exists"}),
                ))
                .expect(1)
                .mount(server)
                .await;
        }
        ForgeKind::GitHub => {
            Mock::given(method("POST"))
                .and(path(format!("{}/git/tags", prefix(kind))))
                .and(body_json(json!({
                    "tag": "v1.2.0", "message": "Release 1.2.0", "object": SHA, "type": "commit"
                })))
                .respond_with(
                    ResponseTemplate::new(201).set_body_json(json!({"sha": "tagobject1"})),
                )
                .expect(1)
                .mount(server)
                .await;
            Mock::given(method("POST"))
                .and(path(format!("{}/git/refs", prefix(kind))))
                .and(body_json(
                    json!({"ref": "refs/tags/v1.2.0", "sha": "tagobject1"}),
                ))
                .respond_with(ResponseTemplate::new(status).set_body_json(json!({
                    "ref": "refs/tags/v1.2.0", "object": {"sha": "tagobject1", "type": "tag"},
                    "message": "Reference already exists"
                })))
                .expect(1)
                .mount(server)
                .await;
        }
    }
}

#[tokio::test]
async fn tags_are_created_once_and_never_moved() {
    for kind in KINDS {
        // No tag yet: it is created on the commit.
        let (server, adapter) = setup(kind).await;
        mount_tag(&server, kind, None).await;
        mount_tag_create(&server, kind, 201).await;
        let outcome = release::ensure_tag(adapter.as_ref(), kind, &repo(), &new_tag())
            .await
            .unwrap();
        assert_eq!(
            outcome,
            TagOutcome::Created {
                tag: release::TagRef {
                    name: "v1.2.0".into(),
                    commit: SHA.into()
                }
            },
            "{kind:?}"
        );

        // The tag is there on the same commit: nothing is written.
        let (server, adapter) = setup(kind).await;
        mount_tag(&server, kind, Some(SHA)).await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(&server)
            .await;
        let same = NewTag {
            commit: SHA[..12].into(),
            ..new_tag()
        };
        let outcome = release::ensure_tag(adapter.as_ref(), kind, &repo(), &same)
            .await
            .unwrap();
        assert!(matches!(outcome, TagOutcome::Existing { .. }), "{kind:?}");

        // On another commit: refused, the tag stays.
        let err = release::ensure_tag(
            adapter.as_ref(),
            kind,
            &repo(),
            &NewTag {
                commit: OTHER.into(),
                ..new_tag()
            },
        )
        .await
        .unwrap_err();
        assert!(
            matches!(err, ReleaseError::TagConflict { .. }),
            "{kind:?}: {err}"
        );
        assert!(err.to_string().contains(&SHA[..7]) && err.to_string().contains(&OTHER[..7]));
    }
}

const TAG_DATE: &str = "2026-11-16T09:00:00+01:00";

/// Tag `v1.2.0` on `OTHER` from three days ago, without a release, and the forge's comparison
/// with `SHA`.
async fn mount_taken(server: &MockServer, kind: ForgeKind) {
    let p = prefix(kind);
    let get = |at: String, body: Value| {
        Mock::given(method("GET"))
            .and(path(format!("{p}/{at}")))
            .respond_with(ok(body))
    };
    let missing = |at: String| {
        Mock::given(method("GET"))
            .and(path(format!("{p}/{at}")))
            .respond_with(ResponseTemplate::new(404).set_body_json(json!({"message": "Not Found"})))
    };
    match kind {
        ForgeKind::Gitea => {
            get(
                "tags/v1.2.0".into(),
                json!({"name": "v1.2.0", "id": "aaaa",
                "commit": {"sha": OTHER, "created": TAG_DATE}}),
            )
            .mount(server)
            .await;
            get(
                format!("compare/{OTHER}...{SHA}"),
                json!({"total_commits": 350, "commits": []}),
            )
            .mount(server)
            .await;
        }
        ForgeKind::GitHub => {
            get(
                "git/ref/tags/v1.2.0".into(),
                json!({"ref": "refs/tags/v1.2.0",
                "object": {"sha": "tagobj", "type": "tag"}}),
            )
            .mount(server)
            .await;
            get(
                "git/tags/tagobj".into(),
                json!({"object": {"sha": OTHER, "type": "commit"},
                "tagger": {"date": TAG_DATE}}),
            )
            .mount(server)
            .await;
            get(
                format!("compare/{OTHER}...{SHA}"),
                json!({"ahead_by": 350, "behind_by": 0}),
            )
            .mount(server)
            .await;
        }
        ForgeKind::GitLab => {
            get(
                "repository/tags/v1.2.0".into(),
                json!({"name": "v1.2.0", "created_at": TAG_DATE,
                "commit": {"id": OTHER}}),
            )
            .mount(server)
            .await;
            Mock::given(method("GET"))
                .and(path(format!("{p}/repository/compare")))
                .and(query_param("from", OTHER))
                .and(query_param("to", SHA))
                .respond_with(ok(json!({"commits": [{}, {}, {}]})))
                .mount(server)
                .await;
        }
    }
    missing(
        by_tag_path(kind)
            .trim_start_matches(&format!("{p}/"))
            .to_owned(),
    )
    .mount(server)
    .await;
    if kind != ForgeKind::GitLab {
        get("releases".into(), json!([])).mount(server).await;
    }
}

#[tokio::test]
async fn a_taken_tag_is_described_and_moved_on_every_forge() {
    for kind in KINDS {
        let (server, adapter) = setup(kind).await;
        mount_taken(&server, kind).await;
        let check = release::check_tag(adapter.as_ref(), kind, &repo(), "v1.2.0", SHA)
            .await
            .unwrap();
        let release::TagCheck::Taken(taken) = check else {
            panic!("{kind:?}: {check:?}");
        };
        assert_eq!(taken.commit, OTHER, "{kind:?}");
        assert_eq!(taken.date.as_deref(), Some(TAG_DATE), "{kind:?}");
        let behind = if kind == ForgeKind::GitLab { 3 } else { 350 };
        assert_eq!(taken.behind, Some(behind), "{kind:?}");
        assert_eq!(taken.release, None, "{kind:?}");

        // Moving: GitHub forces the ref to a new tag object, the others delete and create.
        match kind {
            ForgeKind::GitHub => {
                Mock::given(method("POST"))
                    .and(path(format!("{}/git/tags", prefix(kind))))
                    .respond_with(
                        ResponseTemplate::new(201).set_body_json(json!({"sha": "newtag"})),
                    )
                    .expect(1)
                    .mount(&server)
                    .await;
                Mock::given(method("PATCH"))
                    .and(path(format!("{}/git/refs/tags/v1.2.0", prefix(kind))))
                    .and(body_json(json!({"sha": "newtag", "force": true})))
                    .respond_with(ok(json!({"ref": "refs/tags/v1.2.0",
                        "object": {"sha": "newtag", "type": "tag"}})))
                    .expect(1)
                    .mount(&server)
                    .await;
            }
            _ => {
                let at = if kind == ForgeKind::GitLab {
                    "repository/tags/v1.2.0"
                } else {
                    "tags/v1.2.0"
                };
                Mock::given(method("DELETE"))
                    .and(path(format!("{}/{at}", prefix(kind))))
                    .respond_with(ResponseTemplate::new(204))
                    .expect(1)
                    .mount(&server)
                    .await;
                mount_tag_create(&server, kind, 201).await;
            }
        }
        let outcome = release::replace_tag(adapter.as_ref(), kind, &repo(), &new_tag(), OTHER)
            .await
            .unwrap();
        assert!(
            matches!(&outcome, TagOutcome::Moved { from, tag } if from == OTHER && tag.commit == SHA),
            "{kind:?}: {outcome:?}"
        );
        // A tag on a third commit is left alone: someone moved it meanwhile.
        let err = release::replace_tag(adapter.as_ref(), kind, &repo(), &new_tag(), &SHA[..7])
            .await
            .unwrap_err();
        assert!(
            matches!(err, ReleaseError::TagConflict { .. }),
            "{kind:?}: {err}"
        );
    }
}

/// Created meanwhile (another run): the forge refuses, the tag is read again and compared.
#[tokio::test]
async fn a_tag_created_meanwhile_counts_as_existing() {
    for kind in KINDS {
        let (server, adapter) = setup(kind).await;
        let status = match kind {
            ForgeKind::Gitea => 409,
            ForgeKind::GitHub => 422,
            ForgeKind::GitLab => 400,
        };
        // The first read finds nothing, the second (after the refusal) finds the tag.
        let (at, body) = match kind {
            ForgeKind::Gitea => (
                "tags/v1.2.0",
                json!({"name": "v1.2.0", "commit": {"sha": SHA}}),
            ),
            ForgeKind::GitLab => (
                "repository/tags/v1.2.0",
                json!({"name": "v1.2.0", "commit": {"id": SHA}}),
            ),
            ForgeKind::GitHub => (
                "git/ref/tags/v1.2.0",
                json!({"object": {"sha": "tagobject1", "type": "tag"}}),
            ),
        };
        Mock::given(method("GET"))
            .and(path(format!("{}/{at}", prefix(kind))))
            .respond_with(ResponseTemplate::new(404))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("{}/{at}", prefix(kind))))
            .respond_with(ok(body))
            .mount(&server)
            .await;
        if kind == ForgeKind::GitHub {
            // The annotated tag is peeled to its commit.
            Mock::given(method("GET"))
                .and(path(format!("{}/git/tags/tagobject1", prefix(kind))))
                .respond_with(ok(json!({"object": {"sha": SHA, "type": "commit"}})))
                .mount(&server)
                .await;
        }
        mount_tag_create(&server, kind, status).await;
        let outcome = release::ensure_tag(adapter.as_ref(), kind, &repo(), &new_tag())
            .await
            .unwrap();
        assert!(matches!(outcome, TagOutcome::Existing { .. }), "{kind:?}");
    }
}

#[tokio::test]
async fn a_lightweight_tag_on_github_is_only_a_ref() {
    let (server, adapter) = setup(ForgeKind::GitHub).await;
    Mock::given(method("POST"))
        .and(path("/api/v3/repos/owner/repo/git/refs"))
        .and(body_json(json!({"ref": "refs/tags/build-42", "sha": SHA})))
        .respond_with(
            ResponseTemplate::new(201)
                .set_body_json(json!({"object": {"sha": SHA, "type": "commit"}})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v3/repos/owner/repo/git/tags"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    let tag = adapter
        .create_tag(
            &repo(),
            &NewTag {
                name: "build-42".into(),
                commit: SHA.into(),
                message: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(tag.commit, SHA);
}

// ---------------------------------------------------------------------------------------------
// Releases
// ---------------------------------------------------------------------------------------------

fn release_json(kind: ForgeKind, draft: bool, body: &str) -> Value {
    match kind {
        ForgeKind::GitLab => json!({
            "tag_name": "v1.2.0", "name": "1.2.0", "description": body,
            "_links": {"self": "http://forge/owner/repo/-/releases/v1.2.0"}
        }),
        _ => json!({
            "id": 77, "tag_name": "v1.2.0", "name": "1.2.0", "body": body,
            "draft": draft, "prerelease": false,
            "html_url": "http://forge/owner/repo/releases/tag/v1.2.0"
        }),
    }
}

fn new_release(draft: bool) -> NewRelease {
    NewRelease {
        tag: "v1.2.0".into(),
        target: Some(SHA.into()),
        name: "1.2.0".into(),
        body: "Notes".into(),
        draft,
        prerelease: false,
        milestone: Some("v1.2.0".into()),
    }
}

fn by_tag_path(kind: ForgeKind) -> String {
    match kind {
        ForgeKind::GitLab => format!("{}/releases/v1.2.0", prefix(kind)),
        _ => format!("{}/releases/tags/v1.2.0", prefix(kind)),
    }
}

#[tokio::test]
async fn releases_are_created_with_the_forge_s_fields() {
    for kind in KINDS {
        let (server, adapter) = setup(kind).await;
        mount_tag(&server, kind, None).await;
        Mock::given(method("GET"))
            .and(path(by_tag_path(kind)))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("{}/releases", prefix(kind))))
            .respond_with(ok(json!([])))
            .mount(&server)
            .await;
        let draft = kind != ForgeKind::GitLab;
        let body = match kind {
            ForgeKind::GitLab => json!({
                "tag_name": "v1.2.0", "name": "1.2.0", "description": "Notes",
                "ref": SHA, "milestones": ["v1.2.0"]
            }),
            _ => json!({
                "tag_name": "v1.2.0", "name": "1.2.0", "body": "Notes",
                "draft": true, "prerelease": false, "target_commitish": SHA
            }),
        };
        Mock::given(method("POST"))
            .and(path(format!("{}/releases", prefix(kind))))
            .and(body_json(body))
            .respond_with(
                ResponseTemplate::new(201).set_body_json(release_json(kind, draft, "Notes")),
            )
            .expect(1)
            .mount(&server)
            .await;
        let outcome = release::ensure_release(adapter.as_ref(), kind, &repo(), &new_release(draft))
            .await
            .unwrap();
        assert_eq!(outcome.state, ReleaseState::Created, "{kind:?}");
        assert_eq!(outcome.release.tag, "v1.2.0");
        assert_eq!(outcome.release.draft, draft);
        assert_eq!(outcome.release.body, "Notes");
        assert!(outcome.release.html_url.contains("v1.2.0"));
    }
}

#[tokio::test]
async fn gitlab_refuses_drafts_before_sending_anything() {
    let (server, adapter) = setup(ForgeKind::GitLab).await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(201))
        .expect(0)
        .mount(&server)
        .await;
    let err = release::ensure_release(
        adapter.as_ref(),
        ForgeKind::GitLab,
        &repo(),
        &new_release(true),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, ReleaseError::DraftsUnsupported), "{err}");
    assert!(err.to_string().contains("no draft releases"));
    let raw = adapter
        .create_release(&repo(), &new_release(true))
        .await
        .unwrap_err();
    assert_eq!(
        release::explain(ForgeKind::GitLab, release::Action::WriteRelease, raw).category(),
        "drafts_unsupported"
    );
}

/// A published release is never touched; a draft is reused with fresh notes and stays a draft.
#[tokio::test]
async fn existing_releases_are_reused_and_published_ones_left_alone() {
    for kind in KINDS {
        let (server, adapter) = setup(kind).await;
        mount_tag(&server, kind, Some(SHA)).await;
        Mock::given(method("GET"))
            .and(path(by_tag_path(kind)))
            .respond_with(ok(release_json(kind, false, "Old notes")))
            .mount(&server)
            .await;
        for verb in ["POST", "PATCH", "PUT"] {
            Mock::given(method(verb))
                .respond_with(ResponseTemplate::new(500))
                .expect(0)
                .mount(&server)
                .await;
        }
        let outcome = release::ensure_release(adapter.as_ref(), kind, &repo(), &new_release(false))
            .await
            .unwrap();
        assert_eq!(outcome.state, ReleaseState::ExistingPublished, "{kind:?}");
        assert_eq!(outcome.release.body, "Old notes");
        let err =
            release::update_release_notes(adapter.as_ref(), kind, &repo(), "v1.2.0", "New", false)
                .await
                .unwrap_err();
        assert!(
            matches!(err, ReleaseError::Published { .. }),
            "{kind:?}: {err}"
        );
    }
    for kind in [ForgeKind::Gitea, ForgeKind::GitHub] {
        let (server, adapter) = setup(kind).await;
        mount_tag(&server, kind, None).await;
        // GitHub (and older Forgejo/Gitea) do not find a draft by its tag; the list has it.
        Mock::given(method("GET"))
            .and(path(by_tag_path(kind)))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("{}/releases", prefix(kind))))
            .and(query_param("page", "1"))
            .respond_with(ok(json!([release_json(kind, true, "Old notes")])))
            .mount(&server)
            .await;
        Mock::given(method("PATCH"))
            .and(path(format!("{}/releases/77", prefix(kind))))
            .and(body_json(json!({"body": "Notes"})))
            .respond_with(ok(release_json(kind, true, "Notes")))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(&server)
            .await;
        let outcome = release::ensure_release(adapter.as_ref(), kind, &repo(), &new_release(true))
            .await
            .unwrap();
        assert_eq!(outcome.state, ReleaseState::ExistingDraft, "{kind:?}");
        assert!(outcome.release.draft);
        assert_eq!(outcome.release.body, "Notes");
    }
}

#[tokio::test]
async fn release_notes_and_publishing_use_each_forge_s_edit() {
    for kind in KINDS {
        let (server, adapter) = setup(kind).await;
        Mock::given(method("GET"))
            .and(path(by_tag_path(kind)))
            .respond_with(ok(release_json(kind, kind != ForgeKind::GitLab, "Old")))
            .mount(&server)
            .await;
        let (verb, at, body) = match kind {
            ForgeKind::GitLab => (
                "PUT",
                format!("{}/releases/v1.2.0", prefix(kind)),
                json!({"description": "New"}),
            ),
            _ => (
                "PATCH",
                format!("{}/releases/77", prefix(kind)),
                json!({"body": "New"}),
            ),
        };
        Mock::given(method(verb))
            .and(path(at))
            .and(body_json(body))
            .respond_with(ok(release_json(kind, kind != ForgeKind::GitLab, "New")))
            .expect(1)
            .mount(&server)
            .await;
        // GitLab releases are always published: notes need the explicit permission.
        let allow = kind == ForgeKind::GitLab;
        let updated =
            release::update_release_notes(adapter.as_ref(), kind, &repo(), "v1.2.0", "New", allow)
                .await
                .unwrap();
        assert_eq!(updated.body, "New", "{kind:?}");
    }
    for kind in [ForgeKind::Gitea, ForgeKind::GitHub] {
        let (server, adapter) = setup(kind).await;
        Mock::given(method("GET"))
            .and(path(by_tag_path(kind)))
            .respond_with(ok(release_json(kind, true, "Notes")))
            .mount(&server)
            .await;
        Mock::given(method("PATCH"))
            .and(path(format!("{}/releases/77", prefix(kind))))
            .and(body_json(json!({"draft": false})))
            .respond_with(ok(release_json(kind, false, "Notes")))
            .expect(1)
            .mount(&server)
            .await;
        let published = release::publish_release(adapter.as_ref(), kind, &repo(), "v1.2.0")
            .await
            .unwrap();
        assert!(!published.draft, "{kind:?}");
    }
}

#[tokio::test]
async fn a_release_on_a_tag_at_another_commit_is_refused() {
    for kind in KINDS {
        let (server, adapter) = setup(kind).await;
        mount_tag(&server, kind, Some(OTHER)).await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(&server)
            .await;
        let err = release::ensure_release(adapter.as_ref(), kind, &repo(), &new_release(false))
            .await
            .unwrap_err();
        assert!(
            matches!(err, ReleaseError::TagConflict { .. }),
            "{kind:?}: {err}"
        );
        // Without a commit a missing tag cannot be created.
        let (server, adapter) = setup(kind).await;
        mount_tag(&server, kind, None).await;
        let err = release::ensure_release(
            adapter.as_ref(),
            kind,
            &repo(),
            &NewRelease {
                target: None,
                ..new_release(false)
            },
        )
        .await
        .unwrap_err();
        assert_eq!(err.category(), "invalid", "{kind:?}: {err}");
        drop(server);
    }
}

// ---------------------------------------------------------------------------------------------
// Refusals, rights, audit, token
// ---------------------------------------------------------------------------------------------

/// 403, 404, 405 and 422 come back in words that name the right or the cause, never the token.
#[tokio::test]
async fn refusals_are_explained_per_forge() {
    for kind in KINDS {
        for (status, category, words) in [
            (403, "missing_right", ""),
            (404, "not_found", "not found"),
            (405, "refused", "archived"),
            (422, "refused", "Validation Failed"),
        ] {
            let (server, adapter) = setup(kind).await;
            mount_tag(&server, kind, None).await;
            Mock::given(method("POST"))
                .respond_with(
                    ResponseTemplate::new(status).set_body_json(
                        json!({"message": format!("Validation Failed for {TOKEN}")}),
                    ),
                )
                .mount(&server)
                .await;
            let err = release::ensure_tag(adapter.as_ref(), kind, &repo(), &new_tag())
                .await
                .unwrap_err();
            let text = err.to_string();
            assert_eq!(err.category(), category, "{kind:?} {status}: {text}");
            assert!(text.contains(words), "{kind:?} {status}: {text}");
            assert!(!text.contains(TOKEN), "{kind:?} {status}: {text}");
            assert!(!format!("{err:?}").contains(TOKEN), "{kind:?} {status}");
            if status == 403 {
                let right = match kind {
                    ForgeKind::GitHub => "Contents: Read and write",
                    ForgeKind::Gitea => "write:repository",
                    ForgeKind::GitLab => "Developer",
                };
                assert!(text.contains(right), "{kind:?}: {text}");
            }
        }
        // Milestones point to the issues right.
        let (server, adapter) = setup(kind).await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(403).set_body_json(json!({"message": "Forbidden"})))
            .mount(&server)
            .await;
        let spec = MilestoneSpec {
            title: "v1.4".into(),
            ..MilestoneSpec::default()
        };
        let err = release::create_milestone(adapter.as_ref(), kind, &repo(), &spec)
            .await
            .unwrap_err();
        let right = match kind {
            ForgeKind::GitHub => "Issues: Read and write",
            ForgeKind::Gitea => "write:issue",
            ForgeKind::GitLab => "api",
        };
        assert!(err.to_string().contains(right), "{kind:?}: {err}");
    }
}

#[tokio::test]
async fn every_release_write_lands_in_the_audit_log() {
    let (server, adapter) = setup(ForgeKind::Gitea).await;
    let dir = std::env::temp_dir().join(format!("gitoodo-release-audit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let audited = AuditedAdapter::new(adapter, dir.clone(), "test: release");
    mount_tag_create(&server, ForgeKind::Gitea, 201).await;
    Mock::given(method("POST"))
        .and(path(format!("{}/milestones", prefix(ForgeKind::Gitea))))
        .respond_with(ok(milestone_json(
            ForgeKind::Gitea,
            9,
            "v1.3.0",
            true,
            None,
        )))
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path(format!("{}/milestones/9", prefix(ForgeKind::Gitea))))
        .respond_with(ok(milestone_json(
            ForgeKind::Gitea,
            9,
            "v1.3.0",
            false,
            None,
        )))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{}/releases", prefix(ForgeKind::Gitea))))
        .respond_with(ok(release_json(ForgeKind::Gitea, true, "Notes")))
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path(format!("{}/releases/77", prefix(ForgeKind::Gitea))))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({"message": "no"})))
        .mount(&server)
        .await;
    audited.create_tag(&repo(), &new_tag()).await.unwrap();
    let created = audited
        .create_milestone_with(
            &repo(),
            &MilestoneSpec {
                title: "v1.3.0".into(),
                ..MilestoneSpec::default()
            },
        )
        .await
        .unwrap();
    audited
        .edit_milestone(
            &repo(),
            &created,
            &MilestoneEdit {
                open: Some(false),
                ..MilestoneEdit::default()
            },
        )
        .await
        .unwrap();
    let draft = audited
        .create_release(&repo(), &new_release(true))
        .await
        .unwrap();
    let edit = release::ReleaseEdit {
        draft: Some(false),
        ..release::ReleaseEdit::default()
    };
    assert!(audited.edit_release(&repo(), &draft, &edit).await.is_err());
    let records = gitoodo_core::forge_log::read_recent(&dir, 10);
    let mut seen: Vec<(String, Option<String>, bool)> = records
        .into_iter()
        .map(|r| (r.action, r.detail, r.ok))
        .collect();
    seen.sort();
    assert_eq!(
        seen,
        [
            ("milestone_create".into(), Some("v1.3.0".into()), true),
            ("milestone_edit".into(), Some("v1.3.0: close".into()), true),
            ("release_create".into(), Some("v1.2.0 (draft)".into()), true),
            ("release_edit".into(), Some("v1.2.0: publish".into()), false),
            ("tag_create".into(), Some(format!("v1.2.0 @ {SHA}")), true),
        ]
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// Before a release is completed: which of milestones and tags/releases the account lacks.
#[tokio::test]
async fn the_release_rights_check_names_what_is_missing() {
    for (role, expected) in [
        ("read", vec![Right::Issues, Right::Releases]),
        ("write", vec![]),
        ("admin", vec![]),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/user"))
            .respond_with(ok(json!({"login": "bot"})))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/user/repos"))
            .respond_with(ok(json!([{
                "full_name": "owner/repo", "id": 7, "html_url": "http://x/owner/repo",
                "owner": {"login": "owner"}
            }])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(
                "/api/v1/repos/owner/repo/collaborators/bot/permission",
            ))
            .respond_with(ok(json!({"permission": role})))
            .mount(&server)
            .await;
        let adapter = adapter_for(ForgeKind::Gitea, &server.uri(), TOKEN).unwrap();
        let missing = check_release(adapter.as_ref(), ForgeKind::Gitea, "owner/repo")
            .await
            .unwrap();
        assert_eq!(
            missing.iter().map(|m| m.right).collect::<Vec<_>>(),
            expected,
            "{role}"
        );
        assert!(!format!("{missing:?}").contains(TOKEN));
        if role == "read" {
            assert_eq!(missing[1].scopes, ["write:repository"]);
        }
    }
}

/// Requests carry the token only in the auth header, never in the URL or the body.
#[tokio::test]
async fn the_token_stays_in_the_auth_header() {
    for kind in KINDS {
        let (server, adapter) = setup(kind).await;
        mount_tag(&server, kind, None).await;
        mount_tag_create(&server, kind, 201).await;
        release::ensure_tag(adapter.as_ref(), kind, &repo(), &new_tag())
            .await
            .unwrap();
        let requests: Vec<Request> = server.received_requests().await.unwrap();
        assert!(!requests.is_empty());
        for request in requests {
            assert!(!request.url.as_str().contains(TOKEN), "{kind:?}");
            assert!(
                !String::from_utf8_lossy(&request.body).contains(TOKEN),
                "{kind:?}"
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Version suggestion (#1142)
// ---------------------------------------------------------------------------------------------

/// An issue of the release as forge `kind` sends it, with labels and the native issue type.
fn release_issue(kind: ForgeKind, number: u64, labels: &[&str], issue_type: Option<&str>) -> Value {
    let labels: Value = if kind == ForgeKind::GitLab {
        json!(labels)
    } else {
        labels.iter().map(|l| json!({"name": l})).collect()
    };
    let mut issue = json!({
        "number": number, "iid": number, "title": format!("Issue {number}"), "body": "",
        "description": "", "state": "closed", "labels": labels, "assignees": [], "comments": 0,
        "user_notes_count": 0, "updated_at": "2026-11-10T12:00:00Z",
        "created_at": "2026-10-01T12:00:00Z",
        "html_url": format!("http://forge/owner/repo/issues/{number}"),
        "web_url": format!("http://forge/owner/repo/issues/{number}"),
    });
    match (kind, issue_type) {
        (ForgeKind::GitHub, Some(name)) => issue["type"] = json!({"id": 9, "name": name}),
        (ForgeKind::GitHub, None) => issue["type"] = Value::Null,
        (ForgeKind::GitLab, name) => issue["issue_type"] = json!(name.unwrap_or("issue")),
        (ForgeKind::Gitea, _) => {}
    }
    issue
}

/// The suggestion reads the release's issues with their native types, the closed release
/// milestones and the tags: GitHub's `Feature` type and Forgejo's `kind/feature` label raise the
/// minor part, GitLab's `incident` the patch; the newest tag is the last release and a
/// pre-release tag is not.
async fn the_version_is_suggested_from_the_forge(kind: ForgeKind) {
    use gitoodo_core::orchestration::config::Profile;
    use gitoodo_core::orchestration::version::{self, Origin, Part, ScriptPlace, VersionConfig};
    let (server, adapter) = setup(kind).await;
    let issues = match kind {
        ForgeKind::Gitea => vec![
            release_issue(kind, 5, &["release:next", "kind/feature"], None),
            release_issue(kind, 6, &["release:next", "bug"], None),
            release_issue(kind, 7, &["feature"], None),
        ],
        ForgeKind::GitHub => vec![
            release_issue(kind, 5, &["release:next"], Some("Feature")),
            release_issue(kind, 6, &["release:next"], Some("Bug")),
            release_issue(kind, 7, &[], Some("Feature")),
        ],
        ForgeKind::GitLab => vec![
            release_issue(kind, 5, &["release:next"], Some("incident")),
            release_issue(kind, 6, &["release:next"], Some("task")),
            release_issue(kind, 7, &["feature"], None),
        ],
    };
    Mock::given(method("GET"))
        .and(path(format!("{}/issues", prefix(kind))))
        .respond_with(ok(json!(issues)))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{}/milestones", prefix(kind))))
        .respond_with(ok(json!([
            milestone_json(kind, 3, "v1.4.2", false, None),
            milestone_json(kind, 4, "Sprint 12", false, None),
        ])))
        .mount(&server)
        .await;
    let tags = if kind == ForgeKind::GitLab {
        "repository/tags"
    } else {
        "tags"
    };
    Mock::given(method("GET"))
        .and(path(format!("{}/{tags}", prefix(kind))))
        .respond_with(ok(json!([
            {"name": "v2.0.0-rc.1", "commit": {"sha": SHA, "id": SHA}},
            {"name": "v1.4.3", "commit": {"sha": SHA, "id": SHA}},
        ])))
        .expect(1)
        .mount(&server)
        .await;
    let suggestion = version::suggest_in(
        adapter.as_ref(),
        &Profile::default(),
        &VersionConfig::default(),
        &repo(),
        &ScriptPlace::Not("not here".into()),
        time::macros::date!(2026 - 11 - 19),
    )
    .await
    .unwrap();
    let last = suggestion.last.clone().unwrap();
    assert_eq!(
        (last.version.as_str(), last.origin),
        ("v1.4.3", Origin::Tag),
        "{kind:?}"
    );
    assert!(suggestion.tags_read);
    assert_eq!(suggestion.issues, 2, "{kind:?}: #7 is not in the release");
    if kind == ForgeKind::GitLab {
        assert_eq!(suggestion.version, "v1.4.4");
        assert_eq!(
            (suggestion.raise, suggestion.because.as_slice()),
            (Part::Patch, &[5][..])
        );
    } else {
        assert_eq!(suggestion.version, "v1.5.0", "{kind:?}");
        assert_eq!(
            (suggestion.raise, suggestion.because.as_slice()),
            (Part::Minor, &[5][..])
        );
        assert_eq!(suggestion.summary, "minor because of #5");
    }
}

#[tokio::test]
async fn the_version_is_suggested_on_every_forge() {
    for kind in KINDS {
        the_version_is_suggested_from_the_forge(kind).await;
    }
}

/// Tags over several pages are all read, also through the audit wrapper.
#[tokio::test]
async fn tags_are_listed_over_pages() {
    for kind in KINDS {
        let (server, adapter) = setup(kind).await;
        let tags = if kind == ForgeKind::GitLab {
            "repository/tags"
        } else {
            "tags"
        };
        let size = if kind == ForgeKind::Gitea {
            "limit"
        } else {
            "per_page"
        };
        let first = ok(json!([{"name": "v1.0.0"}]));
        let first = if kind == ForgeKind::GitLab {
            first.insert_header("x-next-page", "2")
        } else {
            first.insert_header("Link", "<http://unused/?page=2>; rel=\"next\"")
        };
        Mock::given(method("GET"))
            .and(path(format!("{}/{tags}", prefix(kind))))
            .and(query_param("page", "1"))
            .and(query_param(size, "50"))
            .respond_with(first)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("{}/{tags}", prefix(kind))))
            .and(query_param("page", "2"))
            .respond_with(ok(json!([{"name": "v1.1.0"}])))
            .mount(&server)
            .await;
        assert_eq!(
            adapter.tag_names(&repo()).await.unwrap(),
            ["v1.0.0", "v1.1.0"],
            "{kind:?}"
        );
        let dir = tempfile::tempdir().unwrap();
        let audited = AuditedAdapter::new(adapter, dir.path().to_path_buf(), "test: tags");
        assert_eq!(audited.tag_names(&repo()).await.unwrap().len(), 2);
    }
}

// ---------------------------------------------------------------------------------------------
// Assignment rules (#1143)
// ---------------------------------------------------------------------------------------------

/// A label of the repository as forge `kind` lists it.
fn label_json(kind: ForgeKind, id: u64, name: &str) -> Value {
    let color = if kind == ForgeKind::GitLab {
        "#ededed"
    } else {
        "ededed"
    };
    json!({"id": id, "name": name, "color": color, "description": ""})
}

/// An assigning rule writes the release milestone with each forge's own field, and the next
/// release without a version as the `release:next` label with each forge's own label call.
#[tokio::test]
async fn rule_assignments_are_written_on_every_forge() {
    use gitoodo_core::orchestration::assignment::{self, Place};
    use gitoodo_core::orchestration::config::Profile;
    for kind in KINDS {
        let (server, adapter) = setup(kind).await;
        let (verb, field) = match kind {
            ForgeKind::GitLab => ("PUT", json!({"milestone_id": 3})),
            _ => ("PATCH", json!({"milestone": 3})),
        };
        Mock::given(method(verb))
            .and(path(format!("{}/issues/5", prefix(kind))))
            .and(body_json(field))
            .respond_with(ok(json!({})))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("{}/labels", prefix(kind))))
            .respond_with(ok(json!([
                label_json(kind, 11, "bug"),
                label_json(kind, 12, "release:next")
            ])))
            .mount(&server)
            .await;
        let (verb, at, body) = match kind {
            ForgeKind::Gitea => ("POST", "issues/6/labels", json!({"labels": [12]})),
            ForgeKind::GitHub => (
                "POST",
                "issues/6/labels",
                json!({"labels": ["release:next"]}),
            ),
            ForgeKind::GitLab => ("PUT", "issues/6", json!({"add_labels": "release:next"})),
        };
        Mock::given(method(verb))
            .and(path(format!("{}/{at}", prefix(kind))))
            .and(body_json(body))
            .respond_with(ok(json!([])))
            .expect(1)
            .mount(&server)
            .await;
        let profile = Profile::default();
        assignment::write(
            adapter.as_ref(),
            &repo(),
            &profile,
            5,
            Place::Milestone { id: 3 },
        )
        .await
        .unwrap();
        assignment::write(adapter.as_ref(), &repo(), &profile, 6, Place::Next)
            .await
            .unwrap_or_else(|e| panic!("{kind:?}: {e}"));
    }
}

/// The rules read what each forge sends: GitHub's native `Bug` type, Forgejo's `kind/bug` and
/// GitLab's `bug` label all match the bugs template; an issue already in the next release is
/// left alone.
#[tokio::test]
async fn rules_read_every_forge_s_issues() {
    use gitoodo_core::orchestration::assignment::{self, Place, Releases, RepoMemory, Template};
    use gitoodo_core::orchestration::config::Profile;
    for kind in KINDS {
        let (server, adapter) = setup(kind).await;
        let mut issues = match kind {
            ForgeKind::Gitea => vec![
                release_issue(kind, 5, &["kind/bug"], None),
                release_issue(kind, 6, &["bug", "release:next"], None),
                release_issue(kind, 7, &["feature"], None),
            ],
            ForgeKind::GitHub => vec![
                release_issue(kind, 5, &[], Some("Bug")),
                release_issue(kind, 6, &["release:next"], Some("Bug")),
                release_issue(kind, 7, &[], Some("Feature")),
            ],
            ForgeKind::GitLab => vec![
                release_issue(kind, 5, &["bug"], None),
                release_issue(kind, 6, &["bug", "release:next"], None),
                release_issue(kind, 7, &["feature"], None),
            ],
        };
        for issue in &mut issues {
            issue["state"] = json!(if kind == ForgeKind::GitLab {
                "opened"
            } else {
                "open"
            });
        }
        Mock::given(method("GET"))
            .and(path(format!("{}/issues", prefix(kind))))
            .respond_with(ok(json!(issues)))
            .mount(&server)
            .await;
        let read = adapter.managed_issues(&repo()).await.unwrap();
        let profile = Profile::default();
        let plan = assignment::plan(
            &[Template::Bugs.rule()],
            &read,
            &Releases::new(&[]),
            &profile,
            &RepoMemory::default(),
            time::OffsetDateTime::now_utc(),
        );
        let got: Vec<(u64, Place)> = plan.planned.iter().map(|p| (p.issue, p.place)).collect();
        assert_eq!(got, [(5, Place::Next)], "{kind:?}");
    }
}

// ---------------------------------------------------------------------------------------------
// Release automations (#1145): merged pulls, branch heads, files, one commit on a new branch
// ---------------------------------------------------------------------------------------------

/// The merged pull requests of a release; closed but unmerged ones are left out.
#[tokio::test]
async fn merged_pulls_are_read_on_every_forge() {
    for kind in KINDS {
        let (server, adapter) = setup(kind).await;
        let (route, query, items) = match kind {
            ForgeKind::Gitea => (
                "issues",
                vec![
                    ("state", "closed"),
                    ("type", "pulls"),
                    ("milestones", "1.2.0"),
                ],
                json!([
                    {"number": 12, "title": "Add export", "labels": [{"name": "feature"}],
                     "html_url": "http://x/pulls/12", "pull_request": {"merged": true}},
                    {"number": 13, "title": "Dropped", "labels": [],
                     "html_url": "http://x/pulls/13", "pull_request": {"merged": false}}
                ]),
            ),
            ForgeKind::GitHub => (
                "issues",
                vec![("state", "closed"), ("milestone", "3")],
                json!([
                    {"number": 12, "title": "Add export", "labels": [{"name": "feature"}],
                     "html_url": "http://x/pull/12",
                     "pull_request": {"merged_at": "2026-11-18T10:00:00Z"}},
                    {"number": 13, "title": "Dropped", "labels": [],
                     "html_url": "http://x/pull/13", "pull_request": {"merged_at": null}},
                    {"number": 14, "title": "An issue", "labels": [], "html_url": "http://x/issues/14"}
                ]),
            ),
            ForgeKind::GitLab => (
                "merge_requests",
                vec![("state", "merged"), ("milestone", "1.2.0")],
                json!([
                    {"iid": 12, "title": "Add export", "labels": ["feature"],
                     "web_url": "http://x/-/merge_requests/12"}
                ]),
            ),
        };
        let mut mock = Mock::given(method("GET")).and(path(format!("{}/{route}", prefix(kind))));
        for (key, value) in query {
            mock = mock.and(query_param(key, value));
        }
        mock.respond_with(ok(items)).expect(1).mount(&server).await;
        let pulls = adapter
            .merged_pulls(&repo(), &milestone(3, "1.2.0"))
            .await
            .unwrap();
        assert_eq!(pulls.len(), 1, "{kind:?}: {pulls:?}");
        assert_eq!(pulls[0].number, 12);
        assert_eq!(pulls[0].title, "Add export");
        assert_eq!(pulls[0].labels, ["feature"], "{kind:?}");
        assert!(pulls[0].html_url.ends_with("12"), "{kind:?}");
    }
}

#[tokio::test]
async fn branch_heads_and_files_are_read_on_every_forge() {
    use base64::Engine as _;
    for kind in KINDS {
        let (server, adapter) = setup(kind).await;
        let (branches, files) = if kind == ForgeKind::GitLab {
            ("repository/branches", "repository/files")
        } else {
            ("branches", "contents")
        };
        let commit = if kind == ForgeKind::GitHub {
            json!({"commit": {"sha": SHA}})
        } else {
            json!({"commit": {"id": SHA}})
        };
        Mock::given(method("GET"))
            .and(path(format!("{}/{branches}/main", prefix(kind))))
            .respond_with(ok(commit))
            .mount(&server)
            .await;
        let content = base64::engine::general_purpose::STANDARD.encode("# Changelog\n");
        let body = if kind == ForgeKind::GitLab {
            json!({"content": content, "blob_id": "b1", "encoding": "base64"})
        } else {
            json!({"content": content, "sha": "b1", "encoding": "base64"})
        };
        Mock::given(method("GET"))
            .and(path(format!("{}/{files}/CHANGELOG.md", prefix(kind))))
            .and(query_param("ref", "main"))
            .respond_with(ok(body))
            .mount(&server)
            .await;
        let r = repo();
        assert_eq!(
            adapter.branch_head(&r, "main").await.unwrap().as_deref(),
            Some(SHA),
            "{kind:?}"
        );
        assert_eq!(
            adapter.branch_head(&r, "gone").await.unwrap(),
            None,
            "{kind:?}"
        );
        let file = adapter
            .file_at(&r, "CHANGELOG.md", "main")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(file.content, "# Changelog\n", "{kind:?}");
        assert_eq!(file.sha, "b1");
        assert_eq!(adapter.file_at(&r, "NEWS.md", "main").await.unwrap(), None);
        assert!(adapter.file_at(&r, "../x", "main").await.is_err());
    }
}

fn file_commit(existing: Option<&str>) -> release::FileCommit {
    release::FileCommit {
        base: "main".into(),
        base_commit: SHA.into(),
        branch: "release/1.2.0-notes".into(),
        path: "CHANGELOG.md".into(),
        content: "# Changelog\n\n## 1.2.0\n".into(),
        message: "docs: CHANGELOG.md for 1.2.0".into(),
        existing: existing.map(str::to_owned),
    }
}

/// The CHANGELOG goes as one commit on a new branch, never on the base branch.
#[tokio::test]
async fn a_file_is_committed_on_a_new_branch_on_every_forge() {
    use base64::Engine as _;
    let encoded = base64::engine::general_purpose::STANDARD.encode("# Changelog\n\n## 1.2.0\n");
    for kind in KINDS {
        let (server, adapter) = setup(kind).await;
        match kind {
            ForgeKind::Gitea => {
                Mock::given(method("PUT"))
                    .and(path(format!("{}/contents/CHANGELOG.md", prefix(kind))))
                    .and(body_json(json!({
                        "content": encoded, "message": "docs: CHANGELOG.md for 1.2.0",
                        "branch": "main", "new_branch": "release/1.2.0-notes", "sha": "b1"
                    })))
                    .respond_with(ok(json!({})))
                    .expect(1)
                    .mount(&server)
                    .await;
            }
            ForgeKind::GitHub => {
                Mock::given(method("POST"))
                    .and(path(format!("{}/git/refs", prefix(kind))))
                    .and(body_json(json!({
                        "ref": "refs/heads/release/1.2.0-notes", "sha": SHA
                    })))
                    .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
                    .expect(1)
                    .mount(&server)
                    .await;
                Mock::given(method("PUT"))
                    .and(path(format!("{}/contents/CHANGELOG.md", prefix(kind))))
                    .and(body_json(json!({
                        "content": encoded, "message": "docs: CHANGELOG.md for 1.2.0",
                        "branch": "release/1.2.0-notes", "sha": "b1"
                    })))
                    .respond_with(ok(json!({})))
                    .expect(1)
                    .mount(&server)
                    .await;
            }
            ForgeKind::GitLab => {
                Mock::given(method("POST"))
                    .and(path(format!("{}/repository/commits", prefix(kind))))
                    .and(body_json(json!({
                        "branch": "release/1.2.0-notes", "start_branch": "main",
                        "commit_message": "docs: CHANGELOG.md for 1.2.0",
                        "actions": [{"action": "update", "file_path": "CHANGELOG.md",
                                     "content": "# Changelog\n\n## 1.2.0\n"}]
                    })))
                    .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
                    .expect(1)
                    .mount(&server)
                    .await;
            }
        }
        adapter
            .commit_file(&repo(), &file_commit(Some("b1")))
            .await
            .unwrap();
        let on_base = release::FileCommit {
            branch: "main".into(),
            ..file_commit(None)
        };
        assert!(
            adapter.commit_file(&repo(), &on_base).await.is_err(),
            "{kind:?}"
        );
    }
}

#[tokio::test]
async fn a_file_commit_lands_in_the_audit_log() {
    let (server, adapter) = setup(ForgeKind::Gitea).await;
    let dir =
        std::env::temp_dir().join(format!("gitoodo-release-file-audit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let audited = AuditedAdapter::new(adapter, dir.clone(), "test: release notes");
    Mock::given(method("POST"))
        .and(path(format!(
            "{}/contents/CHANGELOG.md",
            prefix(ForgeKind::Gitea)
        )))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
        .mount(&server)
        .await;
    audited
        .commit_file(&repo(), &file_commit(None))
        .await
        .unwrap();
    let records = gitoodo_core::forge_log::read_recent(&dir, 10);
    let seen: Vec<(String, Option<String>, bool)> = records
        .into_iter()
        .map(|r| (r.action, r.detail, r.ok))
        .collect();
    assert_eq!(
        seen,
        [(
            "file_commit".into(),
            Some("CHANGELOG.md on release/1.2.0-notes".into()),
            true
        )]
    );
    let _ = std::fs::remove_dir_all(dir);
}
