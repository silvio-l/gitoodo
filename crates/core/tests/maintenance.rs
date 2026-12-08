//! Repository maintenance contracts for all supported forge families.

#![expect(clippy::unwrap_used, reason = "test helpers use fixture data")]

use gitoodo_core::forge::{adapter_for, maintenance::LabelSpec};
use gitoodo_core::model::{ForgeKind, Repo};
use serde_json::{Value, json};
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn repo() -> Repo {
    Repo {
        full_name: "owner/repo".into(),
        owner: "owner".into(),
        size_kb: None,
        forge_id: 7,
        html_url: String::new(),
    }
}

fn issue(kind: ForgeKind, number: u64) -> Value {
    let mut raw = json!({
        "number": number, "iid": number, "title": "Task", "body": "Details", "description": "Details",
        "state": "closed", "labels": [], "assignees": [], "comments": 0, "user_notes_count": 0,
        "updated_at": "2026-11-10T12:00:00Z", "created_at": "2026-10-01T12:00:00Z",
        "html_url": "http://forge/owner/repo/issues/1", "web_url": "http://forge/owner/repo/issues/1",
        "milestone": {"id": 19, "number": 3, "title": "v1.2"}
    });
    if kind == ForgeKind::GitLab {
        raw["state"] = json!("opened");
    }
    raw
}

/// Closing a milestone (#477): GitLab uses a state event, the others a state patch.
async fn close_contract(kind: ForgeKind) {
    let server = MockServer::start().await;
    let (prefix, milestone, close_method, close_body) = match kind {
        ForgeKind::Gitea => (
            "/api/v1/repos/owner/repo",
            19,
            "PATCH",
            json!({"state": "closed"}),
        ),
        ForgeKind::GitHub => (
            "/api/v3/repos/owner/repo",
            3,
            "PATCH",
            json!({"state": "closed"}),
        ),
        ForgeKind::GitLab => (
            "/api/v4/projects/7",
            19,
            "PUT",
            json!({"state_event": "close"}),
        ),
    };
    let adapter = adapter_for(kind, &server.uri(), "fixture-token").unwrap();
    Mock::given(method(close_method))
        .and(path(format!("{prefix}/milestones/{milestone}")))
        .and(body_json(close_body))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    adapter.close_milestone(&repo(), milestone).await.unwrap();
}

