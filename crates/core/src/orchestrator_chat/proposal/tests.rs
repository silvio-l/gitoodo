use super::*;
use crate::forge::ForgeError;
use crate::model::{Comment, Issue, IssueQuery, LabelCount, Repo, User};
use async_trait::async_trait;
use serde_json::json;
use time::OffsetDateTime;

/// Fake forge with one repo and one open issue; every write is recorded.
#[derive(Default)]
struct Fake {
    writes: Mutex<Vec<String>>,
    /// Fails every write with a text that carries a token and a credential URL.
    leaky_failure: bool,
}

impl Fake {
    fn repo() -> Repo {
        Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: "http://api.x/o/r".into(),
        }
    }

    fn issue(number: u64) -> Issue {
        Issue {
            repo: "o/r".into(),
            number,
            kind: IssueKind::Issue,
            title: "Fix it".into(),
            body: String::new(),
            labels: vec!["bug".into(), "status/in-progress".into()],
            assignees: Vec::new(),
            author: "me".into(),
            last_commenter: None,
            comments: 0,
            open: true,
            updated_at: OffsetDateTime::UNIX_EPOCH,
            html_url: format!("http://api.x/o/r/issues/{number}"),
        }
    }

    fn written(&self) -> Vec<String> {
        self.writes.lock().unwrap().clone()
    }

    fn write(&self, what: String) -> Result<(), ForgeError> {
        if self.leaky_failure {
            return Err(ForgeError::Rejected {
                status: 422,
                message: concat!(
                    "push to https://bot:s3cr3t@host.example/o/r failed, token ghp",
                    "_abcdefghijklmnopqrstuvwxyz0123456789"
                )
                .into(),
            });
        }
        self.writes.lock().unwrap().push(what);
        Ok(())
    }
}

#[async_trait]
impl ForgeAdapter for Fake {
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
        Ok(vec![Self::repo()])
    }
    async fn list_issues(&self, _: &Repo, _: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
        Ok(vec![Self::issue(7)])
    }
    async fn get_issue(&self, _: &Repo, number: u64, _: IssueKind) -> Result<Issue, ForgeError> {
        Ok(Self::issue(number))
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
        number: u64,
        _: IssueKind,
        body: &str,
    ) -> Result<Comment, ForgeError> {
        self.write(format!("comment #{number}: {body}"))?;
        Ok(Comment {
            id: 9,
            author: "me".into(),
            body: body.into(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            html_url: format!("http://api.x/o/r/issues/{number}#issuecomment-9"),
        })
    }
    async fn close_issue(&self, _: &Repo, number: u64, _: IssueKind) -> Result<(), ForgeError> {
        self.write(format!("close #{number}"))
    }
    async fn reopen_issue(&self, _: &Repo, number: u64, _: IssueKind) -> Result<(), ForgeError> {
        self.write(format!("reopen #{number}"))
    }
    async fn add_labels(
        &self,
        _: &Repo,
        number: u64,
        _: IssueKind,
        labels: &[String],
    ) -> Result<(), ForgeError> {
        self.write(format!("add #{number}: {}", labels.join(",")))
    }
    async fn remove_label(
        &self,
        _: &Repo,
        number: u64,
        _: IssueKind,
        label: &str,
    ) -> Result<(), ForgeError> {
        self.write(format!("remove #{number}: {label}"))
    }
    async fn create_issue(&self, _: &Repo, new: &NewIssue) -> Result<Issue, ForgeError> {
        self.write(format!("create: {}", new.title))?;
        Ok(Self::issue(8))
    }
    async fn label_counts(&self, _: &Repo, _: &[String]) -> Result<Vec<LabelCount>, ForgeError> {
        Ok(Vec::new())
    }
}

fn item_scope() -> ChatScope {
    ChatScope::Item {
        account: "acc".into(),
        repo: "o/r".into(),
        number: 7,
    }
}

fn tool_use(id: &str, input: Value) -> ChatEvent {
    ChatEvent::ToolUse {
        id: id.into(),
        name: format!("mcp__gitoodo__{PROPOSE_TOOL}"),
        input,
    }
}

fn book_with(events: &[ChatEvent]) -> SharedBook {
    let mut book = ProposalBook::default();
    book.set_scope(item_scope());
    for event in events {
        book.observe(event);
    }
    Mutex::new(book)
}

const BASE: &str = "https://forge.example";

