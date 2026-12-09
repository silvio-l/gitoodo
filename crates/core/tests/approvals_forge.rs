//! Repository approval policy on mocked forges (#2135): verifies `approvals::read`,
//! `approvals::propose`, `approvals::check::evaluate` and the forge adapter methods
//! (`pull_facts`, `pull_review_approvals`, `team_members`) across Forgejo/Gitea, GitHub and GitLab
//! without any host-specific shortcuts.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::collections::HashSet;
use std::time::Duration;

use base64::Engine as _;
use gitoodo_core::approvals::check::{GateAction, Request, evaluate};
use gitoodo_core::approvals::{FILE_PATH, Found, NOTE_MARKER, STATUS_CONTEXT, propose, read};
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::github::GithubAdapter;
use gitoodo_core::forge::gitlab::GitLabAdapter;
use gitoodo_core::forge::{ForgeAdapter as _, RetryPolicy};
use gitoodo_core::forge_language::Locale;
use gitoodo_core::model::{Comment, Repo};
use gitoodo_core::question::{BlockKind, parse_questions};
use serde_json::{Value, json};
use time::OffsetDateTime;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, Request as WireRequest, ResponseTemplate};

const FAST: RetryPolicy = RetryPolicy {
    max_retries: 0,
    base_delay: Duration::from_millis(1),
    max_delay: Duration::from_millis(1),
};

fn repo(full: &str, id: u64) -> Repo {
    let (owner, _) = full.split_once('/').unwrap();
    Repo {
        full_name: full.into(),
        owner: owner.into(),
        size_kb: None,
        forge_id: id,
        html_url: format!("http://internal/{full}"),
    }
}

fn b64(text: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(text.as_bytes())
}

fn comment_json(id: u64) -> Value {
    json!({
        "id": id,
        "user": {"login": "bot"},
        "body": "x",
        "created_at": "2026-11-25T10:00:00Z",
        "html_url": format!("http://internal/c/{id}")
    })
}

async fn bodies(server: &MockServer, verb: &str, at: &str) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|r: &WireRequest| r.method.as_str() == verb && r.url.path() == at)
        .map(|r| serde_json::from_slice(&r.body).unwrap())
        .collect()
}

fn trusted(names: &[&str]) -> HashSet<String> {
    names.iter().map(|n| n.to_ascii_lowercase()).collect()
}

