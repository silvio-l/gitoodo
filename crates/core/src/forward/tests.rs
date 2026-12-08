use super::*;
use crate::forge::ForgeError;
use crate::model::{LabelCount, User};
use crate::orchestration::trust::Permission;
use crate::sync::questions::addressed_to_others;
use async_trait::async_trait;
use std::sync::Mutex;
use time::OffsetDateTime;

const ASKED: &str = "<!-- gitoodo:questions v2 id=\"db\" kind=\"worker\" -->\n\
    @me **Me** (answer like `1a`)\n\
    Two stores fit.\n\
    Deadline: 2026-12-01\n\
    1. Which store?\n   a) SQLite \u{2013} queryable\n   b) JSON\n   Recommendation: b\n\
    2. Ship today? (yes/no)\n   Recommendation: yes\n\
    <!-- /gitoodo:questions -->\n";

fn issue(number: u64, body: &str, assignees: &[&str]) -> Issue {
    Issue {
        repo: "o/r".into(),
        number,
        kind: IssueKind::Issue,
        title: "T".into(),
        body: body.into(),
        labels: Vec::new(),
        assignees: assignees.iter().map(|a| (*a).to_owned()).collect(),
        author: "bot".into(),
        last_commenter: None,
        comments: 0,
        open: true,
        updated_at: OffsetDateTime::UNIX_EPOCH,
        html_url: String::new(),
    }
}

fn comment(author: &str, body: &str) -> Comment {
    Comment {
        id: 1,
        author: author.into(),
        body: body.into(),
        created_at: OffsetDateTime::UNIX_EPOCH,
        html_url: String::new(),
    }
}

/// One repo; issue 1 holds the question for `me`, issues 100+ are other open questions for
/// `maik`. `writers` have write access, `members` are organisation members.
struct Fake {
    issues: Vec<Issue>,
    comments: Mutex<Vec<Comment>>,
    assignees: Mutex<Option<Vec<String>>>,
    writers: Vec<&'static str>,
    members: Vec<&'static str>,
    fail_assign: bool,
}

impl Fake {
    fn new(maik_open: u64) -> Self {
        let mut issues = vec![issue(1, ASKED, &["me", "other"])];
        for n in 0..maik_open {
            issues.push(issue(100 + n, &ASKED.replace("@me", "@maik"), &["maik"]));
        }
        Self {
            issues,
            comments: Mutex::default(),
            assignees: Mutex::default(),
            writers: vec!["maik"],
            members: vec!["orgmate"],
            fail_assign: false,
        }
    }

    fn repo() -> Repo {
        Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            size_kb: None,
            forge_id: 1,
            html_url: String::new(),
        }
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
    async fn list_issues(&self, _: &Repo, query: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
        Ok(self
            .issues
            .iter()
            .filter(|i| {
                query
                    .assignee
                    .as_ref()
                    .is_none_or(|a| i.assignees.contains(a))
            })
            .cloned()
            .collect())
    }
    async fn get_issue(&self, _: &Repo, number: u64, _: IssueKind) -> Result<Issue, ForgeError> {
        Ok(self
            .issues
            .iter()
            .find(|i| i.number == number)
            .unwrap()
            .clone())
    }
    async fn list_comments(
        &self,
        _: &Repo,
        number: u64,
        _: IssueKind,
    ) -> Result<Vec<Comment>, ForgeError> {
        Ok(if number == 1 {
            self.comments.lock().unwrap().clone()
        } else {
            Vec::new()
        })
    }
    async fn post_comment(
        &self,
        _: &Repo,
        _: u64,
        _: IssueKind,
        body: &str,
    ) -> Result<Comment, ForgeError> {
        let posted = comment("me", body);
        self.comments.lock().unwrap().push(posted.clone());
        Ok(posted)
    }
    async fn close_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<(), ForgeError> {
        unreachable!()
    }
    async fn label_counts(&self, _: &Repo, _: &[String]) -> Result<Vec<LabelCount>, ForgeError> {
        unreachable!()
    }
    async fn set_assignees(
        &self,
        _: &Repo,
        _: u64,
        _: IssueKind,
        assignees: &[String],
    ) -> Result<(), ForgeError> {
        if self.fail_assign {
            return Err(ForgeError::Forbidden {
                missing_scope: None,
            });
        }
        *self.assignees.lock().unwrap() = Some(assignees.to_vec());
        Ok(())
    }
    async fn user_permission(&self, _: &Repo, login: &str) -> Result<Permission, ForgeError> {
        Ok(if self.writers.contains(&login) {
            Permission::Write
        } else {
            Permission::Read
        })
    }
    async fn org_member(&self, _: &Repo, login: &str) -> Result<bool, ForgeError> {
        Ok(self.members.contains(&login))
    }
}

