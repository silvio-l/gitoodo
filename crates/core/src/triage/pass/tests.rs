use super::*;
use crate::agent::AgentKind;
use crate::forge::ForgeAdapter;
use crate::forge::maintenance::{LabelSpec, RepoLabel};
use crate::model::{Comment, IssueEdit, IssueQuery, Repo, User};
use crate::orchestration::config::{RepoConfig, RepoState};
use crate::orchestration::trust::Permission;
use crate::triage::agent::Reply;
use async_trait::async_trait;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Memory {
    issues: Vec<ManagedIssue>,
    comments: BTreeMap<u64, Vec<Comment>>,
    labels: Vec<String>,
    closed: Vec<u64>,
    next_comment: u64,
}

#[derive(Default)]
struct Forge(Mutex<Memory>);

fn repo() -> Repo {
    Repo {
        full_name: "o/r".into(),
        owner: "o".into(),
        forge_id: 1,
        html_url: String::new(),
        size_kb: None,
    }
}

impl Forge {
    fn issue(&self, number: u64) -> Issue {
        self.0
            .lock()
            .unwrap()
            .issues
            .iter()
            .find(|i| i.issue.number == number)
            .unwrap()
            .issue
            .clone()
    }
    fn comments(&self, number: u64) -> Vec<String> {
        self.0
            .lock()
            .unwrap()
            .comments
            .get(&number)
            .map(|c| c.iter().map(|c| c.body.clone()).collect())
            .unwrap_or_default()
    }
    fn add(&self, number: u64, title: &str, body: &str, labels: &[&str], author: &str) {
        let mut m = self.0.lock().unwrap();
        m.issues.push(ManagedIssue {
            issue: Issue {
                repo: "o/r".into(),
                number,
                kind: IssueKind::Issue,
                title: title.into(),
                body: body.into(),
                labels: labels.iter().map(|l| (*l).to_owned()).collect(),
                assignees: vec![],
                author: author.into(),
                last_commenter: None,
                comments: 0,
                open: true,
                updated_at: OffsetDateTime::UNIX_EPOCH,
                html_url: String::new(),
            },
            milestone: None,
            milestone_title: None,
            created_at: OffsetDateTime::UNIX_EPOCH
                + time::Duration::seconds(i64::try_from(number).unwrap()),
            closed_at: None,
            issue_type: None,
        });
    }
    fn reply(&self, number: u64, author: &str, body: &str) {
        let mut m = self.0.lock().unwrap();
        m.next_comment += 1;
        let id = m.next_comment;
        m.comments.entry(number).or_default().push(Comment {
            id,
            author: author.into(),
            body: body.into(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        });
    }
}

#[async_trait]
impl ForgeAdapter for Forge {
    async fn current_user(&self) -> Result<User, ForgeError> {
        Ok(User {
            login: "bot".into(),
            display_name: None,
            avatar_url: None,
        })
    }
    async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
        Ok(vec![])
    }
    async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
        Ok(vec![repo()])
    }
    async fn list_issues(&self, _: &Repo, _: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .issues
            .iter()
            .map(|i| i.issue.clone())
            .collect())
    }
    async fn managed_issues(&self, _: &Repo) -> Result<Vec<ManagedIssue>, ForgeError> {
        Ok(self.0.lock().unwrap().issues.clone())
    }
    async fn get_issue(&self, _: &Repo, number: u64, _: IssueKind) -> Result<Issue, ForgeError> {
        self.0
            .lock()
            .unwrap()
            .issues
            .iter()
            .find(|i| i.issue.number == number)
            .map(|i| i.issue.clone())
            .ok_or(ForgeError::NotFound)
    }
    async fn list_comments(
        &self,
        _: &Repo,
        number: u64,
        _: IssueKind,
    ) -> Result<Vec<Comment>, ForgeError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .comments
            .get(&number)
            .cloned()
            .unwrap_or_default())
    }
    async fn post_comment(
        &self,
        _: &Repo,
        number: u64,
        _: IssueKind,
        body: &str,
    ) -> Result<Comment, ForgeError> {
        self.reply(number, "bot", body);
        Ok(self.0.lock().unwrap().comments[&number]
            .last()
            .unwrap()
            .clone())
    }
    async fn close_issue(&self, _: &Repo, number: u64, _: IssueKind) -> Result<(), ForgeError> {
        let mut m = self.0.lock().unwrap();
        m.closed.push(number);
        for i in &mut m.issues {
            if i.issue.number == number {
                i.issue.open = false;
            }
        }
        Ok(())
    }
    async fn update_issue(
        &self,
        _: &Repo,
        number: u64,
        _: IssueKind,
        edit: &IssueEdit,
    ) -> Result<Issue, ForgeError> {
        let mut m = self.0.lock().unwrap();
        let issue = &mut m
            .issues
            .iter_mut()
            .find(|i| i.issue.number == number)
            .unwrap()
            .issue;
        if let Some(body) = &edit.body {
            issue.body.clone_from(body);
        }
        Ok(issue.clone())
    }
    async fn repo_labels(&self, _: &Repo) -> Result<Vec<RepoLabel>, ForgeError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .labels
            .iter()
            .enumerate()
            .map(|(id, name)| RepoLabel {
                id: id as u64,
                spec: LabelSpec {
                    name: name.clone(),
                    color: "ededed".into(),
                    description: String::new(),
                },
            })
            .collect())
    }
    async fn put_repo_label(
        &self,
        _: &Repo,
        _: Option<&RepoLabel>,
        label: &LabelSpec,
    ) -> Result<(), ForgeError> {
        self.0.lock().unwrap().labels.push(label.name.clone());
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
        for name in labels {
            if !m.labels.contains(name) {
                return Err(ForgeError::Rejected {
                    status: 422,
                    message: format!("label {name} does not exist"),
                });
            }
        }
        let issue = &mut m
            .issues
            .iter_mut()
            .find(|i| i.issue.number == number)
            .unwrap()
            .issue;
        for name in labels {
            if !issue.labels.contains(name) {
                issue.labels.push(name.clone());
            }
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
        let issue = &mut m
            .issues
            .iter_mut()
            .find(|i| i.issue.number == number)
            .unwrap()
            .issue;
        issue.labels.retain(|l| l != label);
        Ok(())
    }
    async fn label_counts(
        &self,
        _: &Repo,
        _: &[String],
    ) -> Result<Vec<crate::model::LabelCount>, ForgeError> {
        Ok(vec![])
    }
    async fn user_permission(&self, _: &Repo, login: &str) -> Result<Permission, ForgeError> {
        Ok(match login {
            "silvio" | "human" | "bot" => Permission::Write,
            _ => Permission::Read,
        })
    }
}

