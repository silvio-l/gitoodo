//! Care orders for a person's pull request (#2376) on mocked Forgejo, Gitea, GitHub and GitLab:
//! the adapters report drafts and forks, `care_order::detect` asks the authors' rights, and the
//! same labels carry the order whether a person sets them on the forge or the app writes them
//! (`care_order::label_change`, `care_order::set`). Per forge: write access, source repository,
//! label removal, repeated detection and the explicit merge choice.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::collections::BTreeMap;

use gitoodo_core::care_order::{
    self, CareOrder, Change, EndReason, MergeBy, Own, Refusal, Verdict,
};
use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::github::GithubAdapter;
use gitoodo_core::forge::gitlab::GitLabAdapter;
use gitoodo_core::model::Repo;
use gitoodo_core::orchestration::config::Profile;
use serde_json::{Value, json};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const TOKEN: &str = "s3cr3t-token-value";
/// The base repository's id on every forge; a fork lives in 99.
const REPO_ID: u64 = 7;
const FORK_ID: u64 = 99;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Forge {
    /// Forgejo before the API had `draft`: the `WIP:` title marks a draft.
    Forgejo,
    Gitea,
    GitHub,
    GitLab,
}

const FORGES: [Forge; 4] = [Forge::Forgejo, Forge::Gitea, Forge::GitHub, Forge::GitLab];

/// One open pull request as the test describes it.
#[derive(Clone)]
struct Spec {
    number: u64,
    author: &'static str,
    branch: &'static str,
    labels: Vec<&'static str>,
    draft: bool,
    fork: bool,
}

fn spec(number: u64, author: &'static str, labels: &[&'static str]) -> Spec {
    Spec {
        number,
        author,
        branch: "feature/login",
        labels: labels.to_vec(),
        draft: false,
        fork: false,
    }
}

/// The open pull requests every forge test starts from.
fn scenario() -> Vec<Spec> {
    vec![
        // The own open pull request of a writer: taken, the person merges.
        spec(1, "alice", &["gitoodo:care"]),
        Spec {
            draft: true,
            ..spec(2, "alice", &["gitoodo:care"])
        },
        Spec {
            fork: true,
            ..spec(3, "alice", &["gitoodo:care"])
        },
        // A reader's pull request: refused.
        spec(4, "bob", &["gitoodo:care"]),
        // The explicit merge choice.
        spec(5, "alice", &["gitoodo:care-merge", "bug"]),
        // No order at all.
        spec(6, "alice", &["bug"]),
        // A worker's pull request with the label.
        Spec {
            branch: "gitoodo/12-fix",
            ..spec(7, "alice", &["gitoodo:care"])
        },
    ]
}

fn repo(forge: Forge) -> Repo {
    let full = if forge == Forge::GitLab {
        "acme/team/app"
    } else {
        "acme/app"
    };
    let (owner, _) = full.rsplit_once('/').unwrap();
    Repo {
        full_name: full.into(),
        owner: owner.into(),
        size_kb: None,
        forge_id: REPO_ID,
        html_url: format!("http://internal/{full}"),
    }
}

fn adapter(forge: Forge, server: &MockServer) -> Box<dyn ForgeAdapter> {
    match forge {
        Forge::Forgejo | Forge::Gitea => Box::new(GiteaAdapter::new(&server.uri(), TOKEN).unwrap()),
        Forge::GitHub => Box::new(GithubAdapter::new(&server.uri(), TOKEN).unwrap()),
        Forge::GitLab => Box::new(GitLabAdapter::new(&server.uri(), TOKEN).unwrap()),
    }
}

/// The author named `GHOST` stands for a deleted account: each forge's placeholder for it.
const GHOST: &str = "ghost";

/// The forge's account of `author` in a pull request.
fn user(forge: Forge, author: &str) -> Value {
    match (forge, author == GHOST) {
        (Forge::Forgejo | Forge::Gitea, true) => json!({"login": "Ghost", "id": -1}),
        (Forge::Forgejo | Forge::Gitea, false) => json!({"login": author, "id": 3}),
        (Forge::GitHub, true) => json!({"login": "ghost", "id": 10137}),
        (Forge::GitHub, false) => json!({"login": author, "id": 3}),
        (Forge::GitLab, true) => json!({"username": "ghost", "name": "Ghost User"}),
        (Forge::GitLab, false) => json!({"username": author, "name": author}),
    }
}