#[test]
fn only_the_gitoodo_propose_tool_counts() {
    assert!(is_propose_tool("mcp__gitoodo__forge_propose_change"));
    for other in [
        "forge_propose_change",
        "mcp__other__forge_propose_change",
        "mcp__gitoodo__forge_comment",
        "mcp__gitoodo__forge_propose_change_x",
    ] {
        assert!(!is_propose_tool(other), "{other}");
    }
}

#[test]
fn input_is_validated_and_defaults_to_the_chat_item() {
    let scope = item_scope();
    let ok = Proposal::from_input(
        &json!({"change": "labels", "add": [" x ", "X"], "remove": ["bug"]}),
        &scope,
    )
    .unwrap();
    assert_eq!(ok.target(), "o/r#7");
    assert_eq!(
        ok.change,
        Change::Labels {
            add: vec!["x".into()],
            remove: vec!["bug".into()]
        }
    );
    let created =
        Proposal::from_input(&json!({"change": "create_issue", "title": "New"}), &scope).unwrap();
    assert_eq!((created.number, created.target()), (None, "o/r".to_owned()));
    let status =
        Proposal::from_input(&json!({"change": "status", "status": "blocked"}), &scope).unwrap();
    assert_eq!(
        status.change,
        Change::Status {
            status: Status::Blocked
        }
    );

    for bad in [
        json!([]),
        json!({}),
        json!({"change": "merge"}),
        json!({"change": "comment", "body": "  "}),
        json!({"change": "labels", "add": ["a"], "remove": ["a"]}),
        json!({"change": "status", "status": "done"}),
        json!({"change": "create_issue"}),
        json!({"change": "create_issue", "title": "T", "item_kind": "pull"}),
        json!({"change": "comment", "body": "b", "key": "acc/o/r"}),
        json!({"change": "comment", "body": "x".repeat(MAX_BODY + 1)}),
    ] {
        assert!(
            matches!(
                Proposal::from_input(&bad, &scope),
                Err(ProposalError::Invalid(_))
            ),
            "{bad}"
        );
    }
    let elsewhere = json!({"change": "reopen", "key": "acc/o/other#1"});
    assert!(matches!(
        Proposal::from_input(&elsewhere, &scope),
        Err(ProposalError::OutOfScope(_))
    ));
    assert!(Proposal::from_input(&elsewhere, &ChatScope::All).is_ok());
    // Without a narrowed scope a target must be named.
    assert!(Proposal::from_input(&json!({"change": "reopen"}), &ChatScope::All).is_err());
}

#[tokio::test]
async fn seeing_and_previewing_a_proposal_writes_nothing() {
    let fake = Fake::default();
    let book = book_with(&[
        tool_use("t1", json!({"change": "close", "reason": "done"})),
        tool_use("t2", json!({"change": "status", "status": "blocked"})),
        tool_use("t3", json!({"change": "comment", "body": "hi"})),
    ]);
    let mapping = StatusMapping::default();
    let proposal = lock(&book).get("t2").unwrap().0.clone();
    let preview = preview(&fake, &mapping, &proposal).await.unwrap();
    assert_eq!(preview.title.as_deref(), Some("Fix it"));
    let (before, after) = (preview.before.unwrap(), preview.after.unwrap());
    assert!(before.labels.contains(&"status/in-progress".to_owned()));
    assert!(!after.labels.contains(&"status/in-progress".to_owned()));
    assert!(after.labels.contains(&"bug".to_owned()));
    assert!(after.labels.len() == 2, "{after:?}");
    for id in ["t1", "t2", "t3"] {
        assert_eq!(lock(&book).get(id).unwrap().1, &ProposalState::Pending);
    }
    assert!(fake.written().is_empty());
}

#[tokio::test]
async fn an_ok_applies_once_and_reports_the_link() {
    let fake = Fake::default();
    let book = book_with(&[tool_use("t1", json!({"change": "close", "reason": "done"}))]);
    let mapping = StatusMapping::default();
    let state = confirm(&book, "t1", &fake, &mapping, BASE).await.unwrap();
    assert_eq!(
        state,
        ProposalState::Applied {
            link: "https://forge.example/o/r/issues/7#issuecomment-9".into()
        }
    );
    assert_eq!(fake.written(), ["comment #7: done", "close #7"]);
    // A second OK (double click, second window) and a discard are refused; nothing more is written.
    assert_eq!(
        confirm(&book, "t1", &fake, &mapping, BASE).await,
        Err(Refusal::Settled)
    );
    assert_eq!(lock(&book).discard("t1"), Err(Refusal::Settled));
    // The same tool call seen again (a resumed session replays it) does not reopen it.
    lock(&book).observe(&tool_use("t1", json!({"change": "close"})));
    assert_eq!(
        confirm(&book, "t1", &fake, &mapping, BASE).await,
        Err(Refusal::Settled)
    );
    assert_eq!(fake.written().len(), 2);
}