fn parsed(body: &str) -> Vec<QuestionBlock> {
    parse_questions(body)
}

#[test]
fn the_forwarded_block_keeps_the_card_with_a_new_id_and_addressee() {
    let blocks = parsed(ASKED);
    let (body, cards) = forward_comment(
        &blocks,
        &["db".into(), "db-f1".into()],
        "me",
        "maik",
        "Weitergeleitet von {from}",
    )
    .unwrap();
    assert_eq!(cards, 1);
    assert!(body.starts_with("Weitergeleitet von @me\n\n"), "{body}");
    let copy = parsed(&body).remove(0);
    assert_eq!(copy.id, "db-f2");
    assert_eq!(copy.kind, BlockKind::Worker);
    assert_eq!(copy.mention.as_deref(), Some("maik"));
    assert_eq!(copy.questions, blocks[0].questions);
    assert_eq!(copy.context, blocks[0].context);
    assert_eq!(copy.deadline.as_deref(), Some("2026-12-01"));
}

#[test]
fn only_worker_cards_addressed_to_me_are_forwarded() {
    let theirs = parsed(&ASKED.replace("@me", "@maik"));
    assert!(matches!(
        forward_comment(&theirs, &[], "me", "x", ""),
        Err(ForwardError::Nothing)
    ));
    let approval = parsed(&ASKED.replace("kind=\"worker\"", "kind=\"approval\""));
    assert!(forwardable(&approval, "me").is_empty());
    let unaddressed = parsed(
        "<!-- gitoodo:questions v2 id=\"u\" kind=\"worker\" -->\n1. Go? (yes/no)\n<!-- /gitoodo:questions -->",
    );
    assert!(forwardable(&unaddressed, "me").is_empty());
}

#[test]
fn the_note_names_the_forwarder_and_cannot_fake_a_block() {
    assert_eq!(note_line("", "me"), "Forwarded by @me");
    assert_eq!(
        note_line("<!-- gitoodo:questions --> von {from}\nx", "me"),
        "gitoodo:questions von @me x"
    );
    assert_eq!(next_id(&"x".repeat(64), &[]).chars().count(), 59);
    assert!(cap_reached(10, 10) && !cap_reached(9, 10));
    assert_eq!(clean_login(" @maik "), Some("maik".into()));
    assert_eq!(clean_login("two words"), None);
    assert_eq!(clean_login("-x"), None);
}

#[tokio::test]
async fn a_forward_answers_the_old_card_opens_the_new_one_and_assigns() {
    let fake = Fake::new(0);
    let done = forward(&fake, "o/r", 1, IssueKind::Issue, "@maik", &[], "")
        .await
        .unwrap();
    assert_eq!(
        (done.to.as_str(), done.cards, done.assigned),
        ("maik", 1, true)
    );
    assert_eq!(
        fake.assignees.lock().unwrap().as_deref(),
        Some(&["other".to_owned(), "maik".to_owned()][..])
    );
    // Per the format the old card is answered (my comment is the last one after it) and the new
    // one is open until maik comments; it is no longer a question for me.
    let comments = fake.comments.lock().unwrap().clone();
    let open = blocks_of(&fake.issues[0], &comments);
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, "db-f1");
    assert_eq!(open[0].mention.as_deref(), Some("maik"));
    assert!(addressed_to_others(&open, "me"));
    let mut answered = comments;
    answered.push(comment("maik", "1a 2 yes"));
    assert!(blocks_of(&fake.issues[0], &answered).is_empty());
}