/// The forge's payload of one pull request.
fn payload(forge: Forge, s: &Spec) -> Value {
    let head_repo = if s.fork { FORK_ID } else { REPO_ID };
    match forge {
        Forge::Forgejo | Forge::Gitea => {
            let title = if s.draft && forge == Forge::Forgejo {
                format!("WIP: PR {}", s.number)
            } else {
                format!("PR {}", s.number)
            };
            let mut v = json!({
                "number": s.number, "title": title, "body": null, "mergeable": true,
                "html_url": format!("http://internal/acme/app/pulls/{}", s.number),
                "head": {"sha": format!("sha{}", s.number), "ref": s.branch, "repo_id": head_repo},
                "base": {"ref": "main", "repo_id": REPO_ID},
                "user": user(forge, s.author),
                "labels": s.labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>(),
            });
            if forge == Forge::Gitea {
                v["draft"] = json!(s.draft);
            }
            v
        }
        Forge::GitHub => json!({
            "number": s.number, "title": format!("PR {}", s.number), "body": null,
            "draft": s.draft,
            "html_url": format!("https://ghe/acme/app/pull/{}", s.number),
            "head": {"sha": format!("sha{}", s.number), "ref": s.branch,
                     "repo": {"id": head_repo}},
            "base": {"ref": "main", "repo": {"id": REPO_ID}},
            "user": user(forge, s.author),
            "labels": s.labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>(),
        }),
        Forge::GitLab => json!({
            "iid": s.number, "title": format!("MR {}", s.number), "description": null,
            "draft": s.draft,
            "web_url": format!("http://internal/acme/team/app/-/merge_requests/{}", s.number),
            "detailed_merge_status": "mergeable",
            "source_branch": s.branch,
            "source_project_id": head_repo, "target_project_id": REPO_ID,
            "author": user(forge, s.author),
            "labels": s.labels,
        }),
    }
}

/// Mounts the open pull requests `pulls` (replacing earlier mocks) and the authors' rights:
/// alice may write, bob only read.
async fn mount(forge: Forge, server: &MockServer, pulls: &[Spec]) {
    server.reset().await;
    let list: Vec<Value> = pulls.iter().map(|s| payload(forge, s)).collect();
    match forge {
        Forge::Forgejo | Forge::Gitea => {
            Mock::given(path("/api/v1/repos/acme/app/pulls"))
                .and(query_param("state", "open"))
                .respond_with(ResponseTemplate::new(200).set_body_json(list))
                .mount(server)
                .await;
            for (login, role) in [("alice", "write"), ("bob", "read")] {
                Mock::given(path(format!(
                    "/api/v1/repos/acme/app/collaborators/{login}/permission"
                )))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({"permission": role})))
                .mount(server)
                .await;
            }
            Mock::given(method("GET"))
                .and(path("/api/v1/repos/acme/app/labels"))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                    {"id": 31, "name": "gitoodo:care"},
                    {"id": 32, "name": "gitoodo:care-merge"},
                    {"id": 33, "name": "bug"}
                ])))
                .mount(server)
                .await;
        }
        Forge::GitHub => {
            Mock::given(path("/api/v3/repos/acme/app/pulls"))
                .and(query_param("state", "open"))
                .respond_with(ResponseTemplate::new(200).set_body_json(list))
                .mount(server)
                .await;
            for s in pulls {
                Mock::given(path(format!("/api/v3/repos/acme/app/pulls/{}", s.number)))
                    .respond_with(
                        ResponseTemplate::new(200)
                            .set_body_json(json!({"mergeable": true, "mergeable_state": "clean"})),
                    )
                    .mount(server)
                    .await;
            }
            for (login, role) in [("alice", "write"), ("bob", "read")] {
                Mock::given(path(format!(
                    "/api/v3/repos/acme/app/collaborators/{login}/permission"
                )))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({"permission": role})))
                .mount(server)
                .await;
            }
        }
        Forge::GitLab => {
            Mock::given(path("/api/v4/projects/7/merge_requests"))
                .and(query_param("state", "opened"))
                .respond_with(ResponseTemplate::new(200).set_body_json(list.clone()))
                .mount(server)
                .await;
            for (s, mr) in pulls.iter().zip(list) {
                Mock::given(path(format!(
                    "/api/v4/projects/7/merge_requests/{}",
                    s.number
                )))
                .respond_with(ResponseTemplate::new(200).set_body_json(mr))
                .mount(server)
                .await;
            }
            for (login, id, level) in [("alice", 11, 30), ("bob", 12, 20)] {
                Mock::given(path("/api/v4/users"))
                    .and(query_param("username", login))
                    .respond_with(ResponseTemplate::new(200).set_body_json(json!([{"id": id}])))
                    .mount(server)
                    .await;
                Mock::given(path(format!("/api/v4/projects/7/members/all/{id}")))
                    .respond_with(
                        ResponseTemplate::new(200).set_body_json(json!({"access_level": level})),
                    )
                    .mount(server)
                    .await;
            }
        }
    }
}