#[tokio::test]
async fn every_change_goes_through_the_core_write_paths() {
    let fake = Fake::default();
    let book = book_with(&[
        tool_use("c", json!({"change": "comment", "body": "hi"})),
        tool_use(
            "l",
            json!({"change": "labels", "add": ["x"], "remove": ["bug"]}),
        ),
        tool_use("r", json!({"change": "reopen"})),
        tool_use(
            "n",
            json!({"change": "create_issue", "title": "New", "labels": ["x"]}),
        ),
    ]);
    let mapping = StatusMapping::default();
    for id in ["c", "l", "r", "n"] {
        let state = confirm(&book, id, &fake, &mapping, BASE).await.unwrap();
        assert!(
            matches!(state, ProposalState::Applied { .. }),
            "{id}: {state:?}"
        );
    }
    assert_eq!(
        fake.written(),
        [
            "comment #7: hi",
            "add #7: x",
            "remove #7: bug",
            "reopen #7",
            "create: New"
        ]
    );
    let created = lock(&book).get("n").unwrap().1.clone();
    assert_eq!(
        created,
        ProposalState::Applied {
            link: "https://forge.example/o/r/issues/8".into()
        }
    );
}

#[tokio::test]
async fn nothing_is_written_without_an_ok() {
    let fake = Fake::default();
    let book = book_with(&[
        tool_use("kept", json!({"change": "comment", "body": "hi"})),
        tool_use("gone", json!({"change": "reopen"})),
        tool_use("refused", json!({"change": "reopen"})),
        // Outside the chat's scope: never recorded.
        tool_use("far", json!({"change": "reopen", "key": "acc/o/other#1"})),
        // Not the propose tool.
        ChatEvent::ToolUse {
            id: "other".into(),
            name: "mcp__gitoodo__forge_issue".into(),
            input: json!({"change": "reopen"}),
        },
        // `gitoodo mcp` refused the call: forgotten.
        ChatEvent::ToolResult {
            id: "refused".into(),
            text: "bad".into(),
            is_error: true,
        },
    ]);
    let mapping = StatusMapping::default();
    lock(&book).discard("gone").unwrap();
    for (id, refusal) in [
        ("gone", Refusal::Settled),
        ("refused", Refusal::Unknown),
        ("far", Refusal::Unknown),
        ("other", Refusal::Unknown),
        ("never", Refusal::Unknown),
    ] {
        assert_eq!(
            confirm(&book, id, &fake, &mapping, BASE).await,
            Err(refusal),
            "{id}"
        );
    }
    assert_eq!(lock(&book).get("kept").unwrap().1, &ProposalState::Pending);
    assert!(fake.written().is_empty());
}

#[tokio::test]
async fn a_failure_is_shown_without_credentials_and_not_retried() {
    let fake = Fake {
        leaky_failure: true,
        ..Fake::default()
    };
    let book = book_with(&[tool_use("t1", json!({"change": "reopen"}))]);
    let mapping = StatusMapping::default();
    let state = confirm(&book, "t1", &fake, &mapping, BASE).await.unwrap();
    let ProposalState::Failed { error } = state else {
        panic!("expected a failure, got {state:?}");
    };
    assert!(!error.contains("s3cr3t"), "{error}");
    assert!(!error.contains("bot:"), "{error}");
    assert!(!error.contains("ghp_abcdefghijklmnopqrstuvwxyz"), "{error}");
    assert!(error.contains("host.example/o/r"), "{error}");
    assert_eq!(
        confirm(&book, "t1", &fake, &mapping, BASE).await,
        Err(Refusal::Settled)
    );
}

#[test]
fn userinfo_is_stripped_from_every_url() {
    assert_eq!(
        safe_text("a https://u:p@h/x and http://t@k.example?q b"),
        "a https://h/x and http://k.example?q b"
    );
    assert_eq!(safe_text("no url here"), "no url here");
}