/// Answers from a script, per issue number found in the prompt.
#[derive(Default)]
struct Script {
    answers: Mutex<BTreeMap<u64, Vec<String>>>,
    calls: Mutex<Vec<(AgentKind, String)>>,
    /// The system prompt of each call.
    systems: Mutex<Vec<String>>,
    installed: Vec<AgentKind>,
    codex_signed_in: bool,
    /// What an agent answers every call with instead of the script: not signed in, at its
    /// limit, …
    errors: Mutex<Vec<(AgentKind, CallError)>>,
    /// Runs once during the next call: a person acting while the model thinks.
    during: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl Script {
    fn new() -> Self {
        Self {
            installed: vec![AgentKind::ClaudeCode],
            ..Self::default()
        }
    }
    fn answer(&self, number: u64, text: &str) {
        self.answers
            .lock()
            .unwrap()
            .entry(number)
            .or_default()
            .push(text.to_owned());
    }
    fn calls(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

#[async_trait]
impl Agent for Script {
    fn installed(&self, kind: AgentKind) -> bool {
        self.installed.contains(&kind)
    }
    async fn codex_signed_in(&self) -> bool {
        self.codex_signed_in
    }
    async fn ask(
        &self,
        kind: AgentKind,
        model: &str,
        system: &str,
        user: &str,
    ) -> Result<Reply, CallError> {
        self.calls.lock().unwrap().push((kind, model.to_owned()));
        self.systems.lock().unwrap().push(system.to_owned());
        if let Some((_, err)) = self.errors.lock().unwrap().iter().find(|(k, _)| *k == kind) {
            return Err(err.clone());
        }
        if let Some(act) = self.during.lock().unwrap().take() {
            act();
        }
        let number: u64 = user
            .split("Issue #")
            .nth(1)
            .and_then(|r| r.split(' ').next())
            .and_then(|n| n.parse().ok())
            .unwrap();
        let mut answers = self.answers.lock().unwrap();
        let list = answers.get_mut(&number).ok_or(CallError::Failed)?;
        let text = if list.len() > 1 {
            list.remove(0)
        } else {
            list[0].clone()
        };
        Ok(Reply {
            text,
            usage: Usage {
                input: 1000,
                cached: 0,
                output: 100,
                cost_usd: Some(0.001),
            },
        })
    }
}

fn target(forge: &Arc<Forge>) -> Target {
    let mut config = RepoConfig::observed("a", "o/r");
    config.state = RepoState::Active;
    config.human = Some("silvio".into());
    Target {
        adapter: forge.clone(),
        repo: repo(),
        config,
        writers: Vec::new(),
        asked: None,
    }
}

fn verdict(kind: &str, priority: &str, size: &str, extra: &str) -> String {
    format!(
        r#"{{"type":"{kind}","priority":"{priority}","priority_reason":"Because.","size":"{size}","readiness":"ready"{extra}}}"#
    )
}

struct Run {
    forge: Arc<Forge>,
    agent: Script,
    dir: tempfile::TempDir,
    ai: AiConfig,
    config: Config,
    /// The repository's switch for the older issues.
    backlog: bool,
    /// The repository's own triage rules.
    repo_rules: String,
}

impl Run {
    fn new() -> Self {
        let forge = Arc::new(Forge::default());
        forge.0.lock().unwrap().labels = vec!["bug".into(), "priority:p1".into()];
        Self {
            forge,
            agent: Script::new(),
            dir: tempfile::tempdir().unwrap(),
            ai: AiConfig::default(),
            config: Config::default(),
            backlog: true,
            repo_rules: String::new(),
        }
    }
    async fn pass(&self) -> Summary {
        let mut target = target(&self.forge);
        target.config.triage_backlog = self.backlog;
        target.config.triage_rules.clone_from(&self.repo_rules);
        let ctx = Context {
            agent: &self.agent,
            ai: &self.ai,
            state_dir: self.dir.path(),
            now: time::macros::datetime!(2026-11-19 12:00 UTC),
            gate: None,
        };
        run(&target, &self.config, &ctx).await.unwrap()
    }
    fn store(&self) -> Store {
        Store::load(self.dir.path())
    }
}

#[tokio::test]
async fn the_first_pass_reads_the_backlog_without_a_call() {
    let mut r = Run::new();
    r.backlog = false;
    r.forge.add(1, "Old bug", "Something old", &[], "silvio");
    let summary = r.pass().await;
    assert_eq!(summary.baseline, 1);
    assert_eq!(r.agent.calls(), 0);
    let summary = r.pass().await;
    assert_eq!(
        summary.calls, 0,
        "with the older issues switched off the backlog is never triaged"
    );
    assert!(r.store().backlog.is_empty(), "and no progress shows");
}

#[tokio::test]
async fn a_restored_codex_login_clears_the_saved_fault_before_any_issue_is_ready() {
    let mut r = Run::new();
    let mut store = r.store();
    store.pulse.failed(FaultKind::Failing, "login:codex", 1);
    store.passed_over.insert(
        "codex".into(),
        crate::triage::store::PassedOver {
            reason: "login".into(),
            until: i64::MAX,
            ..Default::default()
        },
    );
    store.save(r.dir.path()).unwrap();
    r.pass().await;
    assert_eq!(r.store().pulse.fault, store.pulse.fault);
    assert!(r.store().passed_over.contains_key("codex"));
    r.agent.codex_signed_in = true;
    r.pass().await;
    assert!(r.store().pulse.fault.is_none());
    assert!(!r.store().passed_over.contains_key("codex"));
    assert_eq!(r.agent.calls(), 0);

    store.passed_over.get_mut("codex").unwrap().reason = "limit".into();
    assert!(store.recheck_codex_login(&r.agent).await);
    assert_eq!(store.passed_over["codex"].reason, "limit");
    store.pulse.failed(FaultKind::Failing, "model:codex", 2);
    assert!(!store.recheck_codex_login(&r.agent).await);
    assert_eq!(store.pulse.fault.unwrap().detail, "model:codex");
}

#[tokio::test]
async fn a_new_issue_is_triaged_once_and_labelled() {
    let r = Run::new();
    r.pass().await;
    r.forge.add(
        2,
        "Crash on save",
        "The app crashes when saving a file with an umlaut.",
        &[],
        "silvio",
    );
    r.agent.answer(2, &verdict("bug", "p1", "S", ""));
    let summary = r.pass().await;
    assert_eq!(summary.triaged, vec![2]);
    assert_eq!(
        r.agent.calls.lock().unwrap()[0],
        (AgentKind::ClaudeCode, "haiku".into())
    );
    let issue = r.forge.issue(2);
    assert_eq!(issue.labels, ["bug", "priority:p1", "size:s"]);
    let comments = r.forge.comments(2);
    assert_eq!(comments.len(), 1);
    assert!(
        comments[0]
            .starts_with("<details>\n<summary>Triage: bug, priority P1, size small</summary>"),
        "{}",
        comments[0]
    );
    assert!(comments[0].contains(NOTE_MARKER));
    assert!(crate::authorship::is_automated(&comments[0]));
    let record = &r.store().issues["a/o/r#2"];
    assert_eq!(record.outcome, Outcome::Triaged);
    assert_eq!(record.labels, ["bug", "priority:p1", "size:s"]);
    // Unchanged: the hash cache keeps it from a second call.
    r.pass().await;
    assert_eq!(r.agent.calls(), 1);
    // A typo fix is no substantial change either.
    {
        let mut m = r.forge.0.lock().unwrap();
        m.issues[0].issue.body = "The app crashes when saving a file with an umlaut!".into();
    }
    r.pass().await;
    assert_eq!(r.agent.calls(), 1);
}

/// The general and the repository's own rules go into the call's system prompt, the issue stays
/// in the user message, and the note says own rules applied. Without them the prompt is the
/// built-in one and the note says nothing of rules.
#[tokio::test]
async fn own_rules_go_into_the_call_and_the_note() {
    let mut r = Run::new();
    r.ai.triage.rules = "Security findings are at least p1.".into();
    r.repo_rules = "UI cosmetics p3.".into();
    r.pass().await;
    r.forge.add(
        3,
        "Audit: token in log",
        "The audit found the token in a log line.",
        &[],
        "silvio",
    );
    r.agent.answer(3, &verdict("bug", "p1", "S", ""));
    r.pass().await;
    let system = r.agent.systems.lock().unwrap()[0].clone();
    assert!(system.starts_with(&crate::triage::prompt::system_for("English")));
    assert!(
        system.contains("General rules:\n\"\"\"\nSecurity findings are at least p1.\n\"\"\""),
        "{system}"
    );
    assert!(system.contains("Rules for this repository:\n\"\"\"\nUI cosmetics p3.\n\"\"\""));
    assert!(
        !system.contains("token in a log line"),
        "the issue is no rule"
    );
    let comments = r.forge.comments(3);
    assert!(
        comments[0].contains("Own triage rules were applied.</sub>"),
        "{}",
        comments[0]
    );

    let plain = Run::new();
    plain.pass().await;
    plain
        .forge
        .add(4, "Crash", "It crashes on start.", &[], "silvio");
    plain.agent.answer(4, &verdict("bug", "p1", "S", ""));
    plain.pass().await;
    assert_eq!(
        plain.agent.systems.lock().unwrap()[0],
        crate::triage::prompt::system_for("English")
    );
    assert!(!plain.forge.comments(4)[0].contains("Own triage rules"));
}

#[tokio::test]
async fn a_ui_task_gets_area_ui_and_a_persons_ui_label_stays() {
    let r = Run::new();
    r.pass().await;
    r.forge.add(
        4,
        "Settings dialog cuts the labels",
        "In the settings dialog the long labels are cut off on narrow windows.",
        &[],
        "silvio",
    );
    r.forge.add(
        5,
        "Sidebar overlaps the list",
        "The sidebar overlaps the issue list when the window is small.",
        &["ui"],
        "silvio",
    );
    r.agent
        .answer(4, &verdict("bug", "p2", "S", r#","ui":true"#));
    r.agent
        .answer(5, &verdict("bug", "p2", "S", r#","ui":false"#));
    r.pass().await;
    assert!(
        r.forge
            .0
            .lock()
            .unwrap()
            .labels
            .contains(&"area:ui".to_owned()),
        "the missing label is created"
    );
    assert_eq!(
        r.forge.issue(4).labels,
        ["bug", "priority:p2", "size:s", "area:ui"]
    );
    let comments = r.forge.comments(4);
    assert!(comments[0].contains(" ui=true "), "{}", comments[0]);
    // The person's `ui` stays and gets no second UI label.
    let labels = r.forge.issue(5).labels;
    assert!(labels.contains(&"ui".to_owned()), "{labels:?}");
    assert!(!labels.contains(&"area:ui".to_owned()), "{labels:?}");
}

#[tokio::test]
async fn a_rewritten_issue_is_triaged_again_and_a_persons_label_wins() {
    let r = Run::new();
    r.pass().await;
    r.forge.add(
        3,
        "Crash on save",
        "The app crashes when saving a file with an umlaut in the name.",
        &[],
        "silvio",
    );
    r.agent.answer(3, &verdict("bug", "p1", "S", ""));
    r.agent.answer(3, &verdict("feature", "p2", "L", ""));
    r.pass().await;
    // A person changes the priority to p3; then the description is rewritten.
    {
        let mut m = r.forge.0.lock().unwrap();
        m.labels.push("priority:p3".into());
        let issue = &mut m.issues[0].issue;
        issue.labels.retain(|l| l != "priority:p1");
        issue.labels.push("priority:p3".into());
        issue.title = "Export reports as CSV".into();
        issue.body =
            "The report page needs an export of the table as CSV with headers and ISO dates."
                .into();
    }
    let summary = r.pass().await;
    assert_eq!(summary.triaged, vec![3]);
    let labels = r.forge.issue(3).labels;
    assert!(
        labels.contains(&"priority:p3".to_owned()),
        "the person's priority stays: {labels:?}"
    );
    assert!(!labels.contains(&"priority:p2".to_owned()));
    assert!(
        labels.contains(&"type:feature".to_owned()),
        "triage's own type is replaced: {labels:?}"
    );
    assert!(!labels.contains(&"bug".to_owned()));
    assert!(labels.contains(&"size:l".to_owned()));
}

#[tokio::test]
async fn skip_rules_hold() {
    let r = Run::new();
    r.pass().await;
    r.forge.add(
        4,
        "Follow-up",
        "Do it\n<!-- gitoodo:follow-up parent=1 -->",
        &["size:s", "priority:p2"],
        "bot",
    );
    r.forge.add(
        5,
        "Labelled",
        "A person set everything",
        &["bug", "priority:p1", "size:l"],
        "silvio",
    );
    r.forge
        .add(6, "In work", "A worker has it", &["in-progress"], "silvio");
    let summary = r.pass().await;
    assert!(summary.triaged.is_empty());
    assert_eq!(r.agent.calls(), 0);
    let store = r.store();
    assert_eq!(store.issues["a/o/r#4"].outcome, Outcome::Skipped);
    assert_eq!(store.issues["a/o/r#5"].outcome, Outcome::Skipped);
    assert!(
        !store.issues.contains_key("a/o/r#6"),
        "busy issues are looked at again later"
    );
}

#[tokio::test]
async fn the_daily_budget_stops_the_calls() {
    let mut r = Run::new();
    r.ai.triage.daily_limit = 1;
    r.pass().await;
    for n in 7..=8 {
        r.forge.add(
            n,
            &format!("Issue {n}"),
            &format!("Body of issue number {n} with words"),
            &[],
            "silvio",
        );
        r.agent.answer(n, &verdict("chore", "p3", "M", ""));
    }
    let summary = r.pass().await;
    assert_eq!(summary.triaged, vec![7]);
    assert!(summary.budget_exhausted);
    assert_eq!(r.agent.calls(), 1);
    assert!(
        !r.store().issues.contains_key("a/o/r#8"),
        "tried again on another day"
    );
}

#[tokio::test]
async fn an_agent_at_its_limit_hands_over_or_triage_waits() {
    let r = Run::new();
    r.pass().await;
    r.forge.add(
        9,
        "Bug",
        "Some body text that is long enough",
        &[],
        "silvio",
    );
    r.agent.answer(9, &verdict("bug", "p2", "M", ""));
    let mut cache = crate::orchestration::dispatch::usage::UsageCache::default();
    cache.locks.insert(
        "claude_code".into(),
        crate::orchestration::dispatch::usage::Lock {
            until: i64::MAX,
            known: true,
        },
    );
    cache.save(r.dir.path()).unwrap();
    let summary = r.pass().await;
    assert!(summary.triaged.is_empty(), "the only agent is at its limit");
    assert_eq!(r.agent.calls(), 0);
}

#[tokio::test]
async fn invalid_answers_get_one_retry_then_triage_gives_up() {
    let r = Run::new();
    r.pass().await;
    r.forge.add(
        10,
        "Bug",
        "Some body text that is long enough",
        &[],
        "silvio",
    );
    r.agent.answer(10, "not json");
    let summary = r.pass().await;
    assert_eq!(summary.failed, vec![10]);
    assert_eq!(summary.calls, 2);
    assert!(r.forge.comments(10).is_empty(), "nothing is written");
    assert_eq!(r.store().issues["a/o/r#10"].outcome, Outcome::Failed);
    r.pass().await;
    assert_eq!(r.agent.calls(), 2, "the same text is not tried again");
    // A valid answer on the retry is taken.
    r.forge.add(
        11,
        "Bug",
        "Another body text that is long enough",
        &[],
        "silvio",
    );
    r.agent.answer(11, "{}");
    r.agent.answer(11, &verdict("bug", "p2", "M", ""));
    let summary = r.pass().await;
    assert_eq!(summary.triaged, vec![11]);
}

#[tokio::test]
async fn dependencies_are_recorded_like_every_finder_does() {
    let r = Run::new();
    r.pass().await;
    r.forge
        .add(12, "Export API", "Add the export endpoint", &[], "silvio");
    r.forge.add(
        13,
        "Export button",
        "A button that calls the export endpoint",
        &[],
        "silvio",
    );
    r.agent.answer(12, &verdict("feature", "p2", "M", ""));
    r.agent.answer(
        13,
        &verdict("feature", "p2", "S", r#","depends_on":[12,99]"#),
    );
    r.pass().await;
    let issue = r.forge.issue(13);
    assert!(issue.body.ends_with("Depends on #12"), "{}", issue.body);
    assert!(
        issue.labels.contains(&"blocked".to_owned()),
        "{:?}",
        issue.labels
    );
    let comments = r.forge.comments(13);
    assert!(
        comments.iter().any(|c| c.contains("triage found")),
        "{comments:?}"
    );
    assert!(
        comments
            .iter()
            .any(|c| c.contains("Can only start after #12."))
    );
    // Its own edit of the description does not make the issue look changed.
    r.pass().await;
    assert_eq!(r.agent.calls(), 2);
}

/// #1566: the model listed technical details as "missing". Nobody is asked; the note names them
/// as the worker's decisions and the issue stays free for a worker.
#[tokio::test]
async fn missing_details_are_written_down_not_asked() {
    let r = Run::new();
    r.pass().await;
    r.forge.add(
        14,
        "Workers survive a real app update",
        "Check the update with two running workers on real machines.",
        &[],
        "silvio",
    );
    r.agent.answer(
        14,
        r#"{"type":"feature","priority":"p1","priority_reason":"Updates must not lose work.","size":"L","readiness":"needs_info","missing":["Versions of the agent CLIs to test with","Which update package to use","Transcript format for the screen is not set"],"questions":[{"question":"What information is still missing?","why":"x"}]}"#,
    );
    r.pass().await;
    let issue = r.forge.issue(14);
    assert!(!issue.labels.contains(&"needs-human".to_owned()));
    let comments = r.forge.comments(14);
    assert_eq!(comments.len(), 1, "only the note: {comments:?}");
    assert!(crate::question::parse_questions(&comments[0]).is_empty());
    assert!(comments[0].contains("The worker decides: Versions of the agent CLIs to test with"));
    assert!(comments[0].contains("readiness=ready"));
    assert!(!comments[0].contains("missing information"));
    assert!(r.store().issues["a/o/r#14"].question.is_none());
}

/// #1566 as the model asked it: whether to check the update on real Windows and macOS machines.
/// With a Windows and a macOS worker machine set up here, both checks are the workers'; the
/// issue is ready and nobody is asked. Without them the person decides.
#[tokio::test]
async fn device_checks_are_the_workers_where_a_machine_has_the_system() {
    let answer = r#"{"type":"feature","priority":"p1","priority_reason":"Updates must not lose work.","size":"L","readiness":"needs_decision","worker_decides":["Test with the current CLI versions"],"questions":[{"question":"Should the update be checked on a real Windows machine?","why":"Only a real machine shows the restart.","options":[{"label":"Yes","then":"the release waits for the check"},{"label":"No","then":"it ships unchecked there"}],"recommended":"a","device":"windows"},{"question":"Should the update also be checked on a real macOS machine?","why":"The service restarts differently there.","options":[{"label":"Yes","then":"one more check"},{"label":"No","then":"it ships unchecked there"}],"recommended":"a","device":"macos"}]}"#;
    let body = "Check the update with two running workers on real Windows and macOS machines.";
    let mut r = Run::new();
    for (name, os) in [("box-one", "windows"), ("box-two", "macos")] {
        r.config
            .hosts
            .push(crate::orchestration::config::HostConfig {
                name: name.into(),
                platform: Some(os.into()),
                ..Default::default()
            });
    }
    r.pass().await;
    r.forge
        .add(14, "Workers survive a real app update", body, &[], "silvio");
    r.agent.answer(14, answer);
    r.pass().await;
    assert!(!r.forge.issue(14).labels.contains(&"needs-human".to_owned()));
    let comments = r.forge.comments(14);
    assert_eq!(comments.len(), 1, "only the note: {comments:?}");
    assert!(comments[0].contains("readiness=ready"));
    assert!(
        comments[0].contains(
            "The worker decides: Should the update be checked on a real Windows machine?"
        )
    );
    assert!(r.store().issues["a/o/r#14"].question.is_none());

    // The dispatcher's view wins: only a Linux machine, so both checks stay questions.
    let r = Run::new();
    crate::triage::machines::save(
        r.dir.path(),
        &[crate::triage::machines::Machine {
            name: "linux-box".into(),
            os: "linux".into(),
            online: Some(true),
            agents: vec![AgentKind::ClaudeCode],
            desktop: Some(false),
        }],
    )
    .unwrap();
    r.pass().await;
    r.forge
        .add(14, "Workers survive a real app update", body, &[], "silvio");
    r.agent.answer(14, answer);
    r.pass().await;
    assert!(r.forge.issue(14).labels.contains(&"needs-human".to_owned()));
    let comments = r.forge.comments(14);
    let blocks = crate::question::parse_questions(comments.last().unwrap());
    assert_eq!(blocks[0].questions.len(), 2);
}

/// A real decision is asked with why it matters, options with consequences and the
/// recommendation; the issue waits for it.
#[tokio::test]
async fn a_decision_is_asked_with_options_and_a_recommendation() {
    let r = Run::new();
    r.pass().await;
    r.forge.add(14, "Export", "Add an export", &[], "silvio");
    r.agent.answer(
        14,
        r#"{"type":"feature","priority":"p2","priority_reason":"Asked for often.","size":"M","readiness":"needs_decision","worker_decides":["CSV with a header row"],"questions":[{"question":"Who may export?","why":"Exports hold every customer's data.","options":[{"label":"Everyone","then":"no extra step, all data leaves"},{"label":"Admins only","then":"others ask an admin"}],"recommended":"b"}]}"#,
    );
    r.pass().await;
    let issue = r.forge.issue(14);
    assert!(issue.labels.contains(&"needs-human".to_owned()));
    let comments = r.forge.comments(14);
    assert_eq!(comments.len(), 2);
    assert!(comments[0].contains("The worker decides: CSV with a header row"));
    let blocks = crate::question::parse_questions(&comments[1]);
    assert_eq!(blocks.len(), 1);
    assert!(blocks[0].id.starts_with(DECISION_ID));
    assert_eq!(blocks[0].kind, BlockKind::Clarification);
    assert!(comments[1].contains("@silvio"));
    assert!(comments[1].contains("Exports hold every customer's data."));
    assert!(comments[1].contains("b) Admins only – others ask an admin"));
    assert!(comments[1].contains("Recommendation: b"));
    assert!(r.store().issues["a/o/r#14"].question.is_some());
}

#[tokio::test]
async fn a_strangers_issue_gets_no_question_only_the_note() {
    let r = Run::new();
    r.pass().await;
    r.forge.add(15, "It is slow", "Please fix", &[], "stranger");
    r.agent.answer(
        15,
        r#"{"type":"bug","priority":"p2","priority_reason":"x","size":"M","readiness":"needs_info","missing":["Which page"]}"#,
    );
    r.pass().await;
    assert_eq!(
        r.forge.comments(15).len(),
        1,
        "the intake's approval comes first"
    );
    assert!(!r.forge.issue(15).labels.contains(&"needs-human".to_owned()));
}

fn duplicate_answer_text() -> &'static str {
    r#"{"type":"bug","priority":"p1","priority_reason":"Crashes.","size":"S","readiness":"ready","duplicate":{"of":16,"confidence":"high","summary_new":"Saving with an umlaut crashes","summary_old":"Crash when the file name has special characters","overlap":"Both crash on save with special characters","difference":"The new one names umlauts only"}}"#
}

#[tokio::test]
async fn a_duplicate_is_asked_self_contained_and_closed_on_yes() {
    let r = Run::new();
    r.pass().await;
    r.forge.add(
        16,
        "Crash with special characters",
        "Saving crashes with special characters",
        &["bug", "priority:p1", "size:m"],
        "silvio",
    );
    r.forge.add(
        17,
        "Umlaut crash",
        "Saving a file named Übung crashes",
        &[],
        "silvio",
    );
    r.agent.answer(17, duplicate_answer_text());
    r.pass().await;
    let comments = r.forge.comments(17);
    let question = comments.last().unwrap();
    let block = &crate::question::parse_questions(question)[0];
    assert!(block.id.starts_with(DUPLICATE_ID));
    assert_eq!(block.context.len(), 3);
    assert!(block.context[0].contains("#17") && block.context[0].contains("Umlaut crash"));
    assert!(
        block.context[1].contains("#16")
            && block.context[1].contains("Crash with special characters")
    );
    assert!(block.context[2].contains("Both crash on save"));
    let options = block.questions[0].options.as_ref().unwrap();
    assert_eq!(options[0].label, "Duplicate");
    assert_eq!(
        options[0].consequence.as_deref(),
        Some("close #17, refer to #16")
    );
    assert_eq!(options[1].label, "Not a duplicate");
    assert_eq!(options[2].label, "Merge");
    assert!(r.forge.issue(17).labels.contains(&"needs-human".to_owned()));
    // A stranger's answer does not count; the human's does.
    r.forge.reply(17, "stranger", "1a");
    r.pass().await;
    assert!(r.forge.issue(17).open);
    r.forge.reply(17, "silvio", "1a");
    let summary = r.pass().await;
    assert_eq!(summary.duplicates_answered, 1);
    assert!(!r.forge.issue(17).open);
    assert!(
        r.forge
            .comments(17)
            .iter()
            .any(|c| c.contains("Closed as a duplicate of #16"))
    );
}

#[tokio::test]
async fn merge_moves_the_content_to_the_older_issue() {
    let r = Run::new();
    r.pass().await;
    r.forge.add(
        16,
        "Crash with special characters",
        "Saving crashes",
        &["bug", "priority:p1", "size:m"],
        "silvio",
    );
    r.forge.add(
        17,
        "Umlaut crash",
        "Saving a file named Übung crashes",
        &[],
        "silvio",
    );
    r.agent.answer(17, duplicate_answer_text());
    r.pass().await;
    r.forge.reply(17, "silvio", "1c");
    r.pass().await;
    assert!(!r.forge.issue(17).open);
    let old = r.forge.comments(16);
    assert!(
        old.iter()
            .any(|c| c.contains("Merged from #17")
                && c.contains("> Saving a file named Übung crashes")),
        "{old:?}"
    );
}

#[tokio::test]
async fn the_question_in_german_uses_the_requested_options() {
    let new = Issue {
        repo: "o/r".into(),
        number: 9,
        kind: IssueKind::Issue,
        title: "Absturz bei Umlaut".into(),
        body: String::new(),
        labels: vec![],
        assignees: vec![],
        author: "a".into(),
        last_commenter: None,
        comments: 0,
        open: true,
        updated_at: OffsetDateTime::UNIX_EPOCH,
        html_url: String::new(),
    };
    let old = Issue {
        number: 4,
        title: "Absturz bei Sonderzeichen".into(),
        ..new.clone()
    };
    let d = Duplicate {
        of: 4,
        summary_new: "Umlaut im Namen".into(),
        summary_old: "Sonderzeichen im Namen".into(),
        overlap: "Absturz beim Speichern".into(),
        difference: "nichts".into(),
    };
    for locale in Locale::ALL {
        let spec = duplicate_spec(&new, &old, &d, "silvio", locale, 1);
        let body = render_in(&spec, BlockKind::Clarification, locale).unwrap();
        assert_eq!(
            crate::question::parse_questions(&body).len(),
            1,
            "{locale:?}"
        );
        let choose = output::Question {
            text: "Which?".into(),
            why: "It matters.".into(),
            ask: output::Ask::Choose {
                options: vec![
                    output::Choice {
                        label: "A".into(),
                        then: "a".into(),
                    },
                    output::Choice {
                        label: "B".into(),
                        then: "b".into(),
                    },
                ],
                recommended: 0,
            },
            device: None,
        };
        let value = output::Question {
            ask: output::Ask::Value("the URL".into()),
            ..choose.clone()
        };
        for questions in [
            vec![choose.clone()],
            vec![choose.clone(), value.clone(), choose],
        ] {
            let decision = decision_spec(&questions, "silvio", locale, 1);
            let body = render_in(&decision, BlockKind::Clarification, locale).unwrap();
            let [block] = crate::question::parse_questions(&body).try_into().unwrap();
            assert_eq!(block.questions.len(), questions.len(), "{locale:?}");
            assert_eq!(block.questions[0].recommended, ["a"], "{locale:?}");
        }
    }
    let spec = duplicate_spec(&new, &old, &d, "silvio", Locale::De, 1);
    let body = render_in(&spec, BlockKind::Clarification, Locale::De).unwrap();
    assert!(
        body.contains("a) Duplikat – #9 schließen, auf #4 verweisen"),
        "{body}"
    );
    assert!(body.contains("b) Kein Duplikat"));
    assert!(body.contains("c) Zusammenführen – #4 bekommt den Inhalt von #9"));
}

#[tokio::test]
async fn triage_off_or_paused_does_nothing() {
    let r = Run::new();
    let forge = r.forge.clone();
    let mut t = target(&forge);
    t.config.triage = false;
    assert!(!enabled(&t));
    t.config.triage = true;
    t.config.state = RepoState::Paused;
    assert!(!enabled(&t));
    t.config.state = RepoState::Active;
    assert!(enabled(&t));
}

#[tokio::test]
async fn the_pulse_tells_the_status_page_what_triage_does() {
    use crate::step_status::FaultKind;
    let on = vec!["a/o/r".to_owned()];
    let r = Run::new();
    r.pass().await;
    r.forge.add(
        12,
        "Bug",
        "Some body text that is long enough",
        &[],
        "silvio",
    );
    r.agent.answer(12, &verdict("bug", "p2", "M", ""));
    r.pass().await;
    let status = r.store().pulse.status(&on);
    assert_eq!(status.last_issue.as_deref(), Some("a/o/r#12"));
    assert_eq!(status.last_at, Some(1_795_089_600));
    assert_eq!((status.waiting, status.fault), (0, None));
    // A call that fails once is retried by itself; twice in a row it shows.
    r.forge.add(
        13,
        "Bug",
        "Another body text that is long enough",
        &[],
        "silvio",
    );
    r.pass().await;
    let status = r.store().pulse.status(&on);
    assert_eq!((status.waiting, status.fault), (1, None));
    // The queue in the app names the issue that waits.
    assert_eq!(
        r.store().pending.get("a/o/r").map(|p| p.issues.clone()),
        Some(vec![13])
    );
    r.pass().await;
    let fault = r.store().pulse.status(&on).fault.unwrap();
    assert_eq!(
        (fault.kind, fault.detail.as_str()),
        (FaultKind::Failing, "failed")
    );
    // Work clears it.
    r.agent.answer(13, &verdict("bug", "p2", "M", ""));
    r.pass().await;
    let status = r.store().pulse.status(&on);
    assert_eq!((status.waiting, status.fault), (0, None));
    assert!(
        r.store().pending.is_empty(),
        "nothing waits once it is triaged"
    );
}

#[tokio::test]
async fn a_valid_verdict_clears_a_prior_fault_even_when_the_issue_becomes_busy_mid_call() {
    use crate::step_status::FaultKind;
    let on = vec!["a/o/r".to_owned()];
    let r = Run::new();
    r.pass().await;
    r.forge.add(
        19,
        "Bug",
        "Some body text that is long enough to triage",
        &[],
        "silvio",
    );
    // Simulate a lingering fault from earlier failed calls (e.g. login:codex).
    let mut store = r.store();
    store.pulse.failed(FaultKind::Failing, "login:codex", 10);
    store.pulse.failed(FaultKind::Failing, "login:codex", 20);
    store.save(r.dir.path()).unwrap();
    assert!(r.store().pulse.status(&on).fault.is_some());

    // While the fallback agent computes its verdict, a worker claims the issue (`in-progress`).
    r.agent.answer(19, &verdict("bug", "p1", "S", ""));
    let forge = Arc::clone(&r.forge);
    *r.agent.during.lock().unwrap() = Some(Box::new(move || {
        let mut m = forge.0.lock().unwrap();
        if let Some(item) = m.issues.iter_mut().find(|i| i.issue.number == 19) {
            item.issue.labels.push("in-progress".into());
        }
    }));

    let summary = r.pass().await;
    assert!(
        summary.triaged.is_empty(),
        "busy issue is skipped without applying triage labels"
    );
    assert_eq!(
        r.store().pulse.status(&on).fault,
        None,
        "a successful triage verdict clears the stale agent fault"
    );
}

#[tokio::test]
async fn no_installed_agent_is_a_fault_an_agent_at_its_limit_is_not() {
    use crate::step_status::FaultKind;
    let on = vec!["a/o/r".to_owned()];
    let mut r = Run::new();
    r.pass().await;
    r.forge.add(
        14,
        "Bug",
        "Some body text that is long enough",
        &[],
        "silvio",
    );
    r.agent.installed.clear();
    r.pass().await;
    let status = r.store().pulse.status(&on);
    assert_eq!(status.waiting, 1);
    assert_eq!(status.fault.map(|f| f.kind), Some(FaultKind::NoModel));
    r.agent.installed.push(AgentKind::ClaudeCode);
    let mut cache = crate::orchestration::dispatch::usage::UsageCache::default();
    cache.locks.insert(
        "claude_code".into(),
        crate::orchestration::dispatch::usage::Lock {
            until: i64::MAX,
            known: true,
        },
    );
    cache.save(r.dir.path()).unwrap();
    let mut store = r.store();
    store.pulse.fault = None;
    store.save(r.dir.path()).unwrap();
    r.pass().await;
    let status = r.store().pulse.status(&on);
    assert_eq!((status.waiting, status.fault), (1, None));
}

fn old_issue(r: &Run, number: u64) {
    r.forge.add(
        number,
        &format!("Older issue {number}"),
        &format!("The body of the older issue number {number}, long enough to compare"),
        &[],
        "silvio",
    );
    r.agent.answer(number, &verdict("chore", "p3", "M", ""));
}

fn new_issue(r: &Run, number: u64) {
    r.forge.add(
        number,
        &format!("New issue {number}"),
        &format!("The body of the new issue number {number}, with words enough"),
        &[],
        "silvio",
    );
    r.agent.answer(number, &verdict("bug", "p2", "S", ""));
}

fn usage_at(r: &Run, percent: u8) {
    use crate::orchestration::dispatch::usage::{Saved, Snapshot, Source, UsageCache, Window};
    let mut cache = UsageCache::default();
    cache.agents.insert(
        "claude_code".into(),
        Saved {
            snapshot: Snapshot {
                five_hour: Some(Window {
                    percent,
                    resets_at: None,
                }),
                ..Snapshot::default()
            },
            updated_at: 0,
            source: Source::Oauth,
        },
    );
    cache.save(r.dir.path()).unwrap();
}

/// #1471: the issues open before triage started are worked through after the new ones, newest
/// first, a few per pass; those a person labelled count as checked without a call.
/// #2534: a worker's follow-up and a person's typed and prioritised issue without a size are
/// read once for their size alone: the size label, nothing else; one sized meanwhile is left.
/// An issue skipped before the change comes back once for its size.
#[tokio::test]
async fn an_issue_triage_skips_still_gets_its_size_and_nothing_else() {
    let r = Run::new();
    r.pass().await;
    r.forge.add(
        4,
        "Follow-up",
        "Do it\n<!-- gitoodo:follow-up parent=1 -->",
        &["gitoodo"],
        "bot",
    );
    r.forge.add(
        5,
        "Labelled",
        "A person set type and priority",
        &["bug", "priority:p1"],
        "silvio",
    );
    r.agent.answer(4, &verdict("feature", "p2", "S", ""));
    r.agent.answer(5, &verdict("feature", "p2", "S", ""));
    let summary = r.pass().await;
    assert!(summary.triaged.is_empty(), "no full triage");
    assert_eq!(r.agent.calls(), 2);
    assert_eq!(
        r.forge.issue(4).labels,
        ["gitoodo", "size:s", "priority:p2"]
    );
    assert_eq!(r.forge.issue(5).labels, ["bug", "priority:p1", "size:s"]);
    assert!(r.forge.comments(4).is_empty() && r.forge.comments(5).is_empty());
    let store = r.store();
    assert_eq!(store.issues["a/o/r#4"].outcome, Outcome::Triaged);
    r.pass().await;
    assert_eq!(r.agent.calls(), 2, "once per text");

    // Skipped before sizes were read: comes back once.
    let mut store = r.store();
    let record = store.issues.get_mut("a/o/r#5").unwrap();
    record.outcome = Outcome::Skipped;
    // A record of then holds no size: one triage set that a person removed is not set again.
    record.labels.clear();
    store.save(r.dir.path()).unwrap();
    {
        let mut forge = r.forge.0.lock().unwrap();
        let issue = forge
            .issues
            .iter_mut()
            .find(|i| i.issue.number == 5)
            .unwrap();
        issue.issue.labels = vec!["bug".into(), "priority:p1".into()];
    }
    r.agent.answer(5, &verdict("feature", "p2", "S", ""));
    r.pass().await;
    assert_eq!(r.agent.calls(), 3);
    assert_eq!(r.forge.issue(5).labels, ["bug", "priority:p1", "size:s"]);
}

/// A follow-up a worker wrote with a size but no priority (skipped before, so the queue ordered it
/// by age alone) is taken up again for its priority: that label and nothing else. One without
/// either gets both. Both wait in line while they lack them.
#[tokio::test]
async fn an_issue_triage_skips_gets_the_priority_it_lacks_and_nothing_else() {
    let r = Run::new();
    r.pass().await;
    let follow_up = "Do it\n<!-- gitoodo:follow-up parent=1 -->";
    r.forge
        .add(4, "Sized", follow_up, &["gitoodo", "size:m"], "bot");
    r.forge.add(5, "Bare", follow_up, &["gitoodo"], "bot");
    // Skipped before the change, for the text as it is.
    let mut store = r.store();
    store.issues.insert(
        "a/o/r#4".into(),
        plain(
            Fingerprint::of("Sized", follow_up),
            Outcome::Skipped,
            1,
            vec![],
        ),
    );
    store.save(r.dir.path()).unwrap();
    usage_at(&r, 100);
    r.pass().await;
    assert_eq!(r.agent.calls(), 0, "above the threshold nothing is called");
    assert_eq!(r.store().pending["a/o/r"].issues, vec![4, 5], "both wait");

    usage_at(&r, 0);
    r.agent.answer(4, &verdict("bug", "p1", "S", ""));
    r.agent.answer(5, &verdict("bug", "p2", "S", ""));
    let summary = r.pass().await;
    assert!(summary.triaged.is_empty(), "no full triage");
    assert_eq!(r.agent.calls(), 2);
    assert_eq!(
        r.forge.issue(4).labels,
        ["gitoodo", "size:m", "priority:p1"]
    );
    assert_eq!(
        r.forge.issue(5).labels,
        ["gitoodo", "size:s", "priority:p2"]
    );
    assert!(r.forge.comments(4).is_empty() && r.forge.comments(5).is_empty());
    r.pass().await;
    assert_eq!(r.agent.calls(), 2, "once per text");
    assert!(!r.store().pending.contains_key("a/o/r"), "nothing waits");
}

/// A priority a person set, in any recognised form, is never replaced: a labelled issue without
/// a size gets the size alone, one with both is not read.
#[tokio::test]
async fn a_priority_a_person_set_stays() {
    let r = Run::new();
    r.pass().await;
    r.forge.add(
        4,
        "Legacy",
        "A person set an old priority",
        &["bug", "prio:2"],
        "silvio",
    );
    r.forge.add(
        5,
        "Follow-up",
        "Do it\n<!-- gitoodo:follow-up parent=1 -->",
        &["priority:p3", "size:l"],
        "silvio",
    );
    r.agent.answer(4, &verdict("feature", "p0", "S", ""));
    r.agent.answer(5, &verdict("feature", "p0", "S", ""));
    let summary = r.pass().await;
    assert!(summary.triaged.is_empty());
    assert_eq!(r.agent.calls(), 1, "only the size of #4 was missing");
    assert_eq!(r.forge.issue(4).labels, ["bug", "prio:2", "size:s"]);
    assert_eq!(r.forge.issue(5).labels, ["priority:p3", "size:l"]);
    assert_eq!(r.store().issues["a/o/r#5"].outcome, Outcome::Skipped);
}

/// The one-time backfill: a store from before it marks every repository; there the issues read
/// before that lack a priority are labelled without the daily cap, counted in the older issues'
/// progress, and the mark goes once none is left. Without the mark the cap holds.
#[tokio::test]
async fn the_backfill_ignores_the_daily_cap_and_ends_by_itself() {
    let mut r = Run::new();
    r.ai.triage.daily_limit = 1;
    r.ai.triage.daily_limit_set = true;
    r.pass().await;
    let follow_up = "Do it\n<!-- gitoodo:follow-up parent=1 -->";
    let mut store = r.store();
    for n in 4..=9 {
        let title = format!("Follow-up {n}");
        r.forge.add(n, &title, follow_up, &["size:m"], "bot");
        r.agent.answer(n, &verdict("chore", "p2", "M", ""));
        store.issues.insert(
            format!("a/o/r#{n}"),
            plain(
                Fingerprint::of(&title, follow_up),
                Outcome::Skipped,
                1,
                vec![],
            ),
        );
    }
    // Without the mark: the cap of one call a day holds.
    let mut capped = store.clone();
    capped.save(r.dir.path()).unwrap();
    r.pass().await;
    assert_eq!(r.agent.calls(), 1, "the cap holds outside the backfill");
    // A file of before the backfill: the update marks the repository.
    store.schema = 0;
    store.save(r.dir.path()).unwrap();
    assert!(r.store().backfill.contains("a/o/r"), "set by the migration");

    let summary = r.pass().await;
    assert!(!summary.budget_exhausted);
    assert_eq!(
        r.agent.calls(),
        1 + MAX_PER_PASS,
        "#4 got its priority in the capped pass"
    );
    let store = r.store();
    assert!(store.backfill.contains("a/o/r"), "one is left");
    let progress = &store.backlog["a/o/r"];
    assert_eq!((progress.done, progress.left), (4, 1), "{progress:?}");

    r.pass().await;
    assert_eq!(r.agent.calls(), 6);
    for n in 4..=9 {
        assert!(r.forge.issue(n).labels.contains(&"priority:p2".to_owned()));
    }
    let store = r.store();
    assert!(store.backfill.is_empty(), "it ends by itself");
    assert_eq!(store.backlog["a/o/r"].left, 0);
    assert_eq!(store.schema, crate::triage::store::SCHEMA);

    // Afterwards the cap holds again.
    capped = store;
    for n in 10..=11 {
        let title = format!("Follow-up {n}");
        r.forge.add(n, &title, follow_up, &["size:m"], "bot");
        r.agent.answer(n, &verdict("chore", "p2", "M", ""));
    }
    capped.save(r.dir.path()).unwrap();
    assert!(r.pass().await.budget_exhausted);
    assert_eq!(r.agent.calls(), 6);
}

/// #2580: an issue Gitoodo wrote that waits for a person or is stuck is not read for its size:
/// the size step wrote nothing on it and read it again on every pass, six times a day, and the
/// line of waiting issues never moved, so the status page said triage was stuck.
/// An issue that had its calls for the day does not wait in line either.
#[tokio::test]
async fn a_busy_issue_gitoodo_wrote_is_not_read_for_its_size() {
    let r = Run::new();
    r.pass().await;
    for (n, status) in [(4, "needs-human"), (5, "stalled")] {
        r.forge.add(
            n,
            "Follow-up",
            "Do it\n<!-- gitoodo:follow-up parent=1 -->",
            &["gitoodo", status],
            "bot",
        );
        r.agent.answer(n, &verdict("feature", "p2", "S", ""));
    }
    for _ in 0..3 {
        r.pass().await;
    }
    assert_eq!(r.agent.calls(), 0, "no size call while busy");
    let store = r.store();
    assert!(!store.pending.contains_key("a/o/r"), "nothing waits");
    assert_eq!(store.pulse.waiting.get("a/o/r").copied(), Some(0));

    // One at its calls of the day: passed over, and not shown as waiting.
    new_issue(&r, 6);
    let mut store = r.store();
    store.spend.day = crate::triage::store::day_of(time::macros::datetime!(2026-11-19 12:00 UTC));
    store
        .spend
        .issues
        .insert("a/o/r#6".into(), crate::triage::ISSUE_CALLS_PER_DAY);
    store.save(r.dir.path()).unwrap();
    r.pass().await;
    assert_eq!(r.agent.calls(), 0);
    assert!(
        !r.store().pending.contains_key("a/o/r"),
        "a repeat holds no line"
    );
}

#[tokio::test]
async fn older_issues_are_triaged_after_the_new_ones_newest_first() {
    let r = Run::new();
    for n in 1..=3 {
        old_issue(&r, n);
    }
    r.forge.add(
        4,
        "Labelled",
        "A person set it all",
        &["bug", "priority:p1", "size:m"],
        "silvio",
    );
    assert_eq!(r.pass().await.baseline, 4);
    new_issue(&r, 10);
    let summary = r.pass().await;
    assert_eq!(
        summary.triaged,
        vec![10, 3, 2],
        "new first, then the newest older ones"
    );
    assert_eq!(summary.backlog, vec![3, 2]);
    let store = r.store();
    assert!(store.issues["a/o/r#3"].backlog);
    assert!(
        !store.issues["a/o/r#10"].backlog,
        "a new issue is no older one"
    );
    assert_eq!(store.issues["a/o/r#4"].outcome, Outcome::Skipped);
    let progress = &store.backlog["a/o/r"];
    assert_eq!((progress.done, progress.left), (3, 1));
    assert_eq!(progress.held, "");
    assert_eq!(
        r.forge.issue(3).labels,
        ["type:chore", "priority:p3", "size:m"]
    );
    let summary = r.pass().await;
    assert_eq!(summary.triaged, vec![1]);
    let progress = &r.store().backlog["a/o/r"];
    assert_eq!((progress.done, progress.left), (4, 0));
    r.pass().await;
    assert_eq!(r.agent.calls(), 4, "each issue once");
    assert!(
        r.store().pending.is_empty(),
        "older issues never crowd the queue"
    );
}

/// While new issues wait the older ones do not start.
#[tokio::test]
async fn older_issues_wait_while_new_ones_wait() {
    let r = Run::new();
    old_issue(&r, 1);
    r.pass().await;
    for n in 10..=14 {
        new_issue(&r, n);
    }
    let summary = r.pass().await;
    assert_eq!(summary.triaged, vec![10, 11, 12, 13]);
    assert_eq!(summary.backlog_held, Some(Held::NewIssues));
    let progress = &r.store().backlog["a/o/r"];
    assert_eq!((progress.done, progress.left), (0, 1));
    assert_eq!(progress.held, "new_issues");
    let summary = r.pass().await;
    assert_eq!(summary.triaged, vec![14, 1], "then both");
}

/// Triage stops where the workers do: at the user's threshold (`usage_threshold_percent`, 90 by
/// default), new and older issues alike; nothing else caps it by default.
#[tokio::test]
async fn triage_stops_at_the_usage_threshold() {
    let mut r = Run::new();
    old_issue(&r, 1);
    old_issue(&r, 2);
    old_issue(&r, 3);
    r.pass().await;
    usage_at(&r, 95);
    new_issue(&r, 10);
    let summary = r.pass().await;
    assert!(summary.triaged.is_empty(), "a new issue waits too");
    assert_eq!(summary.calls, 0);
    assert_eq!(summary.backlog_held, Some(Held::Usage));
    assert_eq!(r.store().backlog["a/o/r"].held, "usage");
    assert_eq!(r.store().pulse.fault, None, "a choice, no fault");
    assert_eq!(
        r.store().pending["a/o/r"].held,
        "usage",
        "the app says why it waits"
    );
    usage_at(&r, 50);
    let summary = r.pass().await;
    assert_eq!(summary.triaged[0], 10, "the new issue first");
    assert_eq!(summary.backlog, vec![3, 2]);
    // The pace for the time left starts with the first pass that ran.
    let progress = r.store().backlog["a/o/r"].clone();
    assert!(
        progress.since > 0 && progress.from <= progress.done,
        "{progress:?}"
    );
    // A lower threshold of the user holds them again.
    r.config.dispatch.usage_threshold_percent = 40;
    let summary = r.pass().await;
    assert_eq!(summary.backlog_held, Some(Held::Usage));
    // No agent at all: they wait for one.
    r.agent.installed.clear();
    let summary = r.pass().await;
    assert_eq!(summary.backlog_held, Some(Held::NoAgent));
    assert_eq!(r.store().backlog["a/o/r"].left, 1);
}

/// The older issues take at most three quarters of a day's calls; the rest stays for new ones.
#[tokio::test]
async fn older_issues_leave_a_reserve_for_new_ones() {
    let mut r = Run::new();
    r.ai.triage.daily_limit = 4;
    for n in 1..=5 {
        old_issue(&r, n);
    }
    r.pass().await;
    assert_eq!(r.pass().await.backlog.len(), 2);
    let summary = r.pass().await;
    assert_eq!(summary.backlog.len(), 1, "three of four calls");
    assert_eq!(summary.backlog_held, Some(Held::Budget));
    assert!(
        !summary.budget_exhausted,
        "the new issues' budget is not used up"
    );
    assert_eq!(r.store().backlog["a/o/r"].held, "", "it ran in this pass");
    assert_eq!(r.pass().await.backlog_held, Some(Held::Budget));
    assert_eq!(r.store().backlog["a/o/r"].held, "budget");
    new_issue(&r, 10);
    let summary = r.pass().await;
    assert_eq!(summary.triaged, vec![10], "the reserve takes the new issue");
    new_issue(&r, 11);
    let summary = r.pass().await;
    assert!(summary.budget_exhausted);
    assert!(summary.triaged.is_empty());
}

/// The budget runs out between the two attempts of one issue: the issue is left as it was and
/// tried again on the next day, and the used-up budget is noted once, not on every poll.
#[tokio::test]
async fn the_budget_running_out_mid_pass_leaves_the_issue_untouched() {
    let mut r = Run::new();
    r.backlog = false;
    r.ai.triage.daily_limit = 1;
    r.pass().await;
    r.forge.add(
        20,
        "Bug",
        "Some body text that is long enough",
        &[],
        "silvio",
    );
    r.agent.answer(20, "not json");
    r.agent.answer(20, &verdict("bug", "p2", "M", ""));
    let summary = r.pass().await;
    assert!(summary.budget_exhausted);
    assert_eq!(summary.calls, 1);
    assert!(r.forge.comments(20).is_empty());
    assert!(!r.store().issues.contains_key("a/o/r#20"));
    assert!(r.store().spend.exhausted.contains("a/o/r"));
    assert_eq!(
        r.store().pending["a/o/r"].issues,
        [20],
        "it still shows as waiting"
    );
}

/// A state file that cannot be written stops the calls: a call whose result is not remembered
/// would be made again, with a second note on the issue.
#[cfg(unix)]
#[tokio::test]
async fn a_disk_that_takes_no_writes_holds_the_calls() {
    use std::os::unix::fs::PermissionsExt;
    let r = Run::new();
    r.pass().await;
    new_issue(&r, 30);
    let dir = r.dir.path();
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o500)).unwrap();
    let summary = r.pass().await;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(r.agent.calls(), 0, "no call without a store that keeps it");
    assert!(summary.triaged.is_empty());
    let summary = r.pass().await;
    assert_eq!(
        summary.triaged,
        vec![30],
        "it goes on once the disk takes writes"
    );
    r.pass().await;
    assert_eq!(r.forge.comments(30).len(), 1, "one note, not two");
}

/// A save that fails after a call keeps the result in the process: the next pass goes on from
/// it and does not triage the issue a second time.
#[tokio::test]
async fn a_result_the_disk_did_not_take_is_not_triaged_twice() {
    let r = Run::new();
    r.pass().await;
    new_issue(&r, 31);
    let mut store = r.store();
    store.pulse.last_issue = Some("a/o/r#31".into());
    store.issues.insert(
        "a/o/r#31".into(),
        plain(
            Fingerprint::of(&r.forge.issue(31).title, &r.forge.issue(31).body),
            Outcome::Triaged,
            0,
            Vec::new(),
        ),
    );
    // What a failed save leaves behind: the newer store in memory, the older file on disk.
    unsaved().insert(r.dir.path().to_path_buf(), store);
    let summary = r.pass().await;
    assert!(summary.triaged.is_empty());
    assert_eq!(r.agent.calls(), 0);
    assert!(
        !unsaved().contains_key(r.dir.path()),
        "written once the disk takes it"
    );
    assert_eq!(r.store().issues["a/o/r#31"].outcome, Outcome::Triaged);
}

/// A person rewrites the issue while its call runs: nothing is written from the answer to the
/// old text; the new text is triaged on the next pass.
#[tokio::test]
async fn an_issue_rewritten_during_its_call_is_triaged_again() {
    let r = Run::new();
    r.pass().await;
    new_issue(&r, 40);
    let forge = r.forge.clone();
    *r.agent.during.lock().unwrap() = Some(Box::new(move || {
        let mut m = forge.0.lock().unwrap();
        let issue = &mut m
            .issues
            .iter_mut()
            .find(|i| i.issue.number == 40)
            .unwrap()
            .issue;
        issue.title = "Export reports as CSV".into();
        issue.body =
            "The report page needs an export of the table as CSV with headers and ISO dates."
                .into();
    }));
    let summary = r.pass().await;
    assert!(summary.triaged.is_empty());
    assert!(r.forge.comments(40).is_empty(), "nothing from the old text");
    assert!(r.forge.issue(40).labels.is_empty());
    let summary = r.pass().await;
    assert_eq!(summary.triaged, vec![40]);
    assert_eq!(r.forge.comments(40).len(), 1);
}

/// A person sets a priority while the call runs: theirs wins, triage sets only the rest.
#[tokio::test]
async fn a_label_a_person_sets_during_the_call_wins() {
    let r = Run::new();
    r.pass().await;
    r.forge.add(
        41,
        "Crash on save",
        "The app crashes when saving a file with an umlaut.",
        &[],
        "silvio",
    );
    r.agent.answer(41, &verdict("bug", "p1", "S", ""));
    let forge = r.forge.clone();
    *r.agent.during.lock().unwrap() = Some(Box::new(move || {
        let mut m = forge.0.lock().unwrap();
        m.labels.push("priority:p3".into());
        let issue = &mut m
            .issues
            .iter_mut()
            .find(|i| i.issue.number == 41)
            .unwrap()
            .issue;
        issue.labels.push("priority:p3".into());
    }));
    let summary = r.pass().await;
    assert_eq!(summary.triaged, vec![41]);
    let labels = r.forge.issue(41).labels;
    assert!(labels.contains(&"priority:p3".to_owned()), "{labels:?}");
    assert!(!labels.contains(&"priority:p1".to_owned()), "{labels:?}");
    assert!(labels.contains(&"bug".to_owned()), "{labels:?}");
    let record = &r.store().issues["a/o/r#41"];
    assert!(
        !record.labels.iter().any(|l| l.starts_with("priority")),
        "the person's label is not triage's: {:?}",
        record.labels
    );
}

/// The status names the issue a call runs on, the day's budget per repository and how far the
/// older issues got; the next day starts from zero.
#[tokio::test]
async fn the_status_tells_the_budget_and_the_older_issues() {
    let mut r = Run::new();
    r.ai.triage.daily_limit = 4;
    old_issue(&r, 1);
    old_issue(&r, 2);
    r.pass().await;
    r.pass().await;
    let mut config = Config::default();
    let mut rule = RepoConfig::observed("a", "o/r");
    rule.state = RepoState::Active;
    config.repos.push(rule);
    let now = time::macros::datetime!(2026-11-19 12:00 UTC);
    let status = crate::triage::status(r.dir.path(), &config, &r.ai.triage, now);
    let detail = status.triage.unwrap();
    assert_eq!(
        detail.resets_at,
        time::macros::datetime!(2026-11-20 0:00 UTC).unix_timestamp()
    );
    let repo = &detail.repos[0];
    assert_eq!(
        (repo.repo.as_str(), repo.used, repo.limit),
        ("a/o/r", 2, Some(4))
    );
    assert!(!repo.exhausted);
    let backlog = repo.backlog.as_ref().unwrap();
    assert_eq!((backlog.done, backlog.left), (2, 0));
    let call =
        crate::system_slots::TriageCall::start_on(r.dir.path(), now.unix_timestamp(), "a/o/r#9");
    let status = crate::triage::status(r.dir.path(), &config, &r.ai.triage, now);
    assert_eq!(status.current.as_deref(), Some("a/o/r#9"));
    drop(call);
    let tomorrow = time::macros::datetime!(2026-11-20 0:01 UTC);
    let status = crate::triage::status(r.dir.path(), &config, &r.ai.triage, tomorrow);
    assert_eq!(status.triage.unwrap().repos[0].used, 0);
    // Switched off the older issues show no progress; triage off shows no detail.
    config.repos[0].triage_backlog = false;
    let status = crate::triage::status(r.dir.path(), &config, &r.ai.triage, now);
    assert_eq!(status.triage.unwrap().repos[0].backlog, None);
    config.repos[0].triage = false;
    assert_eq!(
        crate::triage::status(r.dir.path(), &config, &r.ai.triage, now).triage,
        None
    );
}

/// An agent that takes a while and counts the calls running at once.
struct Slow {
    inner: Script,
    running: std::sync::atomic::AtomicUsize,
    most: std::sync::atomic::AtomicUsize,
}

#[async_trait]
impl Agent for Slow {
    fn installed(&self, kind: AgentKind) -> bool {
        self.inner.installed(kind)
    }
    async fn ask(
        &self,
        kind: AgentKind,
        model: &str,
        system: &str,
        user: &str,
    ) -> Result<Reply, CallError> {
        use std::sync::atomic::Ordering;
        let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
        self.most.fetch_max(now, Ordering::SeqCst);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        self.running.fetch_sub(1, Ordering::SeqCst);
        self.inner.ask(kind, model, system, user).await
    }
}

/// #1471: passes of two repositories (two accounts' polls at once) share one state file and run
/// one after the other: one call at a time, and neither pass loses what the other wrote. No
/// worker slot is asked for; triage runs whatever the workers do.
#[tokio::test]
async fn passes_run_one_at_a_time_and_lose_nothing() {
    let r = Run::new();
    let other = Arc::new(Forge::default());
    let agent = Slow {
        inner: Script::new(),
        running: std::sync::atomic::AtomicUsize::new(0),
        most: std::sync::atomic::AtomicUsize::new(0),
    };
    let first = target(&r.forge);
    let mut second = target(&other);
    second.config.full_name = "o/s".into();
    second.repo.full_name = "o/s".into();
    let ctx = Context {
        agent: &agent,
        ai: &r.ai,
        state_dir: r.dir.path(),
        now: time::macros::datetime!(2026-11-19 12:00 UTC),
        gate: None,
    };
    run(&first, &r.config, &ctx).await.unwrap();
    run(&second, &r.config, &ctx).await.unwrap();
    for (forge, base) in [(&r.forge, 50), (&other, 60)] {
        for n in base..base + 3 {
            forge.add(
                n,
                &format!("Issue {n}"),
                &format!("Body of issue number {n} with words enough"),
                &[],
                "silvio",
            );
            agent.inner.answer(n, &verdict("bug", "p2", "M", ""));
        }
    }
    let (a, b) = tokio::join!(run(&first, &r.config, &ctx), run(&second, &r.config, &ctx));
    assert_eq!(a.unwrap().triaged.len(), 3);
    assert_eq!(b.unwrap().triaged.len(), 3);
    assert_eq!(
        agent.most.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "one call at a time"
    );
    let store = r.store();
    for key in ["a/o/r#50", "a/o/r#52", "a/o/s#60", "a/o/s#62"] {
        assert_eq!(store.issues[key].outcome, Outcome::Triaged, "{key}");
    }
    assert_eq!(store.spend.accounts["a"], 6);
}

#[test]
fn the_note_is_well_formed_markup_in_every_language() {
    let verdict = Verdict {
        kind: output::Kind::Bug,
        priority: 2,
        reason: "Saving fails".into(),
        size: output::Size::M,
        ui: false,
        depends_on: vec![],
        duplicate: None,
        readiness: Readiness::Ready,
        worker_decides: vec!["Test with the current versions".into()],
    };
    for locale in Locale::ALL {
        let body = note(&verdict, &["type:bug".into()], &[], locale, false);
        // Each tag stands as its own block, so the forge never shows one as text (#1403).
        assert!(body.starts_with("<details>\n<summary>"), "{locale:?}");
        assert!(body.contains("</summary>\n\n"), "{locale:?}");
        assert!(body.contains("</sub>\n\n</details>\n\n"), "{locale:?}");
        assert!(body.contains(NOTE_MARKER), "{locale:?}");
        assert!(crate::authorship::is_automated(&body), "{locale:?}");
    }
    // German forge texts say "du", as the app does.
    let de = note(&verdict, &[], &[], Locale::De, false);
    assert!(de.contains(" du ") && !de.contains(" Ihre "), "{de}");
    assert!(!de.contains("Triage-Regeln"), "{de}");
    // Own rules in the call: the footer says so, in the forge's language.
    let own = note(&verdict, &[], &[], Locale::De, true);
    assert!(
        own.contains("Wahl. Eigene Triage-Regeln wurden angewendet.</sub>"),
        "{own}"
    );
    // A report names its own type in every language.
    let report = Verdict {
        kind: output::Kind::Report,
        ..verdict
    };
    let en = note(&report, &[], &[], Locale::En, false);
    assert!(en.contains("Triage: result report"), "{en}");
    let de = note(&report, &[], &[], Locale::De, false);
    assert!(de.contains("Ergebnisbericht"), "{de}");
    for locale in Locale::ALL {
        let kinds = crate::triage::texts::texts(locale).kinds;
        assert!(!kinds[5].is_empty() && kinds[5] != kinds[4], "{locale:?}");
    }
}

/// Triage with Codex or Gemini as the only agent (#1407): the call runs on the agent's smallest
/// model and its answer sets the same labels as Claude Code's.
#[tokio::test]
async fn codex_or_gemini_alone_triage_on_their_smallest_model() {
    for (kind, model) in [
        (AgentKind::Codex, "gpt-6-luna"),
        (AgentKind::Gemini, "flash-lite"),
    ] {
        let mut r = Run::new();
        r.agent.installed = vec![kind];
        r.pass().await;
        r.forge.add(
            2,
            "Crash on save",
            "The app crashes on save.",
            &[],
            "silvio",
        );
        r.agent.answer(2, &verdict("bug", "p1", "S", ""));
        let summary = r.pass().await;
        assert_eq!(summary.triaged, vec![2], "{kind:?}");
        assert_eq!(r.agent.calls.lock().unwrap()[0], (kind, model.into()));
        assert_eq!(r.forge.issue(2).labels, ["bug", "priority:p1", "size:s"]);
    }
}

/// The workers' agent is not signed in: triage passes it over and the next installed agent
/// answers, in the same pass; the passed-over agent is not called again for every issue.
#[tokio::test]
async fn an_agent_that_is_not_signed_in_hands_over_to_the_next() {
    let mut r = Run::new();
    r.agent.installed = vec![AgentKind::ClaudeCode, AgentKind::Codex];
    r.agent
        .errors
        .lock()
        .unwrap()
        .push((AgentKind::ClaudeCode, CallError::SignedOut));
    r.pass().await;
    r.forge.add(
        2,
        "Bug",
        "Some body text that is long enough",
        &[],
        "silvio",
    );
    r.forge.add(
        3,
        "Bug",
        "Another body text that is long enough",
        &[],
        "silvio",
    );
    r.agent.answer(2, &verdict("bug", "p2", "M", ""));
    r.agent.answer(3, &verdict("bug", "p2", "M", ""));
    let summary = r.pass().await;
    assert_eq!(summary.triaged, vec![2, 3]);
    let calls: Vec<AgentKind> = r.agent.calls.lock().unwrap().iter().map(|c| c.0).collect();
    assert_eq!(
        calls,
        [AgentKind::ClaudeCode, AgentKind::Codex, AgentKind::Codex]
    );
    let store = r.store();
    let over = &store.passed_over["claude_code"];
    assert_eq!(over.reason, "login");
    assert!(store.pulse.fault.is_none(), "another agent did the work");
}

/// The only agent is not signed in, has no such model or a CLI too old: no further call until
/// its retry time, and the status page names the cause and the agent.
#[tokio::test]
async fn the_only_agent_that_cannot_answer_is_reported() {
    use crate::step_status::FaultKind;
    let on = vec!["a/o/r".to_owned()];
    for (err, detail) in [
        (CallError::SignedOut, "login:gemini"),
        (CallError::Model, "model:gemini"),
        (CallError::Unsupported, "unsupported:gemini"),
    ] {
        let mut r = Run::new();
        r.agent.installed = vec![AgentKind::Gemini];
        r.agent
            .errors
            .lock()
            .unwrap()
            .push((AgentKind::Gemini, err));
        r.pass().await;
        r.forge.add(
            2,
            "Bug",
            "Some body text that is long enough",
            &[],
            "silvio",
        );
        r.agent.answer(2, &verdict("bug", "p2", "M", ""));
        r.pass().await;
        r.pass().await;
        assert_eq!(
            r.agent.calls(),
            1,
            "{detail}: passed over, not called again"
        );
        let status = r.store().pulse.status(&on);
        let fault = status.fault.expect(detail);
        assert_eq!(
            (fault.kind, fault.detail.as_str()),
            (FaultKind::Failing, detail)
        );
        assert_eq!(status.waiting, 1);
    }
}

/// Another triage model chosen in the settings is tried at once after an unknown model.
#[tokio::test]
async fn another_model_is_tried_at_once() {
    let mut r = Run::new();
    r.agent.installed = vec![AgentKind::Codex];
    r.agent
        .errors
        .lock()
        .unwrap()
        .push((AgentKind::Codex, CallError::Model));
    r.pass().await;
    r.forge.add(
        2,
        "Bug",
        "Some body text that is long enough",
        &[],
        "silvio",
    );
    r.agent.answer(2, &verdict("bug", "p2", "M", ""));
    r.pass().await;
    assert_eq!(r.agent.calls(), 1);
    r.agent.errors.lock().unwrap().clear();
    r.ai.triage.models.codex = "gpt-5.6-luna".into();
    let summary = r.pass().await;
    assert_eq!(summary.triaged, vec![2]);
    assert_eq!(
        r.agent.calls.lock().unwrap()[1],
        (AgentKind::Codex, "gpt-5.6-luna".into())
    );
}

/// An agent at its limit (Gemini reports none ahead) waits until its reset without a fault:
/// it comes back by itself, as one at its limit in the usage cache does.
#[tokio::test]
async fn an_agent_whose_call_hit_its_limit_waits_without_a_fault() {
    let on = vec!["a/o/r".to_owned()];
    let mut r = Run::new();
    r.agent.installed = vec![AgentKind::Gemini];
    let now = time::macros::datetime!(2026-11-19 12:00 UTC).unix_timestamp();
    r.agent.errors.lock().unwrap().push((
        AgentKind::Gemini,
        CallError::Limit {
            until: Some(now + 7_200),
        },
    ));
    r.pass().await;
    r.forge.add(
        2,
        "Bug",
        "Some body text that is long enough",
        &[],
        "silvio",
    );
    r.agent.answer(2, &verdict("bug", "p2", "M", ""));
    r.pass().await;
    r.pass().await;
    assert_eq!(r.agent.calls(), 1);
    let store = r.store();
    assert_eq!(store.passed_over["gemini"].until, now + 7_200);
    assert_eq!(store.pending["a/o/r"].held, "usage");
    let status = store.pulse.status(&on);
    assert_eq!((status.waiting, status.fault), (1, None));
}

/// A failure of one call (a timeout, an unknown error) passes no agent over: the pass stops and
/// the issue comes again on the next poll.
#[tokio::test]
async fn a_failed_call_passes_no_agent_over() {
    let mut r = Run::new();
    r.agent.installed = vec![AgentKind::Codex, AgentKind::Gemini];
    r.agent
        .errors
        .lock()
        .unwrap()
        .push((AgentKind::Codex, CallError::Timeout));
    r.ai.agents.orchestrator = AgentKind::Codex;
    r.pass().await;
    r.forge.add(
        2,
        "Bug",
        "Some body text that is long enough",
        &[],
        "silvio",
    );
    r.agent.answer(2, &verdict("bug", "p2", "M", ""));
    let summary = r.pass().await;
    assert!(summary.triaged.is_empty());
    assert_eq!(r.agent.calls(), 1);
    assert!(r.store().passed_over.is_empty());
}

/// #2269: when the orchestrator's agent cannot triage, an agent with a share of the worker
/// distribution stands in before one the user gave none.
#[tokio::test]
async fn the_stand_in_agent_has_a_share_of_the_workers() {
    let mut r = Run::new();
    r.agent.installed = vec![AgentKind::ClaudeCode, AgentKind::Codex, AgentKind::Gemini];
    r.config.dispatch.worker_pool = Some(crate::orchestration::dispatch::pool::WorkerPool {
        codex_percent: 0,
        gemini_percent: 100,
        ..crate::orchestration::dispatch::pool::WorkerPool::default()
    });
    r.agent
        .errors
        .lock()
        .unwrap()
        .push((AgentKind::ClaudeCode, CallError::SignedOut));
    r.pass().await;
    r.forge.add(
        2,
        "Bug",
        "Some body text that is long enough",
        &[],
        "silvio",
    );
    r.agent.answer(2, &verdict("bug", "p2", "M", ""));
    let summary = r.pass().await;
    assert_eq!(summary.triaged, vec![2]);
    let calls: Vec<AgentKind> = r.agent.calls.lock().unwrap().iter().map(|c| c.0).collect();
    assert_eq!(calls, [AgentKind::ClaudeCode, AgentKind::Gemini]);
}