const NO_LOGINS: &[String] = &[];

fn own() -> Own<'static> {
    Own {
        branch_prefix: "gitoodo",
        logins: NO_LOGINS,
    }
}

/// Reads the open pull requests and their orders as the dispatcher would.
async fn detect(forge: Forge, server: &MockServer) -> (Vec<Verdict>, Vec<u64>) {
    let adapter = adapter(forge, server);
    let repo = repo(forge);
    let pulls = adapter.open_pulls(&repo).await.unwrap();
    let open = pulls.iter().map(|p| p.number).collect();
    let verdicts =
        care_order::detect(adapter.as_ref(), &repo, &pulls, &Profile::default(), own()).await;
    (verdicts, open)
}

fn order(number: u64, merge_by: MergeBy) -> CareOrder {
    CareOrder {
        number,
        author: "alice".into(),
        head_branch: "feature/login".into(),
        merge_by,
    }
}

fn refused(number: u64, reason: Refusal) -> Verdict {
    Verdict::Refused {
        number,
        merge_by: MergeBy::Person,
        reason,
    }
}

#[tokio::test]
async fn the_forges_report_drafts_and_forks() {
    for forge in FORGES {
        let server = MockServer::start().await;
        mount(forge, &server, &scenario()).await;
        let pulls = adapter(forge, &server)
            .open_pulls(&repo(forge))
            .await
            .unwrap();
        let flags: Vec<(u64, bool, bool)> =
            pulls.iter().map(|p| (p.number, p.draft, p.fork)).collect();
        assert_eq!(
            flags,
            [
                (1, false, false),
                (2, true, false),
                (3, false, true),
                (4, false, false),
                (5, false, false),
                (6, false, false),
                (7, false, false)
            ],
            "{forge:?}"
        );
    }
}

#[tokio::test]
async fn only_own_open_pulls_of_writers_are_taken() {
    for forge in FORGES {
        let server = MockServer::start().await;
        mount(forge, &server, &scenario()).await;
        let (verdicts, _) = detect(forge, &server).await;
        assert_eq!(
            verdicts,
            [
                Verdict::Accepted(order(1, MergeBy::Person)),
                refused(2, Refusal::Draft),
                refused(3, Refusal::Fork),
                refused(4, Refusal::NoWriteAccess),
                Verdict::Accepted(order(5, MergeBy::Gitoodo)),
                refused(7, Refusal::WorkerPull),
            ],
            "{forge:?}"
        );
    }
}

#[tokio::test]
async fn rights_are_asked_once_per_author_and_only_for_candidates() {
    for forge in FORGES {
        let server = MockServer::start().await;
        mount(forge, &server, &scenario()).await;
        let _ = detect(forge, &server).await;
        let asked: Vec<String> = server
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .map(|r: Request| r.url.path().to_owned())
            .filter(|p| p.contains("/permission") || p.contains("/members/all/"))
            .collect();
        // alice (pulls 1 and 5) and bob (pull 4); never for drafts, forks or worker pulls.
        assert_eq!(asked.len(), 2, "{forge:?}: {asked:?}");
    }
}

#[tokio::test]
async fn a_failed_rights_answer_refuses_without_trust() {
    for forge in FORGES {
        let server = MockServer::start().await;
        mount(forge, &server, &[spec(1, "carol", &["gitoodo:care"])]).await;
        let (verdicts, _) = detect(forge, &server).await;
        assert_eq!(
            verdicts,
            [refused(1, Refusal::NoWriteAccess)],
            "{forge:?} (no permission mock for carol)"
        );
    }
}