/// A question card with one yes/no question, as a worker posts it.
fn card() -> QuestionBlock {
    let body = "<!-- gitoodo:questions v2 id=\"q1\" kind=\"worker\" -->\n\
        @me **Me**\n\
        1. Ship it? (yes/no)\n\
        <!-- /gitoodo:questions -->\n";
    crate::question::parse_questions(body).remove(0)
}

#[test]
fn answers_repo_state_and_worker_stops_are_proposals_too() {
    let scope = item_scope();
    let answer = Proposal::from_input(
        &json!({"change": "answer", "block_id": "q1",
                "answers": [{"kind": "yesno", "number": 1, "yes": true}], "free_text": " ok "}),
        &scope,
    )
    .unwrap();
    assert_eq!(answer.target(), "o/r#7");
    assert_eq!(
        answer.change,
        Change::Answer {
            block_id: "q1".into(),
            answers: vec![Answer::Yesno {
                number: 1,
                yes: true
            }],
            free_text: Some("ok".into()),
        }
    );
    assert!(!answer.change.is_local());
    let pause = Proposal::from_input(&json!({"change": "pause_repo"}), &scope).unwrap();
    assert_eq!(
        (pause.number, pause.target(), &pause.change),
        (None, "o/r".to_owned(), &Change::PauseRepo)
    );
    assert!(pause.change.is_local());
    let resume = Proposal::from_input(&json!({"change": "resume_repo"}), &scope).unwrap();
    assert_eq!(resume.change, Change::ResumeRepo);
    let stop = Proposal::from_input(&json!({"change": "stop_worker"}), &scope).unwrap();
    assert_eq!(
        (stop.target(), &stop.change),
        ("o/r#7".to_owned(), &Change::StopWorker)
    );
    assert_eq!(stop.summary(), "stop the worker of o/r#7");

    for bad in [
        json!({"change": "answer", "answers": [{"kind": "yesno", "number": 1, "yes": true}]}),
        json!({"change": "answer", "block_id": "q1"}),
        json!({"change": "answer", "block_id": "q1", "answers": [{"kind": "x"}]}),
        json!({"change": "stop_worker", "key": "acc/o/r"}),
        json!({"change": "pause_repo", "repo": "o/r"}),
    ] {
        assert!(
            matches!(
                Proposal::from_input(&bad, &scope),
                Err(ProposalError::Invalid(_))
            ),
            "{bad}"
        );
    }
    // The chat's scope binds these as well: no pausing or stopping elsewhere.
    for elsewhere in [
        json!({"change": "pause_repo", "account": "acc", "repo": "o/other"}),
        json!({"change": "stop_worker", "key": "acc/o/other#1"}),
        json!({"change": "answer", "key": "other/o/r#7", "block_id": "q1", "free_text": "x"}),
    ] {
        assert!(
            matches!(
                Proposal::from_input(&elsewhere, &scope),
                Err(ProposalError::OutOfScope(_))
            ),
            "{elsewhere}"
        );
    }
}

#[tokio::test]
async fn an_answer_is_posted_only_after_the_ok_and_only_once() {
    let fake = Fake::default();
    let book = book_with(&[tool_use(
        "a",
        json!({"change": "answer", "block_id": "q1",
               "answers": [{"kind": "yesno", "number": 1, "yes": true}]}),
    )]);
    let mapping = StatusMapping::default();
    let proposal = lock(&book).get("a").unwrap().0.clone();
    // The preview shows the exact comment; neither it nor the forge preview writes.
    let body = answer_body(&proposal, Some(&card())).unwrap();
    assert!(body.contains("gitoodo:answer"), "{body}");
    let shown = preview(&fake, &mapping, &proposal).await.unwrap();
    assert_eq!((shown.before.is_some(), shown.after), (true, None));
    assert!(answer_body(&proposal, None).is_err());
    assert!(fake.written().is_empty());
    // The forge-only path refuses an answer: it needs the open card.
    let refused = apply(&fake, &mapping, &proposal).await;
    assert!(matches!(refused, Err(AnswerError::Invalid(_))));
    assert!(fake.written().is_empty());

    let block = card();
    let state = confirm_with(&book, "a", |p| {
        let (fake, block) = (&fake, &block);
        async move {
            apply_answer(fake, &p, Some(block))
                .await
                .map_err(|e| error_text(&e))
        }
    })
    .await
    .unwrap();
    assert!(matches!(state, ProposalState::Applied { .. }), "{state:?}");
    assert_eq!(fake.written().len(), 1);
    assert!(fake.written()[0].starts_with("comment #7: "));
    let again = confirm_with(&book, "a", |_| async { Ok(String::new()) }).await;
    assert_eq!(again, Err(Refusal::Settled));
    assert_eq!(fake.written().len(), 1);
}

