//! Creating forge writes happen once, also when the reply was lost (#2346).
//!
//! A fake forge for each API family (Forgejo/Gitea, GitHub, GitLab) keeps comments, issues and
//! pull requests in memory and injects faults into its replies: "acts, but the reply is lost"
//! (504 after the write), "slow" (the reply comes late), "refused before acting" (503) and
//! "listings down" (502 on every read). Each place of the inventory in `docs/robustness.md` is
//! played over two rounds, and an explorer runs every order of faults over three rounds: the forge
//! never holds more than one object, and once a round succeeds it is that one.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::github::GithubAdapter;
use gitoodo_core::forge::gitlab::GitLabAdapter;
use gitoodo_core::forge::{ForgeAdapter, ForgeError, RetryPolicy};
use gitoodo_core::model::{IssueKind, NewIssue, NewPull, Repo};
use serde_json::{Value, json};
use wiremock::{MockServer, Request, Respond, ResponseTemplate};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Gitea,
    GitHub,
    GitLab,
}

const FAMILIES: [Family; 3] = [Family::Gitea, Family::GitHub, Family::GitLab];

/// What the forge does with the next creating write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Write {
    /// Acts and answers.
    Ok,
    /// Acts, but the reply is lost on the way (a gateway's 504).
    Lost,
    /// Acts and answers late.
    Slow,
    /// Refuses before acting (503): nothing happened.
    Refused,
}

#[derive(Default)]
struct State {
    family: Option<Family>,
    /// Faults for the next writes; `Ok` once used up.
    writes: VecDeque<Write>,
    /// Every read answers 502.
    reads_down: bool,
    comments: Vec<(u64, String)>,
    issues: Vec<(u64, String, String)>,
    pulls: Vec<(u64, String, String)>,
    next_id: u64,
    posts: usize,
    gets: usize,
}

impl State {
    fn reset(&mut self, family: Family) {
        *self = Self {
            family: Some(family),
            next_id: 100,
            ..Self::default()
        };
    }
}

#[derive(Clone, Default)]
struct Fake(Arc<Mutex<State>>);

const NOW: &str = "2099-01-01T00:00:00Z";

fn comment_json(family: Family, id: u64, body: &str) -> Value {
    match family {
        Family::GitLab => json!({
            "id": id, "body": body, "author": {"username": "bot"}, "created_at": NOW,
            "system": false
        }),
        _ => json!({
            "id": id, "body": body, "user": {"login": "bot"}, "created_at": NOW,
            "html_url": format!("http://internal/acme/app/issues/3#issuecomment-{id}")
        }),
    }
}

fn issue_json(family: Family, number: u64, title: &str, body: &str, pull: bool) -> Value {
    match family {
        Family::GitLab => json!({
            "iid": number, "title": title, "description": body, "state": "opened",
            "labels": [], "assignees": [], "author": {"username": "bot"},
            "user_notes_count": 0, "updated_at": NOW,
            "web_url": format!("http://internal/acme/app/-/issues/{number}")
        }),
        _ => {
            let mut v = json!({
                "number": number, "title": title, "body": body, "state": "open", "labels": [],
                "assignees": [], "user": {"login": "bot"}, "comments": 0, "updated_at": NOW,
                "html_url": format!("http://internal/acme/app/issues/{number}")
            });
            if pull {
                v["pull_request"] = json!({"merged": false});
            }
            v
        }
    }
}

fn pull_json(family: Family, number: u64, head: &str, base: &str) -> Value {
    match family {
        Family::GitLab => json!({
            "iid": number, "state": "opened", "source_branch": head, "target_branch": base,
            "source_project_id": 7, "target_project_id": 7, "title": "pr", "description": "",
            "labels": [], "assignees": [], "author": {"username": "bot"},
            "user_notes_count": 0, "updated_at": NOW,
            "web_url": format!("http://internal/acme/app/-/merge_requests/{number}")
        }),
        _ => json!({
            "number": number, "state": "open", "title": "pr", "body": "",
            "head": {"ref": head, "repo": {"full_name": "acme/app"}}, "base": {"ref": base},
            "html_url": format!("http://internal/acme/app/pulls/{number}")
        }),
    }
}