const DOCS_AND_PROTECTED_POLICY: &str = "\
mode: enforce
rules:
  - purpose: Doku ohne Freigabe nach Review
    paths: [\"manual/**\", \"*.md\"]
    seats: 0
    gitoodo: merges
    override:
      - if: review != pass
        seats: 1
";

/// Forgejo/Gitea: `read` reads strictly from the repository's default branch; a docs PR with
/// `seats: 0` and passed review gets `Proceed { pin_head }`, a green `gitoodo/approvals` check
/// and one explanation note.
#[tokio::test]
async fn forgejo_docs_pr_auto_merges_after_review_and_reads_default_branch() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/user"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"login":"bot","username":"bot"})),
        )
        .mount(&server)
        .await;
    let encoded_policy = b64(DOCS_AND_PROTECTED_POLICY);
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "default_branch": "dev"
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(
            "/api/v1/repos/acme/app/contents/.gitoodo/approvals.yml",
        ))
        .and(query_param("ref", "dev"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "type": "file",
            "sha": "policysha1",
            "content": encoded_policy,
            "encoding": "base64"
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls/12"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "head": {"sha": "head111"},
            "base": {"ref": "dev"},
            "user": {"login": "worker"}
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls/12/commits"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"author": {"login": "worker"}}
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls/12/files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"filename": "manual/guide.md", "status": "modified", "additions": 4, "deletions": 1}
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls/12.diff"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            "diff --git a/manual/guide.md b/manual/guide.md\n@@ -1 +1 @@\n-old\n+new\n",
        ))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls/12/reviews"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/issues/12/comments"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/issues/12/comments"))
        .respond_with(ResponseTemplate::new(201).set_body_json(comment_json(501)))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/statuses/head111"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
        .mount(&server)
        .await;

    let forge = GiteaAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST);
    let repo = repo("acme/app", 1);
    let found = read(&forge, &repo, None)
        .await
        .unwrap()
        .expect("policy read from dev");
    assert_eq!(found.branch, "dev");
    assert_eq!(found.path, FILE_PATH);

    let state = tempfile::tempdir().unwrap();
    let t = trusted(&["alice", "worker"]);
    let action = evaluate(
        &forge,
        &Request {
            key: "acc/acme/app#12",
            repo: &repo,
            pull: 12,
            issue: 10,
            policy_file: Some(&found),
            review: Some(true),
            review_pending: false,
            human_to: "alice",
            locale: Locale::De,
            state_dir: state.path(),
            trusted: &t,
            issue_comments: &[],
            pull_facts: None,
            forge_approvals: None,
        },
        1_000,
    )
    .await
    .unwrap();
    assert_eq!(
        action,
        GateAction::Proceed {
            pin_head: Some("head111".into())
        }
    );

    let statuses = bodies(&server, "POST", "/api/v1/repos/acme/app/statuses/head111").await;
    assert_eq!(statuses.len(), 1);
    assert_eq!(statuses[0]["context"], STATUS_CONTEXT);
    assert_eq!(statuses[0]["state"], "success");
    assert_eq!(statuses[0]["target_url"], "http://internal/c/501");

    let notes = bodies(&server, "POST", "/api/v1/repos/acme/app/issues/12/comments").await;
    assert_eq!(notes.len(), 1);
    let body = notes[0]["body"].as_str().unwrap();
    assert!(body.contains(NOTE_MARKER));
    assert!(body.contains("automatisch") || body.contains("mergen"));
    assert!(body.contains("<!-- gitoodo:auto -->"));
}

async fn mount_forgejo_protected_pr(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls/15"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "head": {"sha": "head222"},
            "base": {"ref": "dev"},
            "user": {"login": "worker"}
        })))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls/15/commits"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls/15/files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"filename": "AGENTS.md", "status": "modified", "additions": 3, "deletions": 0},
            {"filename": ".gitoodo/approvals.yml", "status": "modified", "additions": 2, "deletions": 0}
        ])))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls/15.diff"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string("diff --git a/AGENTS.md b/AGENTS.md\n@@ -1 +1 @@\n+rule\n"),
        )
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/contents/.gitoodo/approvals.yml"))
        .and(query_param("ref", "head222"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "type": "file",
            "sha": "newsha",
            "content": b64("mode: observe\nrules:\n  - purpose: Docs\n    paths: [manual/]\n    seats: 0\n"),
            "encoding": "base64"
        })))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls/15/reviews"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/issues/15/comments"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/issues/15/comments"))
        .respond_with(ResponseTemplate::new(201).set_body_json(comment_json(601)))
        .mount(server)
        .await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/issues/comments/601"))
        .respond_with(ResponseTemplate::new(200).set_body_json(comment_json(601)))
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/statuses/head222"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
        .mount(server)
        .await;
}