#[tokio::test]
async fn only_trusted_people_receive_questions() {
    let fake = Fake::new(0);
    let refused = forward(&fake, "o/r", 1, IssueKind::Issue, "stranger", &[], "").await;
    assert!(matches!(refused, Err(ForwardError::NotTrusted)));
    assert!(fake.comments.lock().unwrap().is_empty());
    // Configured logins and organisation members are trusted.
    assert!(is_trusted(&fake, &Fake::repo(), &["Friend".into()], "friend").await);
    assert!(is_trusted(&fake, &Fake::repo(), &[], "orgmate").await);
    assert!(matches!(
        forward(&fake, "o/r", 1, IssueKind::Issue, "me", &[], "").await,
        Err(ForwardError::SamePerson)
    ));
    assert!(matches!(
        forward(&fake, "o/r", 1, IssueKind::Issue, "a b", &[], "").await,
        Err(ForwardError::InvalidLogin)
    ));
    let mut fake = Fake::new(0);
    fake.issues[0].assignees = vec!["stranger".into(), "me".into()];
    *fake.comments.lock().unwrap() = vec![comment("orgmate", "hi")];
    let offered = candidates(
        &fake,
        "o/r",
        1,
        IssueKind::Issue,
        &["maik".into(), "nobody".into()],
        &["friend".into()],
        &[],
    )
    .await
    .unwrap();
    assert_eq!(offered, ["friend", "maik", "orgmate"]);
}

#[tokio::test]
async fn workers_system_accounts_and_my_other_accounts_are_never_offered() {
    let mut fake = Fake::new(0);
    fake.issues[0].assignees = vec!["gitoodo-worker".into(), "me".into()];
    *fake.comments.lock().unwrap() = vec![
        comment("orgmate", "hi"),
        comment("Ghost", "deleted"),
        comment("forgejo-actions", "ci"),
        comment("helper[bot]", "app"),
    ];
    let offered = candidates(
        &fake,
        "o/r",
        1,
        IssueKind::Issue,
        &[],
        // Trusted by configuration, still no person to forward to.
        &[
            "gitoodo-worker".into(),
            "old-agent".into(),
            "ghost".into(),
            "me-too".into(),
        ],
        &["Gitoodo-Worker".into(), "old-agent".into(), "me-too".into()],
    )
    .await
    .unwrap();
    assert_eq!(offered, ["orgmate"]);
}

#[tokio::test]
async fn the_cap_stops_a_forward_to_someone_with_too_many_open_questions() {
    let fake = Fake::new(MAX_OPEN_PER_PERSON as u64);
    let refused = forward(&fake, "o/r", 1, IssueKind::Issue, "maik", &[], "").await;
    assert!(
        matches!(refused, Err(ForwardError::Cap { open: 10, cap: 10 })),
        "{refused:?}"
    );
    assert!(fake.comments.lock().unwrap().is_empty());
    let fake = Fake::new(MAX_OPEN_PER_PERSON as u64 - 1);
    assert!(
        forward(&fake, "o/r", 1, IssueKind::Issue, "maik", &[], "")
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn a_refused_assignment_still_forwards() {
    let mut fake = Fake::new(0);
    fake.fail_assign = true;
    let done = forward(&fake, "o/r", 1, IssueKind::Issue, "maik", &[], "")
        .await
        .unwrap();
    assert!(!done.assigned);
    assert_eq!(fake.comments.lock().unwrap().len(), 1);
}