impl Respond for Fake {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut s = self.0.lock().unwrap();
        let family = s.family.unwrap();
        let path = request.url.path().to_owned();
        let path = path
            .trim_start_matches("/api/v1")
            .trim_start_matches("/api/v4");
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let page = request
            .url
            .query_pairs()
            .find(|(k, _)| k == "page")
            .map_or(1, |(_, v)| v.parse().unwrap_or(1));
        let state = request
            .url
            .query_pairs()
            .find(|(k, _)| k == "state")
            .map(|(_, v)| v.into_owned());
        let ok = |v: Value| ResponseTemplate::new(200).set_body_json(v);
        if request.method.as_str() == "GET" {
            s.gets += 1;
            if s.reads_down {
                return ResponseTemplate::new(502);
            }
            if page > 1 || state.as_deref() == Some("closed") || state.as_deref() == Some("merged")
            {
                return ok(json!([]));
            }
            return match parts.as_slice() {
                [.., "user"] => ok(json!({"login": "bot", "username": "bot"})),
                // repos/acme/app/issues/3/comments, projects/7/issues/3/notes
                [.., "issues", n, "comments" | "notes"] => {
                    let n: u64 = n.parse().unwrap();
                    ok(Value::Array(
                        s.comments
                            .iter()
                            .filter(|(id, _)| *id > 0 && n == 3)
                            .map(|(id, body)| comment_json(family, *id, body))
                            .collect(),
                    ))
                }
                [.., "issues"] => ok(Value::Array(
                    s.issues
                        .iter()
                        .map(|(n, t, b)| issue_json(family, *n, t, b, false))
                        .collect(),
                )),
                [.., "pulls" | "merge_requests"] => ok(Value::Array(
                    s.pulls
                        .iter()
                        .map(|(n, h, b)| pull_json(family, *n, h, b))
                        .collect(),
                )),
                [.., "issues" | "merge_requests", n] => {
                    let n: u64 = n.parse().unwrap();
                    ok(issue_json(family, n, "pr", "", true))
                }
                _ => ResponseTemplate::new(404),
            };
        }
        s.posts += 1;
        let fault = s.writes.pop_front().unwrap_or(Write::Ok);
        if fault == Write::Refused {
            return ResponseTemplate::new(503);
        }
        let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
        let text = |k: &str| body[k].as_str().unwrap_or_default().to_owned();
        s.next_id += 1;
        let id = s.next_id;
        let reply = match parts.as_slice() {
            [.., "issues", _, "comments" | "notes"] => {
                let b = text("body");
                s.comments.push((id, b.clone()));
                comment_json(family, id, &b)
            }
            [.., "issues"] => {
                let (t, b) = (
                    text("title"),
                    if family == Family::GitLab {
                        text("description")
                    } else {
                        text("body")
                    },
                );
                s.issues.push((id, t.clone(), b.clone()));
                issue_json(family, id, &t, &b, false)
            }
            [.., "pulls" | "merge_requests"] => {
                let (head, base) = if family == Family::GitLab {
                    (text("source_branch"), text("target_branch"))
                } else {
                    (text("head"), text("base"))
                };
                // Every forge allows one open pull request per head and base.
                if s.pulls.iter().any(|(_, h, b)| *h == head && *b == base) {
                    return ResponseTemplate::new(422)
                        .set_body_json(json!({"message": "pull request already exists"}));
                }
                s.pulls.push((id, head.clone(), base.clone()));
                if family == Family::GitLab {
                    json!({"iid": id})
                } else {
                    json!({"number": id})
                }
            }
            _ => return ResponseTemplate::new(404),
        };
        let template = ResponseTemplate::new(201).set_body_json(reply);
        match fault {
            Write::Lost => ResponseTemplate::new(504),
            Write::Slow => template.set_delay(Duration::from_millis(150)),
            Write::Ok | Write::Refused => template,
        }
    }
}

struct Forge {
    server: MockServer,
    fake: Fake,
    family: Family,
}

impl Forge {
    async fn start(family: Family) -> Self {
        let server = MockServer::start().await;
        let fake = Fake::default();
        fake.0.lock().unwrap().reset(family);
        wiremock::Mock::given(wiremock::matchers::any())
            .respond_with(fake.clone())
            .mount(&server)
            .await;
        Self {
            server,
            fake,
            family,
        }
    }