/// Mounts who set the care label `label` on pull request `number`, as each forge records it.
async fn labelled_by(forge: Forge, server: &MockServer, number: u64, label: &str, login: &str) {
    let (route, events) = match forge {
        Forge::Forgejo | Forge::Gitea => (
            format!("/api/v1/repos/acme/app/issues/{number}/timeline"),
            json!([
                {"type": "comment", "body": "hi", "user": {"login": "carol"}},
                {"type": "label", "body": "1", "label": {"name": label}, "user": {"login": login}}
            ]),
        ),
        Forge::GitHub => (
            format!("/api/v3/repos/acme/app/issues/{number}/events"),
            json!([{"event": "labeled", "label": {"name": label}, "actor": {"login": login}}]),
        ),
        Forge::GitLab => (
            format!("/api/v4/projects/7/merge_requests/{number}/resource_label_events"),
            json!([{"action": "add", "label": {"name": label}, "user": {"username": login}}]),
        ),
    };
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(ResponseTemplate::new(200).set_body_json(events))
        .mount(server)
        .await;
}

/// A deleted author has nobody to hand the pull request over: whoever set the care label answers
/// for it. A writer's label is taken, a reader's refused; a living reader stays refused.
#[tokio::test]
async fn a_deleted_authors_pull_is_taken_when_a_writer_set_the_label() {
    for forge in FORGES {
        let server = MockServer::start().await;
        let pulls = [
            spec(8, GHOST, &["gitoodo:care"]),
            spec(9, GHOST, &["gitoodo:care-merge"]),
            spec(10, GHOST, &["gitoodo:care"]),
            spec(4, "bob", &["gitoodo:care"]),
        ];
        mount(forge, &server, &pulls).await;
        labelled_by(forge, &server, 8, "gitoodo:care", "alice").await;
        labelled_by(forge, &server, 9, "gitoodo:care-merge", "bob").await;
        // Pull 10: the forge names nobody, so nobody with write access is known.
        let adapter = adapter(forge, &server);
        let repo = repo(forge);
        let listed = adapter.open_pulls(&repo).await.unwrap();
        let gone: Vec<bool> = listed.iter().map(|p| p.author_gone).collect();
        assert_eq!(gone, [true, true, true, false], "{forge:?}");
        let verdicts =
            care_order::detect(adapter.as_ref(), &repo, &listed, &Profile::default(), own()).await;
        let author = listed[0].author.clone();
        assert_eq!(
            verdicts,
            [
                Verdict::Accepted(CareOrder {
                    author,
                    ..order(8, MergeBy::Person)
                }),
                Verdict::Refused {
                    number: 9,
                    merge_by: MergeBy::Gitoodo,
                    reason: Refusal::AuthorGone,
                },
                refused(10, Refusal::AuthorGone),
                refused(4, Refusal::NoWriteAccess),
            ],
            "{forge:?}"
        );
    }
}

/// The app offers a writer the handover of a deleted author's pull request; a reader only sees
/// that it is outside the care.
#[tokio::test]
async fn the_app_offers_a_deleted_authors_pull_to_a_writer() {
    for forge in FORGES {
        let server = MockServer::start().await;
        let a = adapter(forge, &server);
        let repo = repo(forge);
        let profile = Profile::default();
        let pulls = [spec(8, GHOST, &["bug"])];
        mount(forge, &server, &pulls).await;
        viewer(forge, &server, "alice").await;
        accept_writes(&server).await;
        let free = care_order::state(a.as_ref(), &repo, 8, &profile, own())
            .await
            .unwrap();
        assert_eq!((free.order, free.refusal), (None, None), "{forge:?}");
        assert!(free.may_change, "{forge:?}");
        let handed =
            care_order::change(a.as_ref(), &repo, 8, Some(MergeBy::Person), &profile, own())
                .await
                .unwrap();
        assert_eq!(handed.order, Some(MergeBy::Person), "{forge:?}");

        mount(forge, &server, &pulls).await;
        viewer(forge, &server, "bob").await;
        let read = care_order::state(a.as_ref(), &repo, 8, &profile, own())
            .await
            .unwrap();
        assert!(!read.may_change, "{forge:?}");
        assert_eq!(read.refusal, None, "{forge:?}");

        // Handed over by a reader: the label is there, Gitoodo does not take it and says why.
        let labelled = [spec(9, GHOST, &["gitoodo:care"])];
        mount(forge, &server, &labelled).await;
        labelled_by(forge, &server, 9, "gitoodo:care", "bob").await;
        viewer(forge, &server, "alice").await;
        let refused = care_order::state(a.as_ref(), &repo, 9, &profile, own())
            .await
            .unwrap();
        assert_eq!(refused.order, Some(MergeBy::Person), "{forge:?}");
        assert_eq!(refused.refusal, Some(Refusal::AuthorGone), "{forge:?}");
        assert!(refused.may_change, "{forge:?}");
    }
}

