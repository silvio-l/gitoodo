//! What one classifier poll costs at the forge, per repository: a mock Gitea with active repos in
//! a steady state (catalog labels in place, nothing to write), polled twice. The first poll is
//! the start of the service; the second one is every poll after it.

use super::*;
use serde_json::{Value, json};
use wiremock::matchers::{method, path, path_regex, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const REPOS: usize = 4;
const STAMP: &str = "2026-11-01T10:00:00Z";

fn label(id: u64, name: &str, color: &str, description: &str) -> Value {
    json!({"id": id, "name": name, "color": format!("#{color}"), "description": description})
}

fn issue(number: u64, labels: &[&str], comments: u32, author: &str) -> Value {
    json!({
        "number": number,
        "title": format!("issue {number}"),
        "body": "## Goal\nDo it.\n\n## Acceptance\n- works",
        "labels": labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>(),
        "assignees": [],
        "user": {"login": author},
        "comments": comments,
        "state": "open",
        "created_at": STAMP,
        "updated_at": STAMP,
        "html_url": format!("http://forge/o/r/issues/{number}"),
        "pull_request": null,
    })
}

fn comment(id: u64, author: &str, body: &str) -> Value {
    json!({"id": id, "user": {"login": author}, "body": body, "created_at": STAMP,
        "html_url": "http://forge/c"})
}

async fn get(server: &MockServer, route: &str, body: Value) {
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server)
        .await;
}