/// Forgejo/Gitea: a PR touching a protected file asks via `kind="approval"` (with diff summary
/// and review result), waits until answered in "Fragen an mich", and proceeds once answered;
/// a broken `.gitoodo/approvals.yml` inside the PR blocks with line errors.
#[tokio::test]
async fn forgejo_protected_file_waits_for_approval_question_and_validates_pr_policy() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/user"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"login":"bot","username":"bot"})),
        )
        .mount(&server)
        .await;
    mount_forgejo_protected_pr(&server).await;

    let forge = GiteaAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST);
    let repo = repo("acme/app", 1);
    let found = Found {
        branch: "dev".into(),
        path: FILE_PATH.into(),
        text: DOCS_AND_PROTECTED_POLICY.into(),
        sha: Some("old".into()),
    };
    let state = tempfile::tempdir().unwrap();
    let t = trusted(&["alice", "worker"]);

    let first = evaluate(
        &forge,
        &Request {
            key: "acc/acme/app#15",
            repo: &repo,
            pull: 15,
            issue: 20,
            policy_file: Some(&found),
            review: Some(true),
            review_pending: false,
            human_to: "alice",
            locale: Locale::De,
            state_dir: state.path(),
            trusted: &t,
            issue_comments: &[],
            pull_facts: None,
            forge_approvals: None,
        },
        1_000,
    )
    .await
    .unwrap();
    let GateAction::Wait { ask: Some(ask) } = first else {
        panic!("expected Wait with approval question, got {first:?}");
    };
    let blocks = parse_questions(&ask.body);
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].kind, BlockKind::Approval);
    assert_eq!(blocks[0].id, ask.id);
    assert!(ask.body.contains("AGENTS.md"), "{}", ask.body);
    assert!(ask.body.contains("KI-Prüfung: bestanden"), "{}", ask.body);

    // Human approves in "Fragen an mich" -> next evaluation proceeds!
    let comments = vec![
        Comment {
            id: 1,
            author: "bot".into(),
            body: ask.body.clone(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        },
        Comment {
            id: 2,
            author: "alice".into(),
            body: format!("<!-- gitoodo:answer v2 id=\"{}\" -->\n1 yes", ask.id),
            created_at: OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        },
    ];
    let mut own_note = comment_json(601);
    own_note["body"] = bodies(&server, "POST", "/api/v1/repos/acme/app/issues/15/comments").await
        [0]["body"]
        .clone();
    let mut quoted_note = own_note.clone();
    quoted_note["id"] = json!(602);
    quoted_note["user"]["login"] = json!("alice");
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/issues/15/comments"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([own_note, quoted_note])))
        .with_priority(1)
        .mount(&server)
        .await;
    let second = evaluate(
        &forge,
        &Request {
            key: "acc/acme/app#15",
            repo: &repo,
            pull: 15,
            issue: 20,
            policy_file: Some(&found),
            review: Some(true),
            review_pending: false,
            human_to: "alice",
            locale: Locale::De,
            state_dir: state.path(),
            trusted: &t,
            issue_comments: &comments,
            pull_facts: None,
            forge_approvals: None,
        },
        1_030,
    )
    .await
    .unwrap();
    assert_eq!(
        second,
        GateAction::Proceed {
            pin_head: Some("head222".into())
        }
    );
    // Note was edited in place instead of posting a duplicate comment.
    assert_eq!(
        bodies(
            &server,
            "PATCH",
            "/api/v1/repos/acme/app/issues/comments/601"
        )
        .await
        .len(),
        1
    );
}

#[tokio::test]
async fn broken_observe_policy_blocks_a_broken_replacement() {
    let server = MockServer::start().await;
    mount_forgejo_protected_pr(&server).await;
    let broken = "mode: observe\nrules: invalid\n";
    Mock::given(method("GET"))
        .and(path(
            "/api/v1/repos/acme/app/contents/.gitoodo/approvals.yml",
        ))
        .and(query_param("ref", "head222"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "type": "file", "sha": "newsha", "content": b64(broken), "encoding": "base64"
        })))
        .with_priority(1)
        .mount(&server)
        .await;
    let forge = GiteaAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST);
    let state = tempfile::tempdir().unwrap();
    let action = evaluate(
        &forge,
        &Request {
            key: "acc/acme/app#15",
            repo: &repo("acme/app", 1),
            pull: 15,
            issue: 20,
            policy_file: Some(&Found {
                branch: "dev".into(),
                path: FILE_PATH.into(),
                text: broken.into(),
                sha: None,
            }),
            review: None,
            review_pending: false,
            human_to: "alice",
            locale: Locale::De,
            state_dir: state.path(),
            trusted: &HashSet::new(),
            issue_comments: &[],
            pull_facts: None,
            forge_approvals: None,
        },
        1000,
    )
    .await
    .unwrap();
    assert!(matches!(action, GateAction::Block { .. }));
    let statuses = bodies(&server, "POST", "/api/v1/repos/acme/app/statuses/head222").await;
    assert_eq!(statuses[0]["state"], "failure");
}