#[tokio::test]
async fn repeated_detection_starts_once_and_label_removal_withdraws() {
    for forge in FORGES {
        let server = MockServer::start().await;
        mount(forge, &server, &scenario()).await;
        let (verdicts, open) = detect(forge, &server).await;
        let started = care_order::changes(&BTreeMap::new(), &verdicts, &open);
        assert_eq!(
            started,
            [
                Change::Started(order(1, MergeBy::Person)),
                Change::Started(order(5, MergeBy::Gitoodo)),
            ],
            "{forge:?}"
        );
        let kept = care_order::accepted(&verdicts);
        // The same state seen again starts nothing.
        let (again, open) = detect(forge, &server).await;
        assert!(
            care_order::changes(&kept, &again, &open).is_empty(),
            "{forge:?}"
        );
        // The label comes off pull 1, pull 5 is merged and gone.
        let mut later = scenario();
        later[0].labels.clear();
        later.retain(|s| s.number != 5);
        mount(forge, &server, &later).await;
        let (after, open) = detect(forge, &server).await;
        assert_eq!(
            care_order::changes(&kept, &after, &open),
            [
                Change::Ended {
                    number: 1,
                    reason: EndReason::Withdrawn
                },
                Change::Ended {
                    number: 5,
                    reason: EndReason::Closed
                },
            ],
            "{forge:?}"
        );
        // The label set again starts the order anew.
        mount(forge, &server, &scenario()).await;
        let (back, open) = detect(forge, &server).await;
        let none = care_order::accepted(&after);
        assert_eq!(
            care_order::changes(&none, &back, &open)
                .into_iter()
                .filter(|c| matches!(c, Change::Started(o) if o.number == 1))
                .count(),
            1,
            "{forge:?}"
        );
    }
}

#[tokio::test]
async fn the_merge_choice_is_explicit_and_changes_are_seen() {
    for forge in FORGES {
        let server = MockServer::start().await;
        mount(forge, &server, &scenario()).await;
        let (verdicts, _) = detect(forge, &server).await;
        let kept = care_order::accepted(&verdicts);
        assert_eq!(kept[&1].merge_by, MergeBy::Person, "{forge:?}");
        assert_eq!(kept[&5].merge_by, MergeBy::Gitoodo, "{forge:?}");
        let mut later = scenario();
        later[0].labels = vec!["gitoodo:care-merge"];
        later[4].labels = vec!["gitoodo:care"];
        mount(forge, &server, &later).await;
        let (after, open) = detect(forge, &server).await;
        assert_eq!(
            care_order::changes(&kept, &after, &open),
            [
                Change::MergeChanged {
                    number: 1,
                    merge_by: MergeBy::Gitoodo
                },
                Change::MergeChanged {
                    number: 5,
                    merge_by: MergeBy::Person
                },
            ],
            "{forge:?}"
        );
    }
}

/// The label writes the app's action sent: `(method, path, body)`.
async fn writes(server: &MockServer) -> Vec<(String, String, Value)> {
    server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|r| r.method.as_str() != "GET")
        .map(|r| {
            let body = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
            (r.method.to_string(), r.url.path().to_owned(), body)
        })
        .collect()
}