#[tokio::test]
async fn local_changes_run_the_callers_write_once_and_report_safe_errors() {
    let book = book_with(&[
        tool_use("p", json!({"change": "pause_repo"})),
        tool_use("s", json!({"change": "stop_worker"})),
    ]);
    let runs = Mutex::new(Vec::new());
    let state = confirm_with(&book, "p", |p| {
        runs.lock().unwrap().push(p.summary());
        async { Ok(String::new()) }
    })
    .await
    .unwrap();
    assert_eq!(
        state,
        ProposalState::Applied {
            link: String::new()
        }
    );
    let failed = confirm_with(&book, "s", |p| {
        runs.lock().unwrap().push(p.summary());
        async { Err("dispatcher at https://bot:s3cr3t@h.example said no".to_owned()) }
    })
    .await
    .unwrap();
    let ProposalState::Failed { error } = failed else {
        panic!("expected a failure, got {failed:?}");
    };
    assert!(
        !error.contains("s3cr3t") && !error.contains("bot:"),
        "{error}"
    );
    for id in ["p", "s", "never"] {
        assert!(
            confirm_with(&book, id, |_| async { Ok(String::new()) })
                .await
                .is_err()
        );
    }
    assert_eq!(
        runs.into_inner().unwrap(),
        ["pause dispatching in o/r", "stop the worker of o/r#7"]
    );
}

#[tokio::test]
async fn a_new_repository_is_a_proposal_outside_every_scope() {
    // From the chat's item scope, a repository elsewhere: the human's OK decides (#1654).
    let scope = item_scope();
    let new = Proposal::from_input(
        &json!({"change": "create_repo", "repo": " me/app ", "folder": " ~/p/app ",
                "autopilot": true}),
        &scope,
    )
    .unwrap();
    assert_eq!(
        (new.account.as_str(), new.target()),
        ("acc", "me/app".to_owned())
    );
    assert_eq!(new.number, None);
    assert_eq!(
        new.change,
        Change::CreateRepo {
            private: true,
            folder: Some("~/p/app".into()),
            autopilot: true,
        }
    );
    assert_eq!(
        new.summary(),
        "new repository me/app with the local folder ~/p/app"
    );
    let public = Proposal::from_input(
        &json!({"change": "create_repo", "account": "other", "repo": "team/sub/app",
                "private": false}),
        &ChatScope::All,
    )
    .unwrap();
    assert_eq!(
        (
            public.account.as_str(),
            public.repo.as_str(),
            &public.change
        ),
        (
            "other",
            "team/sub/app",
            &Change::CreateRepo {
                private: false,
                folder: None,
                autopilot: false
            }
        )
    );

    // Previewing names the repository and reads nothing; applying through the forge path refuses.
    let fake = Fake::default();
    let mapping = StatusMapping::default();
    let shown = preview(&fake, &mapping, &new).await.unwrap();
    assert_eq!(
        (shown.title.as_deref(), shown.before, shown.after),
        (Some("me/app"), None, None)
    );
    assert!(apply(&fake, &mapping, &new).await.is_err());
    assert!(fake.written().is_empty());

    for bad in [
        json!({"change": "create_repo"}),
        json!({"change": "create_repo", "repo": "app"}),
        json!({"change": "create_repo", "repo": "me/my app"}),
        json!({"change": "create_repo", "repo": "me/.."}),
        json!({"change": "create_repo", "repo": "me/app", "private": "yes"}),
        json!({"change": "create_repo", "repo": "me/app", "item_kind": "pull"}),
        json!({"change": "create_repo", "repo": "me/app", "folder": 7}),
    ] {
        assert!(
            matches!(
                Proposal::from_input(&bad, &ChatScope::All),
                Err(ProposalError::Invalid(_))
            ),
            "{bad}"
        );
    }
    // Without a scope account, the account must be named.
    assert!(
        Proposal::from_input(
            &json!({"change": "create_repo", "repo": "me/app"}),
            &ChatScope::All
        )
        .is_err()
    );
}