    /// A fresh scenario: empty forge, a new account (its own journal keys).
    fn adapter(&self, account: &str, retry: RetryPolicy) -> Box<dyn ForgeAdapter> {
        self.fake.0.lock().unwrap().reset(self.family);
        let token = format!("token-{account}");
        match self.family {
            Family::Gitea => Box::new(
                GiteaAdapter::new(&self.server.uri(), &token)
                    .unwrap()
                    .with_retry(retry),
            ),
            Family::GitHub => Box::new(
                GithubAdapter::new(&self.server.uri(), &token)
                    .unwrap()
                    .with_retry(retry),
            ),
            Family::GitLab => Box::new(
                GitLabAdapter::new(&self.server.uri(), &token)
                    .unwrap()
                    .with_retry(retry),
            ),
        }
    }

    fn plan(&self, writes: &[Write], reads_down: bool) {
        let mut s = self.fake.0.lock().unwrap();
        s.writes = writes.iter().copied().collect();
        s.reads_down = reads_down;
    }

    fn objects(&self, op: Op) -> Vec<u64> {
        let s = self.fake.0.lock().unwrap();
        match op {
            Op::Comment => s.comments.iter().map(|c| c.0).collect(),
            Op::Issue => s.issues.iter().map(|i| i.0).collect(),
            Op::Pull => s.pulls.iter().map(|p| p.0).collect(),
        }
    }

    fn requests(&self) -> (usize, usize) {
        let s = self.fake.0.lock().unwrap();
        (s.posts, s.gets)
    }
}

/// The creating writes of the inventory (`docs/robustness.md` → "Forge writes happen once").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Comment,
    Issue,
    Pull,
}

const OPS: [Op; 3] = [Op::Comment, Op::Issue, Op::Pull];

fn repo() -> Repo {
    Repo {
        full_name: "acme/app".into(),
        owner: "acme".into(),
        size_kb: None,
        forge_id: 7,
        html_url: "http://internal/acme/app".into(),
    }
}

/// One round of the caller: the same write as every round builds it.
async fn round(adapter: &dyn ForgeAdapter, op: Op) -> Result<u64, ForgeError> {
    match op {
        Op::Comment => adapter
            .post_comment(
                &repo(),
                3,
                IssueKind::Issue,
                "<!-- gitoodo:questions id=x -->\nWelche Farbe?",
            )
            .await
            .map(|c| c.id),
        Op::Issue => adapter
            .create_issue(
                &repo(),
                &NewIssue {
                    title: "Folgearbeit".into(),
                    body: "Text\n<!-- gitoodo:follow-up parent=3 -->".into(),
                    labels: Vec::new(),
                    assignees: Vec::new(),
                },
            )
            .await
            .map(|i| i.number),
        Op::Pull => adapter
            .open_pull(
                &repo(),
                &NewPull {
                    title: "Fix".into(),
                    body: "Closes #3".into(),
                    head: "gitoodo/3-fix".into(),
                    base: "main".into(),
                },
            )
            .await
            .map(|p| p.number),
    }
}

/// Lost reply, the forge's listings are down as well, so round one fails; round two finds the
/// object and writes nothing: one object, for every write and every forge.
#[tokio::test]
async fn a_lost_reply_and_the_next_round_leave_exactly_one_object() {
    for family in FAMILIES {
        let forge = Forge::start(family).await;
        for op in OPS {
            let adapter = forge.adapter(&format!("lost-{op:?}"), RetryPolicy::none());
            forge.plan(&[Write::Lost], true);
            assert!(
                round(adapter.as_ref(), op).await.is_err(),
                "{family:?} {op:?}"
            );
            assert_eq!(
                forge.objects(op).len(),
                1,
                "{family:?} {op:?}: the write acted"
            );
            forge.plan(&[], false);
            let second = round(adapter.as_ref(), op).await;
            let objects = forge.objects(op);
            assert_eq!(objects.len(), 1, "{family:?} {op:?}: written again");
            assert_eq!(second.unwrap(), objects[0], "{family:?} {op:?}");
            assert_eq!(forge.requests().0, 1, "{family:?} {op:?}: one write in all");
        }
    }
}

/// Lost reply with the listings up: the same call finds the object at once and succeeds.
#[tokio::test]
async fn a_lost_reply_is_found_at_once_when_the_forge_answers_reads() {
    for family in FAMILIES {
        let forge = Forge::start(family).await;
        for op in OPS {
            let adapter = forge.adapter(&format!("found-{op:?}"), RetryPolicy::none());
            forge.plan(&[Write::Lost], false);
            let made = round(adapter.as_ref(), op).await.unwrap();
            assert_eq!(forge.objects(op), vec![made], "{family:?} {op:?}");
        }
    }
}