#[tokio::test]
async fn the_app_writes_the_same_labels_the_forge_reads() {
    for forge in FORGES {
        let server = MockServer::start().await;
        mount(forge, &server, &[spec(1, "alice", &["gitoodo:care"])]).await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .mount(&server)
            .await;
        for verb in ["PUT", "DELETE"] {
            Mock::given(method(verb))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
                .mount(&server)
                .await;
        }
        let a = adapter(forge, &server);
        let repo = repo(forge);
        let present = vec!["gitoodo:care".to_owned()];
        let change =
            care_order::label_change(&present, Some(MergeBy::Gitoodo), &Profile::default());
        care_order::set(a.as_ref(), &repo, 1, &change)
            .await
            .unwrap();
        let sent = writes(&server).await;
        let expected: Vec<(String, String, Value)> = match forge {
            Forge::Forgejo | Forge::Gitea => vec![
                (
                    "POST".into(),
                    "/api/v1/repos/acme/app/issues/1/labels".into(),
                    json!({"labels": [32]}),
                ),
                (
                    "DELETE".into(),
                    "/api/v1/repos/acme/app/issues/1/labels/31".into(),
                    Value::Null,
                ),
            ],
            Forge::GitHub => vec![
                (
                    "POST".into(),
                    "/api/v3/repos/acme/app/issues/1/labels".into(),
                    json!({"labels": ["gitoodo:care-merge"]}),
                ),
                (
                    "DELETE".into(),
                    "/api/v3/repos/acme/app/issues/1/labels/gitoodo:care".into(),
                    Value::Null,
                ),
            ],
            Forge::GitLab => vec![
                (
                    "PUT".into(),
                    "/api/v4/projects/7/merge_requests/1".into(),
                    json!({"add_labels": "gitoodo:care-merge"}),
                ),
                (
                    "PUT".into(),
                    "/api/v4/projects/7/merge_requests/1".into(),
                    json!({"remove_labels": "gitoodo:care"}),
                ),
            ],
        };
        assert_eq!(sent, expected, "{forge:?}");

        // Withdrawing from the app removes the label the forge reads the order from.
        server.reset().await;
        mount(forge, &server, &[spec(1, "alice", &["gitoodo:care-merge"])]).await;
        for verb in ["PUT", "DELETE"] {
            Mock::given(method(verb))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
                .mount(&server)
                .await;
        }
        let present = vec!["gitoodo:care-merge".to_owned()];
        let change = care_order::label_change(&present, None, &Profile::default());
        assert!(change.add.is_empty());
        care_order::set(a.as_ref(), &repo, 1, &change)
            .await
            .unwrap();
        let sent = writes(&server).await;
        assert_eq!(sent.len(), 1, "{forge:?}: {sent:?}");
        assert!(
            sent[0].1.contains("/1") && (sent[0].0 == "DELETE" || sent[0].0 == "PUT"),
            "{forge:?}: {sent:?}"
        );
    }
}

/// Mounts the signed-in user of the account the app reads with.
async fn viewer(forge: Forge, server: &MockServer, login: &str) {
    let (route, body) = match forge {
        Forge::Forgejo | Forge::Gitea => ("/api/v1/user", json!({"login": login})),
        Forge::GitHub => ("/api/v3/user", json!({"login": login})),
        Forge::GitLab => ("/api/v4/user", json!({"username": login})),
    };
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server)
        .await;
}

/// Accepts every label write, as the forge would.
async fn accept_writes(server: &MockServer) {
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(server)
        .await;
    for verb in ["PUT", "DELETE"] {
        Mock::given(method(verb))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .mount(server)
            .await;
    }
}

#[tokio::test]
async fn the_app_reads_where_a_pull_stands_and_who_may_change_it() {
    for forge in FORGES {
        let server = MockServer::start().await;
        mount(forge, &server, &scenario()).await;
        viewer(forge, &server, "alice").await;
        let a = adapter(forge, &server);
        let repo = repo(forge);
        let profile = Profile::default();
        let state = |n| care_order::state(a.as_ref(), &repo, n, &profile, own());
        let handed = state(1).await.unwrap();
        assert!(handed.open && handed.may_change, "{forge:?}");
        assert_eq!(handed.order, Some(MergeBy::Person), "{forge:?}");
        assert_eq!(handed.refusal, None, "{forge:?}");
        // Not handed over, but it would be taken: the app offers the handover.
        let free = state(6).await.unwrap();
        assert_eq!((free.order, free.refusal), (None, None), "{forge:?}");
        assert_eq!(state(5).await.unwrap().order, Some(MergeBy::Gitoodo));
        // Unsuitable ones say why; the label alone does not make them taken.
        assert_eq!(state(2).await.unwrap().refusal, Some(Refusal::Draft));
        assert_eq!(state(3).await.unwrap().refusal, Some(Refusal::Fork));
        assert_eq!(
            state(4).await.unwrap().refusal,
            Some(Refusal::NoWriteAccess)
        );
        assert_eq!(state(7).await.unwrap().refusal, Some(Refusal::WorkerPull));
        // Merged or closed: no order.
        let gone = state(42).await.unwrap();
        assert!(!gone.open && !gone.may_change, "{forge:?}");

        // A reader sees the state but may not change it.
        mount(forge, &server, &scenario()).await;
        viewer(forge, &server, "bob").await;
        let read = care_order::state(a.as_ref(), &repo, 1, &Profile::default(), own())
            .await
            .unwrap();
        assert_eq!(read.order, Some(MergeBy::Person), "{forge:?}");
        assert!(!read.may_change, "{forge:?}");
        let denied = care_order::change(a.as_ref(), &repo, 1, None, &Profile::default(), own())
            .await
            .unwrap_err();
        assert!(
            matches!(denied, care_order::ChangeError::NoWriteAccess),
            "{forge:?}"
        );
        assert!(writes(&server).await.is_empty(), "{forge:?}");
    }
}