/// GitHub: `pull_facts`, `pull_review_approvals`, `team_members` and `exclude_authors` work end
/// to end against the GitHub API shape (per-file patches + team membership).
#[tokio::test]
async fn github_team_approval_and_exclude_authors() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/user"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"login":"bot","username":"bot"})),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/acme/app/pulls/8"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "head": {"sha": "ghsha1"},
            "base": {"ref": "main"},
            "user": {"login": "alice"}
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/acme/app/pulls/8/commits"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"author": {"login": "alice"}}
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/acme/app/git/trees/ghsha1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "tree": [{"path": "src/billing/invoice.rs", "mode": "100644"}]
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/acme/app/pulls/8/files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "filename": "src/billing/invoice.rs",
                "status": "modified",
                "additions": 10,
                "deletions": 2,
                "patch": "@@ -1,2 +1,10 @@\n-old\n+new\n"
            }
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/acme/app/pulls/8/reviews"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"id": 1, "user": {"login": "alice"}, "state": "APPROVED", "commit_id": "ghsha1"},
            {"id": 2, "user": {"login": "bob"}, "state": "APPROVED", "commit_id": "ghsha1"}
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/orgs/acme/teams/finance/members"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"login": "alice"},
            {"login": "bob"},
            {"login": "carol"}
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/acme/app/issues/8/comments"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v3/repos/acme/app/issues/8/comments"))
        .respond_with(ResponseTemplate::new(201).set_body_json(comment_json(701)))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v3/repos/acme/app/statuses/ghsha1"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
        .mount(&server)
        .await;

    let forge = GithubAdapter::new(&server.uri(), "tok").unwrap();
    let repo = repo("acme/app", 0);
    let found = Found {
        branch: "main".into(),
        path: FILE_PATH.into(),
        text: "mode: enforce\nrules:\n  - purpose: Billing\n    paths: [src/billing/**]\n    seats: 2\n    from: [\"@acme/finance\"]\n    exclude_authors: true\n".into(),
        sha: Some("s".into()),
    };
    let state = tempfile::tempdir().unwrap();
    let t = trusted(&["alice", "bob", "carol"]);
    // alice is author (excluded); bob approved before Gitoodo first saw this diff, so the forge
    // cannot tell which diff he saw -> the seats from @acme/finance stay open.
    let action = evaluate(
        &forge,
        &Request {
            key: "gh/acme/app#8",
            repo: &repo,
            pull: 8,
            issue: 3,
            policy_file: Some(&found),
            review: Some(true),
            review_pending: false,
            human_to: "carol",
            locale: Locale::En,
            state_dir: state.path(),
            trusted: &t,
            issue_comments: &[],
            pull_facts: None,
            forge_approvals: None,
        },
        1_000,
    )
    .await
    .unwrap();
    assert!(
        matches!(action, GateAction::Wait { ask: Some(_) }),
        "{action:?}"
    );

    let status = &bodies(&server, "POST", "/api/v3/repos/acme/app/statuses/ghsha1").await[0];
    assert_eq!(status["state"], "pending");
    assert!(
        status["description"]
            .as_str()
            .unwrap()
            .contains("@acme/finance"),
        "{status:?}"
    );
}