/// A slow reply is waited for; a lost one that the standard retry policy sees is not sent again
/// (the forge would get the write twice).
#[tokio::test]
async fn slow_and_retried_replies_never_deliver_the_write_twice() {
    for family in FAMILIES {
        let forge = Forge::start(family).await;
        for op in OPS {
            let adapter = forge.adapter(&format!("slow-{op:?}"), RetryPolicy::none());
            forge.plan(&[Write::Slow], false);
            let made = round(adapter.as_ref(), op).await.unwrap();
            assert_eq!(forge.objects(op), vec![made], "{family:?} {op:?}");

            let adapter = forge.adapter(&format!("retry-{op:?}"), RetryPolicy::standard());
            forge.plan(&[Write::Lost], false);
            let made = round(adapter.as_ref(), op).await.unwrap();
            assert_eq!(forge.objects(op), vec![made], "{family:?} {op:?}");
            assert_eq!(forge.requests().0, 1, "{family:?} {op:?}: sent once");
        }
    }
}

/// In the normal case nothing is looked up: a comment and an issue cost one request, a pull
/// request the two it always cost (create, then read the created one).
#[tokio::test]
async fn the_normal_case_costs_no_extra_request() {
    for family in FAMILIES {
        let forge = Forge::start(family).await;
        for op in OPS {
            let adapter = forge.adapter(&format!("normal-{op:?}"), RetryPolicy::none());
            forge.plan(&[], false);
            round(adapter.as_ref(), op).await.unwrap();
            let gets = usize::from(op == Op::Pull);
            assert_eq!(forge.requests(), (1, gets), "{family:?} {op:?}");
        }
    }
}

/// A write the forge refused before acting is no uncertain one: the next round writes it.
#[tokio::test]
async fn a_refusal_before_acting_is_written_next_round() {
    for family in FAMILIES {
        let forge = Forge::start(family).await;
        for op in OPS {
            let adapter = forge.adapter(&format!("refused-{op:?}"), RetryPolicy::none());
            forge.plan(&[Write::Refused], false);
            assert!(round(adapter.as_ref(), op).await.is_err());
            assert!(forge.objects(op).is_empty());
            assert_eq!(
                forge.requests().1,
                0,
                "{family:?} {op:?}: nothing to look for"
            );
            let made = round(adapter.as_ref(), op).await.unwrap();
            assert_eq!(forge.objects(op), vec![made], "{family:?} {op:?}");
        }
    }
}

/// Explorer: every order of write faults and read outages over three rounds, then a calm round;
/// the caller stops after its first success. The forge never holds two objects, a round that
/// succeeds returns the one there is, and the calm round at the latest succeeds.
#[tokio::test]
async fn every_order_of_faults_over_three_rounds_leaves_at_most_one_object() {
    const STEPS: [(Write, bool); 6] = [
        (Write::Ok, false),
        (Write::Ok, true),
        (Write::Lost, false),
        (Write::Lost, true),
        (Write::Refused, false),
        (Write::Refused, true),
    ];
    let mut runs = 0;
    for family in FAMILIES {
        let forge = Forge::start(family).await;
        for op in OPS {
            for a in STEPS {
                for b in STEPS {
                    for c in STEPS {
                        runs += 1;
                        let adapter =
                            forge.adapter(&format!("explore-{runs}"), RetryPolicy::none());
                        let mut done = false;
                        for (i, (write, down)) in
                            [a, b, c, (Write::Ok, false)].into_iter().enumerate()
                        {
                            forge.plan(&[write], down);
                            let result = round(adapter.as_ref(), op).await;
                            let objects = forge.objects(op);
                            let order = format!("{family:?} {op:?} {a:?} {b:?} {c:?}, round {i}");
                            assert!(objects.len() <= 1, "{order}: {objects:?}");
                            if let Ok(made) = result {
                                // The caller is done: it records the object and stops writing.
                                assert_eq!(objects, vec![made], "{order}");
                                done = true;
                                break;
                            }
                        }
                        assert!(done, "{family:?} {op:?} {a:?} {b:?} {c:?}: never succeeded");
                    }
                }
            }
        }
    }
    assert_eq!(runs, 3 * 3 * 6 * 6 * 6);
}