#[tokio::test]
async fn the_app_hands_over_chooses_the_merge_and_withdraws() {
    for forge in FORGES {
        let server = MockServer::start().await;
        let a = adapter(forge, &server);
        let repo = repo(forge);
        let profile = Profile::default();
        let reset = |labels: &'static [&'static str]| {
            let server = &server;
            async move {
                mount(forge, server, &[spec(6, "alice", labels)]).await;
                viewer(forge, server, "alice").await;
                accept_writes(server).await;
            }
        };

        // Handover without a choice: the person merges.
        reset(&["bug"]).await;
        let handed =
            care_order::change(a.as_ref(), &repo, 6, Some(MergeBy::Person), &profile, own())
                .await
                .unwrap();
        assert_eq!(handed.order, Some(MergeBy::Person), "{forge:?}");
        assert_eq!(handed.labels, ["bug", "gitoodo:care"], "{forge:?}");
        assert_eq!(writes(&server).await.len(), 1, "{forge:?}");

        // The explicit merge choice swaps the label.
        reset(&["bug", "gitoodo:care"]).await;
        let merge = care_order::change(
            a.as_ref(),
            &repo,
            6,
            Some(MergeBy::Gitoodo),
            &profile,
            own(),
        )
        .await
        .unwrap();
        assert_eq!(merge.order, Some(MergeBy::Gitoodo), "{forge:?}");
        assert_eq!(merge.labels, ["bug", "gitoodo:care-merge"], "{forge:?}");

        // Withdrawal removes it; the other labels stay.
        reset(&["bug", "gitoodo:care-merge"]).await;
        let back = care_order::change(a.as_ref(), &repo, 6, None, &profile, own())
            .await
            .unwrap();
        assert_eq!(
            (back.order, back.labels.as_slice()),
            (None, &["bug".to_owned()][..])
        );

        // Nothing to write when it already carries the order.
        reset(&["gitoodo:care"]).await;
        care_order::change(a.as_ref(), &repo, 6, Some(MergeBy::Person), &profile, own())
            .await
            .unwrap();
        assert!(writes(&server).await.is_empty(), "{forge:?}");
    }
}

#[tokio::test]
async fn an_unsuitable_pull_is_not_handed_over_but_can_be_withdrawn() {
    for forge in FORGES {
        let server = MockServer::start().await;
        mount(forge, &server, &scenario()).await;
        viewer(forge, &server, "alice").await;
        accept_writes(&server).await;
        let a = adapter(forge, &server);
        let repo = repo(forge);
        let profile = Profile::default();
        for (number, reason) in [
            (2, Refusal::Draft),
            (3, Refusal::Fork),
            (4, Refusal::NoWriteAccess),
            (7, Refusal::WorkerPull),
        ] {
            let err = care_order::change(
                a.as_ref(),
                &repo,
                number,
                Some(MergeBy::Person),
                &profile,
                own(),
            )
            .await
            .unwrap_err();
            assert!(
                matches!(err, care_order::ChangeError::Refused(r) if r == reason),
                "{forge:?} #{number}: {err:?}"
            );
        }
        assert!(writes(&server).await.is_empty(), "{forge:?}");
        // The draft's leftover label can still be taken off.
        let back = care_order::change(a.as_ref(), &repo, 2, None, &profile, own())
            .await
            .unwrap();
        assert_eq!(back.order, None, "{forge:?}");
        assert_eq!(writes(&server).await.len(), 1, "{forge:?}");
        // A pull request that is no longer open takes no order.
        let closed = care_order::change(a.as_ref(), &repo, 42, None, &profile, own())
            .await
            .unwrap_err();
        assert!(
            matches!(closed, care_order::ChangeError::NotOpen),
            "{forge:?}"
        );
    }
}