/// Observe mode allows the merge even when the forge gives no commit for the approval.
#[tokio::test]
async fn gitlab_diffs_unpinned_approvals_and_observe_mode() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v4/user"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v4/projects/9/merge_requests/4"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "diff_refs": {"head_sha": "glsha1"},
            "target_branch": "main",
            "author": {"username": "worker"}
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v4/projects/9/merge_requests/4/commits"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v4/projects/9/merge_requests/4/diffs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {
                "new_path": "src/core.rs",
                "old_path": "src/core.rs",
                "new_file": false,
                "deleted_file": false,
                "renamed_file": false,
                "diff": "@@ -1,1 +1,3 @@\n-a\n+b\n+c\n+d\n"
            }
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v4/projects/9/merge_requests/4/approvals"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "approved_by": [{"user": {"id": 11, "username": "bob"}}]
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v4/projects/9/merge_requests/4/notes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v4/projects/9/merge_requests/4/notes"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "id": 99,
            "author": {"username": "bot"},
            "body": "x",
            "created_at": "2026-11-25T10:00:00Z"
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v4/projects/9/statuses/glsha1"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
        .mount(&server)
        .await;

    let forge = GitLabAdapter::new(&server.uri(), "tok").unwrap();
    let repo = repo("grp/app", 9);
    let found = Found {
        branch: "main".into(),
        path: FILE_PATH.into(),
        text: "mode: observe\nrules:\n  - purpose: Core\n    paths: [src/]\n    seats: 2\n".into(),
        sha: Some("s".into()),
    };
    let state = tempfile::tempdir().unwrap();
    let t = trusted(&["bob", "worker"]);
    let action = evaluate(
        &forge,
        &Request {
            key: "gl/grp/app#4",
            repo: &repo,
            pull: 4,
            issue: 2,
            policy_file: Some(&found),
            review: Some(true),
            review_pending: false,
            human_to: "bob",
            locale: Locale::En,
            state_dir: state.path(),
            trusted: &t,
            issue_comments: &[],
            pull_facts: None,
            forge_approvals: None,
        },
        1_000,
    )
    .await
    .unwrap();
    // Observe mode allows the merge with unfilled seats.
    assert_eq!(action, GateAction::Proceed { pin_head: None });
    let status = &bodies(&server, "POST", "/api/v4/projects/9/statuses/glsha1").await[0];
    assert_eq!(status["state"], "success");
    assert_eq!(status["name"], STATUS_CONTEXT);
    assert!(
        status["description"]
            .as_str()
            .unwrap()
            .starts_with("Observe: "),
        "{status:?}"
    );
}

/// `propose` refuses invalid policy text before making any forge call.
#[tokio::test]
async fn propose_rejects_broken_policy_before_touching_forge() {
    let server = MockServer::start().await;
    let forge = GiteaAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST);
    let repo = repo("acme/app", 1);
    let err = propose(&forge, &repo, None, "mode: bogus\n", false, 100, Locale::De)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("line 1"), "{err}");
    assert!(server.received_requests().await.unwrap().is_empty());
}

/// `propose` refuses `mode: enforce` with a gap left (here: no `default`, so unnamed files merge
/// without approval) until the person confirmed it, and never writes to the forge before (#2372).
#[tokio::test]
async fn propose_refuses_enforcing_gaps_without_confirmation() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/user"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"id": 1, "login": "bot"})))
        .mount(&server)
        .await;
    let forge = GiteaAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST);
    let repo = repo("acme/app", 1);
    let text = "mode: enforce\nrules:\n  - purpose: Code\n    paths: [src/]\n";
    let err = propose(&forge, &repo, None, text, false, 100, Locale::De)
        .await
        .unwrap_err();
    assert!(
        err.to_string()
            .contains(gitoodo_core::approvals::GAPS_UNCONFIRMED),
        "{err}"
    );
    let writes = server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|r| r.method.as_str() != "GET")
        .count();
    assert_eq!(writes, 0);
    // Observing with the same gap needs no confirmation (it reaches the forge's settings read).
    let observe = text.replace("enforce", "observe");
    let err = propose(&forge, &repo, None, &observe, false, 100, Locale::De)
        .await
        .unwrap_err();
    assert!(
        !err.to_string()
            .contains(gitoodo_core::approvals::GAPS_UNCONFIRMED),
        "{err}"
    );
}