async fn contract(kind: ForgeKind) {
    let server = MockServer::start().await;
    let (prefix, size, milestone) = match kind {
        ForgeKind::Gitea => ("/api/v1/repos/owner/repo", "limit", 19),
        ForgeKind::GitHub => ("/api/v3/repos/owner/repo", "per_page", 3),
        ForgeKind::GitLab => ("/api/v4/projects/7", "per_page", 19),
    };
    let adapter = adapter_for(kind, &server.uri(), "fixture-token").unwrap();
    let first = Mock::given(method("GET"))
        .and(path(format!("{prefix}/issues")))
        .and(query_param("state", "all"))
        .and(query_param("page", "1"))
        .and(query_param(size, "50"));
    // Explicit next page proves history is not silently truncated at the first page.
    first
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("Link", "<http://unused/?page=2>; rel=\"next\"")
                .set_body_json(vec![issue(kind, 1)]),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{prefix}/issues")))
        .and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(vec![issue(kind, 2)]))
        .expect(1)
        .mount(&server)
        .await;
    let items = adapter.managed_issues(&repo()).await.unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].milestone, Some(milestone));
    assert_eq!(items[0].milestone_title.as_deref(), Some("v1.2"));
    assert!(items[0].created_at < items[0].issue.updated_at);
    assert_eq!(items[0].issue.open, kind == ForgeKind::GitLab);

    let milestone_query = Mock::given(method("GET")).and(path(format!("{prefix}/milestones")));
    let milestone_query = if kind == ForgeKind::GitLab {
        milestone_query
            .and(query_param("include_ancestors", "true"))
            .and(|request: &wiremock::Request| {
                !request.url.query_pairs().any(|(key, _)| key == "state")
            })
    } else {
        milestone_query.and(query_param("state", "all"))
    };
    milestone_query.respond_with(ResponseTemplate::new(200).set_body_json(json!([
        {"id": 19, "number": 3, "title": "Next", "state": if kind == ForgeKind::GitLab { "active" } else { "open" },
         "due_on": "2026-12-01T00:00:00Z", "due_date": "2026-12-01"},
        {"id": 20, "number": 4, "title": "Old", "state": "closed"}
    ]))).mount(&server).await;
    let milestones = adapter.milestones(&repo()).await.unwrap();
    assert_eq!(milestones[0].id, milestone);
    assert!(milestones[0].open);
    assert!(!milestones[1].open);
    assert_eq!(milestones[0].due.as_deref(), Some("2026-12-01"));
    assert_eq!(milestones[1].due, None);
    close_contract(kind).await;
    let label_query = Mock::given(method("GET")).and(path(format!("{prefix}/labels")));
    let label_query = if kind == ForgeKind::GitLab {
        label_query.and(query_param("include_ancestor_groups", "false"))
    } else {
        label_query
    };
    label_query
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!([{"id": 12, "name": "status:neu", "color": "#abcdef", "description": null}]),
        ))
        .mount(&server)
        .await;
    let labels = adapter.repo_labels(&repo()).await.unwrap();
    assert_eq!(labels[0].spec.color, "abcdef");
    assert_eq!(labels[0].spec.description, "");
    let desired = LabelSpec {
        name: "status:neu".into(),
        color: "123abc".into(),
        description: "New task".into(),
    };
    let color = if kind == ForgeKind::GitHub {
        "123abc"
    } else {
        "#123abc"
    };
    Mock::given(method("POST"))
        .and(path(format!("{prefix}/labels")))
        .and(body_json(
            json!({"name": "status:neu", "color": color, "description": "New task"}),
        ))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    adapter
        .put_repo_label(&repo(), None, &desired)
        .await
        .unwrap();
    let key = if kind == ForgeKind::GitHub {
        "status:neu"
    } else {
        "12"
    };
    let update = if kind == ForgeKind::GitLab {
        "PUT"
    } else {
        "PATCH"
    };
    let name_key = if kind == ForgeKind::Gitea {
        "name"
    } else {
        "new_name"
    };
    Mock::given(method(update))
        .and(path(format!("{prefix}/labels/{key}")))
        .and(body_json(
            json!({name_key: "status:neu", "color": color, "description": "New task"}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    adapter
        .put_repo_label(&repo(), Some(&labels[0]), &desired)
        .await
        .unwrap();
    Mock::given(method("DELETE"))
        .and(path(format!("{prefix}/labels/{key}")))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    adapter
        .delete_repo_label(&repo(), &labels[0])
        .await
        .unwrap();
    for value in [Some(milestone), None] {
        let body = match kind {
            ForgeKind::Gitea => json!({"milestone": value.unwrap_or(0)}),
            ForgeKind::GitHub => json!({"milestone": value}),
            ForgeKind::GitLab => json!({"milestone_id": value.unwrap_or(0)}),
        };
        Mock::given(method(update))
            .and(path(format!("{prefix}/issues/1")))
            .and(body_json(body))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(&server)
            .await;
        adapter.set_milestone(&repo(), 1, value).await.unwrap();
    }
}

#[tokio::test]
async fn gitea_maintenance_contract() {
    contract(ForgeKind::Gitea).await;
}
#[tokio::test]
async fn github_maintenance_contract() {
    contract(ForgeKind::GitHub).await;
}
#[tokio::test]
async fn gitlab_maintenance_contract() {
    contract(ForgeKind::GitLab).await;
}

/// Label usage (#386): issues and pulls in every state, counted from a one-item page.
async fn usage_contract(kind: ForgeKind) {
    let server = MockServer::start().await;
    let (prefix, size) = match kind {
        ForgeKind::Gitea => ("/api/v1/repos/owner/repo", "limit"),
        ForgeKind::GitHub => ("/api/v3/repos/owner/repo", "per_page"),
        ForgeKind::GitLab => ("/api/v4/projects/7", "per_page"),
    };
    let adapter = adapter_for(kind, &server.uri(), "fixture-token").unwrap();
    let one = |resource: &str| {
        Mock::given(method("GET"))
            .and(path(format!("{prefix}/{resource}")))
            .and(query_param("labels", "old label"))
            .and(query_param("state", "all"))
            .and(query_param(size, "1"))
    };
    let counted = match kind {
        ForgeKind::Gitea => ResponseTemplate::new(200)
            .insert_header("X-Total-Count", "4")
            .set_body_json(vec![issue(kind, 1)]),
        ForgeKind::GitLab => ResponseTemplate::new(200)
            .insert_header("X-Total", "4")
            .set_body_json(vec![issue(kind, 1)]),
        ForgeKind::GitHub => ResponseTemplate::new(200)
            .insert_header(
                "Link",
                "<http://forge/x?labels=old+label&per_page=1&page=2>; rel=\"next\", \
                 <http://forge/x?labels=old+label&per_page=1&page=4>; rel=\"last\"",
            )
            .set_body_json(vec![issue(kind, 1)]),
    };
    // Gitea lists pulls with issues unless filtered by type; the filter must stay off.
    one("issues")
        .and(|request: &wiremock::Request| !request.url.query_pairs().any(|(key, _)| key == "type"))
        .respond_with(counted)
        .expect(1)
        .mount(&server)
        .await;
    let expected = if kind == ForgeKind::GitLab {
        // Merge requests have their own listing; without a total header it is paged.
        one("merge_requests")
            .and(query_param("scope", "all"))
            .respond_with(ResponseTemplate::new(200).set_body_json(vec![issue(kind, 1)]))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("{prefix}/merge_requests")))
            .and(query_param(size, "50"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(vec![issue(kind, 1), issue(kind, 2)]),
            )
            .expect(1)
            .mount(&server)
            .await;
        6
    } else {
        4
    };
    assert_eq!(
        adapter.label_usage(&repo(), "old label").await.unwrap(),
        expected
    );
}

#[tokio::test]
async fn gitea_label_usage_contract() {
    usage_contract(ForgeKind::Gitea).await;
}
#[tokio::test]
async fn github_label_usage_contract() {
    usage_contract(ForgeKind::GitHub).await;
}
#[tokio::test]
async fn gitlab_label_usage_contract() {
    usage_contract(ForgeKind::GitLab).await;
}

#[tokio::test]
async fn github_label_usage_without_link_header_counts_the_single_page() {
    let server = MockServer::start().await;
    let adapter = adapter_for(ForgeKind::GitHub, &server.uri(), "fixture-token").unwrap();
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/owner/repo/issues"))
        .and(query_param("labels", "rare"))
        .respond_with(ResponseTemplate::new(200).set_body_json(Vec::<Value>::new()))
        .expect(1)
        .mount(&server)
        .await;
    assert_eq!(adapter.label_usage(&repo(), "rare").await.unwrap(), 0);
}

/// Two legacy names of one catalog label (#591): the first is renamed, the second is reported as
/// `exists` and left alone, since Forgejo and Gitea would accept a second label of that name.
#[tokio::test]
async fn migration_renames_one_of_two_legacy_names_of_a_catalog_label() {
    use gitoodo_core::orchestration::activation::{EXISTS, migrate_labels};
    use gitoodo_core::orchestration::config::Profile;
    let server = MockServer::start().await;
    let prefix = "/api/v1/repos/owner/repo";
    Mock::given(method("GET"))
        .and(path(format!("{prefix}/labels")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"id": 1, "name": "an:mensch", "color": "#d93f0b", "description": ""},
            {"id": 2, "name": "ready-for-human", "color": "#d93f0b", "description": ""}
        ])))
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path(format!("{prefix}/labels/1")))
        .and(body_json(
            json!({"name": "needs-human", "color": "#d93f0b", "description": ""}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path(format!("{prefix}/labels/2")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(0)
        .mount(&server)
        .await;
    let adapter = adapter_for(ForgeKind::Gitea, &server.uri(), "fixture-token").unwrap();
    let done = migrate_labels(adapter.as_ref(), &repo(), &Profile::default(), true)
        .await
        .unwrap();
    let outcome: Vec<_> = done
        .iter()
        .map(|r| (r.existing.as_str(), r.catalog.as_str(), r.error.as_deref()))
        .collect();
    assert_eq!(
        outcome,
        [
            ("an:mensch", "needs-human", None),
            ("ready-for-human", "needs-human", Some(EXISTS)),
        ]
    );
}