/// A Gitea with [`REPOS`] active repositories, each with a ready issue, a question waiting for
/// the human, an issue in review with its pull request, and every catalog label.
async fn steady_forge() -> MockServer {
    let server = MockServer::start().await;
    let repos: Vec<Value> = (0..REPOS)
        .map(|i| {
            json!({"full_name": format!("o/r{i}"), "id": i + 1,
                "html_url": format!("http://forge/o/r{i}"), "owner": {"login": "o"}})
        })
        .collect();
    get(&server, "/api/v1/user/repos", json!(repos)).await;
    get(
        &server,
        "/api/v1/user",
        json!({"login": "me", "full_name": null, "avatar_url": null}),
    )
    .await;
    let catalog = gitoodo_core::orchestration::config::Config::default()
        .profile
        .catalog();
    let labels: Vec<Value> = catalog
        .iter()
        .zip(1..)
        .map(|(spec, id)| label(id, &spec.name, &spec.color, &spec.description))
        .collect();
    for i in 0..REPOS {
        let base = format!("/api/v1/repos/o/r{i}");
        let issues = json!([
            issue(1, &["ready", "gitoodo"], 2, "alice"),
            issue(2, &["needs-human", "gitoodo"], 1, "alice"),
            issue(3, &["in-review", "gitoodo"], 1, "alice"),
        ]);
        Mock::given(method("GET"))
            .and(path(format!("{base}/issues")))
            .and(query_param("type", "pulls"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .with_priority(1)
            .mount(&server)
            .await;
        // Forgejo counts the issues of every listing (`X-Total-Count`); here the whole one.
        Mock::given(method("GET"))
            .and(path(format!("{base}/issues")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(issues)
                    .insert_header("x-total-count", "3"),
            )
            .mount(&server)
            .await;
        get(
            &server,
            &format!("{base}/issues/1/comments"),
            json!([
                comment(11, "alice", "Some context."),
                comment(12, "bob", "Agreed.")
            ]),
        )
        .await;
        get(
            &server,
            &format!("{base}/issues/2/comments"),
            json!([comment(21, "alice", "Which database should it use?")]),
        )
        .await;
        get(
            &server,
            &format!("{base}/issues/3/comments"),
            json!([comment(31, "alice", "Looks good.")]),
        )
        .await;
        get(
            &server,
            &format!("{base}/milestones"),
            json!([{"id": 1, "title": "v1.0", "state": "open", "due_on": null}]),
        )
        .await;
        get(&server, &format!("{base}/tags"), json!([])).await;
        get(&server, &format!("{base}/labels"), json!(labels)).await;
        get(
            &server,
            &format!("{base}/collaborators/alice/permission"),
            json!({"permission": "write"}),
        )
        .await;
        get(
            &server,
            &format!("{base}/pulls"),
            json!([{"number": 9, "title": "fix", "body": "Closes #3", "labels": [],
                "html_url": format!("http://forge/o/r{i}/pulls/9"), "mergeable": true,
                "head": {"sha": "abc"}, "updated_at": STAMP, "user": {"login": "me"}}]),
        )
        .await;
        get(
            &server,
            &format!("{base}/commits/abc/status"),
            json!({"state": "success", "total_count": 1, "statuses": [
                {"context": "ci", "status": "success"}]}),
        )
        .await;
    }
    Mock::given(path_regex("^/api/v1/orgs/"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({})))
        .mount(&server)
        .await;
    server
}

fn settings_for(server: &MockServer) -> Settings {
    let mut settings = Settings::default();
    settings.accounts.push(AccountConfig {
        id: "acc".into(),
        kind: gitoodo_core::model::ForgeKind::Gitea,
        label: "forge".into(),
        base_url: server.uri(),
        login: "me".into(),
    });
    settings
}

fn shared_in(dir: &Path) -> Shared {
    let rules: Vec<Value> = (0..REPOS)
        .map(|i| json!({"account_id": "acc", "full_name": format!("o/r{i}"), "state": "active"}))
        .collect();
    std::fs::write(
        dir.join("orchestration.json"),
        serde_json::to_vec(&json!({ "repos": rules })).unwrap(),
    )
    .unwrap();
    let db_path = dir.join("d.sqlite");
    let (_tx, rx) = watch::channel(1);
    Shared {
        question_ready: Arc::default(),
        writer: Arc::default(),
        config_dir: dir.to_owned(),
        state_dir: dir.to_owned(),
        inner: Arc::new(Mutex::new(Inner {
            outbox: question_outbox::Outbox::open(dir).unwrap(),
            db: StateDb::open(&db_path).unwrap(),
            db_path,
            polled_at: None,
            errors: Vec::new(),
            not_read: 0,
            approvals_needed: Vec::new(),
            secret_backend: String::new(),
            model: ReadModel::default(),
            kept: None,
            pass: gitoodo_core::service_rpc::PassProgress::default(),
            clock: PollTimes::default(),
            left_out: Default::default(),
        })),
        polls: rx,
        wake: Arc::new(Notify::new()),
    }
}

struct Token1;

impl SecretStore for Token1 {
    fn get(&self, _: &str) -> Result<Option<Token>, SecretError> {
        Ok(Some(Token::new("t0k3n-poll-cost")))
    }
    fn set(&self, _: &str, _: &Token) -> Result<(), SecretError> {
        Ok(())
    }
    fn delete(&self, _: &str) -> Result<(), SecretError> {
        Ok(())
    }
}

/// `(reads, writes)` the forge received since `from`, and the reads by route.
async fn count(
    server: &MockServer,
    from: usize,
) -> (usize, usize, std::collections::BTreeMap<String, usize>) {
    let all = server.received_requests().await.unwrap_or_default();
    let mut by_route = std::collections::BTreeMap::new();
    let (mut reads, mut writes) = (0, 0);
    for request in &all[from..] {
        if request.method.as_str() == "GET" {
            reads += 1;
            let route = request
                .url
                .path()
                .split('/')
                .map(|s| {
                    if s.starts_with('r') && s[1..].chars().all(|c| c.is_ascii_digit()) {
                        "{repo}"
                    } else {
                        s
                    }
                })
                .collect::<Vec<_>>()
                .join("/");
            *by_route.entry(route).or_insert(0) += 1;
        } else {
            writes += 1;
        }
    }
    (reads, writes, by_route)
}

#[tokio::test]
async fn a_poll_reads_each_repo_once_and_later_polls_less() {
    let server = steady_forge().await;
    let dir = tempfile::tempdir().unwrap();
    let shared = shared_in(dir.path());
    let settings = settings_for(&server);
    poll_with(&settings, &shared, &Token1, String::new()).await;
    assert!(
        lock(&shared.inner).errors.is_empty(),
        "{:?}",
        lock(&shared.inner).errors
    );
    let (first, first_writes, first_routes) = count(&server, 0).await;
    let seen = server.received_requests().await.unwrap_or_default().len();
    poll_with(&settings, &shared, &Token1, String::new()).await;
    let (second, second_writes, second_routes) = count(&server, seen).await;
    assert_eq!((first_writes, second_writes), (0, 0), "steady state");
    // Before the read cache: 17.2 reads per repo in every poll (the issue listing three times,
    // the question's comments three times, pull requests and their status twice, `/user` per
    // repo). Now each read once per poll, and unchanged issues keep their comments. The author's
    // permission is one more read per repo since the audit wrapper passes it on (#337). The
    // forge's own dependencies are one read per open issue, reused while it is unchanged.
    // The issue listing costs a count and the issues changed since the last read in every poll
    // after the first, whatever the repository's size; before #1456 one request per 50 issues.
    // The comments edited since the last poll are one more read per repository (f60d3a042): it
    // lets kept comments last two hours instead of rereading every issue's every ten minutes.
    // The tags of a repository with an open release are one more read, then kept for ten
    // minutes (#2990).
    assert!(first <= REPOS * 17, "first poll: {first_routes:#?}");
    assert!(second <= REPOS * 10, "later poll: {second_routes:#?}");
    assert!(
        second_routes.keys().all(|r| !r.ends_with("/tags")),
        "kept tags are not read again: {second_routes:#?}"
    );
    let whole: Vec<String> = server.received_requests().await.unwrap_or_default()[seen..]
        .iter()
        .filter(|r| r.url.path().ends_with("/issues"))
        .filter_map(|r| r.url.query().map(str::to_owned))
        .filter(|q| {
            !["since=", "limit=1", "type=pulls"]
                .iter()
                .any(|k| q.contains(k))
        })
        .collect();
    assert!(
        whole.is_empty(),
        "no whole listing in a later poll: {whole:?}"
    );
    assert!(
        // The repository's listing of edited comments is one read; no issue's own comments.
        second_routes
            .keys()
            .all(|r| !r.ends_with("/comments") || r.ends_with("/issues/comments")),
        "unchanged issues are not read again: {second_routes:#?}"
    );
    let model = &lock(&shared.inner).model;
    assert_eq!(model.repos.len(), REPOS);
    assert!(model.repos.iter().all(|r| r.issues.len() == 3), "{model:?}");
}