/// GitLab merge requests carry commit authors only as name and email: Gitoodo resolves them to
/// usernames (no-reply address, user search by email, display name) for `exclude_authors`.
#[tokio::test]
async fn gitlab_pull_facts_reads_commit_authors() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v4/projects/9/merge_requests/5"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "diff_refs": {"head_sha": "glsha5"},
            "target_branch": "main",
            "author": {"username": "worker"}
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v4/projects/9/merge_requests/5/commits"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"author_name": "Bob B", "author_email": "7-bob@users.noreply.gitlab.example"},
            {"author_name": "Carol C", "author_email": "carol@example.com"},
            {"author_name": "Dave D", "author_email": "dave@private.example"}
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v4/users"))
        .and(query_param("search", "carol@example.com"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"username": "carol", "public_email": "Carol@example.com"},
            {"username": "carolyn", "public_email": "carolyn@example.com"}
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v4/users"))
        .and(query_param("search", "dave@private.example"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v4/users"))
        .and(query_param("search", "Dave D"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"username": "dave", "name": "Dave D"},
            {"username": "daved", "name": "Dave Doe"}
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v4/projects/9/merge_requests/5/diffs"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    let forge = GitLabAdapter::new(&server.uri(), "tok").unwrap();
    let facts = forge.pull_facts(&repo("grp/app", 9), 5).await.unwrap();
    assert_eq!(facts.authors, ["worker", "bob", "carol", "dave"]);
}

/// Unreadable commits or an unreadable diff stop `pull_facts`: no open `exclude_authors`, no
/// substitute fingerprint that would expire the approvals of an unchanged head.
#[tokio::test]
async fn forgejo_pull_facts_fails_on_unreadable_commits_or_diff() {
    for broken in ["commits", "diff"] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/acme/app/pulls/12"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "head": {"sha": "head111"},
                "base": {"ref": "main"},
                "user": {"login": "worker"}
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/acme/app/pulls/12/commits"))
            .respond_with(if broken == "commits" {
                ResponseTemplate::new(500)
            } else {
                ResponseTemplate::new(200).set_body_json(json!([]))
            })
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/acme/app/pulls/12/files"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"filename": "manual/a.md", "status": "modified", "additions": 1, "deletions": 0}
            ])))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/acme/app/pulls/12.diff"))
            .respond_with(if broken == "diff" {
                ResponseTemplate::new(500)
            } else {
                ResponseTemplate::new(200)
                    .set_body_string("diff --git a/manual/a.md b/manual/a.md\n")
            })
            .mount(&server)
            .await;
        let forge = GiteaAdapter::new(&server.uri(), "tok")
            .unwrap()
            .with_retry(FAST);
        assert!(
            forge.pull_facts(&repo("acme/app", 1), 12).await.is_err(),
            "{broken}"
        );
    }
}

/// #2593: Forgejo answers `null`, not `[]`, for the files of a pull request whose head is already
/// in its base. The facts must read as "no files", so the dispatcher gets past the approval step
/// to the merge, which closes such an empty pull request (#1880) instead of holding it for ever.
#[tokio::test]
async fn forgejo_pull_facts_of_an_empty_pull_request_have_no_files() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls/12"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "head": {"sha": "head111"},
            "base": {"ref": "main"},
            "user": {"login": "worker"}
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls/12/commits"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls/12/files"))
        .respond_with(ResponseTemplate::new(200).set_body_string("null"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls/12.diff"))
        .respond_with(ResponseTemplate::new(200).set_body_string(""))
        .mount(&server)
        .await;
    let forge = GiteaAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST);
    let facts = forge.pull_facts(&repo("acme/app", 1), 12).await.unwrap();
    assert!(facts.files.is_empty());
    assert_eq!(facts.head_sha, "head111");
}
