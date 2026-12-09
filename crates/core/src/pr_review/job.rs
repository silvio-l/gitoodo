//! One review of one pull request head from start to end: an already merged or closed pull
//! request is skipped, a diff that did not change in content takes the last result without a
//! worktree checkout, and any other sets the status check to "running", runs the review, sets it
//! against the last one, publishes it and stores the record.

use super::Settings;
use super::checkout;
use super::diff::{self, Diff};
use super::findings::reconcile;
use super::prompt::{MAX_DIFF_BYTES, Subject};
use super::publish::{self, Publish};
use super::report::{Failure, StatusOf};
use super::rerun;
use super::run::{self, Job, Reviewer};
use super::store::{self, Outcome, Record, Spent, Usage};
use crate::agent::AgentKind;
use crate::forge::ForgeAdapter;
use crate::forge_language::Locale;
use crate::model::{PullState, Repo};
use crate::repository_instructions;
use crate::token_git::Credentials;
use std::path::Path;

/// Everything one review needs.
pub struct Request<'a> {
    /// The issue's key (`<account>/<owner/repo>#n`).
    pub key: &'a str,
    pub repo: &'a Repo,
    pub pull: u64,
    /// The issue's title, as data for the prompt.
    pub title: &'a str,
    pub body: &'a str,
    /// The repository's clone on this computer.
    pub clone: &'a Path,
    /// The remote address (no token in it).
    pub url: &'a str,
    pub branch: &'a str,
    /// The head the forge reported.
    pub head: &'a str,
    pub credentials: Credentials<'a>,
    pub settings: &'a Settings,
    pub kind: AgentKind,
    pub model: &'a str,
    pub locale: Locale,
    pub state_dir: &'a Path,
    /// Maximum concurrent agent calls this review may run (respects `dispatch.max_workers`).
    pub max_parallel: usize,
}

/// What a job did, for the log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Done {
    /// The agent reviewed the head.
    Reviewed,
    /// The diff did not change in content: the last result holds for the new head.
    Unchanged,
    /// The pull request is already merged or closed: no review ran.
    Closed,
    /// The forge state could not be read. The dispatcher can retry.
    Deferred,
    /// The review could not run.
    Failed(Failure),
}

/// Runs the review of `req` and stores its record; the record and what happened come back.
pub async fn run(
    adapter: &dyn ForgeAdapter,
    reviewer: &dyn Reviewer,
    req: &Request<'_>,
    now: i64,
) -> (Record, Done) {
    let level = req.settings.level;
    let earlier = store::get(req.state_dir, req.key).filter(|r| r.pull == req.pull);
    if let Some(done) = skip_unless_open(adapter, req, &earlier, now, "before checkout").await {
        return done;
    }
    let base = match adapter.pull_base_branch(req.repo, req.pull).await {
        Ok(base) if !base.is_empty() => base,
        result => {
            tracing::warn!(event = "review.base_unavailable", issue = %req.key, ?result, "deferring review until the pull request base is available");
            return (
                earlier.unwrap_or_else(|| Record::new(req.pull, level, now)),
                Done::Deferred,
            );
        }
    };
    // A person asked to review this head again (#2386): the last result does not answer it.
    let forced = rerun::pending(req.state_dir, req.key, req.head);
    let unchanged_record = earlier.clone().filter(|r| {
        !forced && r.outcome == Outcome::Reviewed && r.level == level && !r.fingerprint.is_empty()
    });
    let expected_fp = unchanged_record.as_ref().map(|r| r.fingerprint.as_str());
    let prepared = checkout::prepare_if_changed(
        req.clone,
        req.url,
        (&base, req.branch, req.head),
        req.credentials,
        expected_fp,
    )
    .await;
    // Closing a PR while fetching can race with every preparation outcome, including success.
    if let Some(done) =
        skip_unless_open(adapter, req, &earlier, now, "while preparing checkout").await
    {
        if let Ok(checkout::Prepared::Ready(checkout)) = prepared {
            checkout.remove().await;
        }
        return done;
    }
    if forced {
        take_forced(req, now);
    }
    let checkout = match prepared {
        Ok(checkout::Prepared::Unchanged) => {
            return match unchanged_record {
                Some(record) => unchanged(adapter, req, record, now).await,
                None => failed(adapter, req, earlier, (Failure::Checkout, None), now).await,
            };
        }
        Ok(checkout::Prepared::Ready(checkout)) => checkout,
        Err(err) => {
            tracing::warn!(event = "review.checkout_failed", issue = %req.key, error = %err, "the review checkout could not be prepared");
            return failed(adapter, req, earlier, (Failure::Checkout, None), now).await;
        }
    };
    let guidance = match review_guidance(adapter, req, &checkout.base_head).await {
        Ok(guidance) => guidance,
        Err(error) => {
            checkout.remove().await;
            tracing::warn!(event = "review.guidance_failed", issue = %req.key, %error, "the repository guidance could not be loaded");
            return failed(adapter, req, earlier, (Failure::Checkout, None), now).await;
        }
    };
    let fingerprint = diff::fingerprint(&checkout.diff);
    publish::set_status(
        adapter,
        req.repo,
        req.head,
        (StatusOf::Running(level), req.locale),
        "",
    )
    .await;
    let (text, cut) = diff::clip(&checkout.diff, MAX_DIFF_BYTES);
    let parsed = Diff::parse(&checkout.diff);
    let subject = Subject {
        repo: req.repo.full_name.clone(),
        pull: req.pull,
        title: req.title.to_owned(),
        body: req.body.chars().take(16000).collect(),
        base: base.clone(),
        diff: text,
        cut,
        instructions: checkout.instructions.clone(),
        repository_guidance: guidance,
        language: req.locale.english_name().to_owned(),
    };
    // The person's reference documents: the glossary and those the pull request names in full.
    let knowledge = crate::knowledge::prompt_section_here(&[req.title, req.body]);
    let started = std::time::Instant::now();
    let ran = run::review(
        reviewer,
        Job {
            kind: req.kind,
            model: req.model,
            level,
            subject: &subject,
            diff: &parsed,
            dir: &checkout.dir,
            max_parallel: req.max_parallel,
            knowledge: &knowledge,
        },
    )
    .await;
    let secs = started.elapsed().as_secs();
    checkout.remove().await;
    let usage = |spent: Spent, failed: bool| Usage {
        at: now,
        secs,
        head: req.head.to_owned(),
        level,
        forced,
        failed,
        spent,
    };
    let ran = match ran {
        Ok(ran) => ran,
        Err((failure, spent)) => {
            let used = (spent.calls > 0).then(|| usage(spent, true));
            return failed(adapter, req, earlier, (failure, used), now).await;
        }
    };
    let this = usage(ran.spent, false);
    finish_reviewed(
        adapter,
        req,
        earlier,
        (&base, fingerprint, cut, &parsed),
        (ran, this),
        now,
    )
    .await
}

async fn review_guidance(
    adapter: &dyn ForgeAdapter,
    req: &Request<'_>,
    base: &str,
) -> Result<String, crate::forge::ForgeError> {
    let copy =
        repository_instructions::verified_working_copy(adapter, req.repo, req.clone.into()).await?;
    let instructions =
        repository_instructions::at_commit(adapter, req.repo, Some(base), copy.as_ref()).await?;
    Ok(instructions.prompt(req.locale))
}

/// Reconciles, publishes, logs and stores a completed review run.
async fn finish_reviewed(
    adapter: &dyn ForgeAdapter,
    req: &Request<'_>,
    earlier: Option<Record>,
    (base, fingerprint, cut, parsed): (&str, String, bool, &Diff),
    (ran, this): (run::Ran, Usage),
    now: i64,
) -> (Record, Done) {
    let level = req.settings.level;
    let mut record = earlier.unwrap_or_else(|| Record::new(req.pull, level, now));
    let mut result = reconcile(ran.confirmed, &record.findings, parsed);
    let published = publish::publish(
        adapter,
        &Publish {
            repo: req.repo,
            pull: req.pull,
            head: req.head,
            base,
            level,
            cut,
            locale: req.locale,
            summary: record.summary,
            handed: &record.handed,
            usage: Some(&this),
        },
        &mut result,
    )
    .await;
    if published.summary.is_some() {
        record.summary = published.summary;
    }
    if !published.summary_url.is_empty() {
        record.summary_url = published.summary_url;
    }
    record.head = req.head.to_owned();
    record.fingerprint = fingerprint;
    record.level = level;
    record.outcome = Outcome::Reviewed;
    record.findings = result.findings;
    // A new state was reviewed: what is still there goes to the worker again.
    record.handed.clear();
    record.tries = 0;
    record.runs += 1;
    record.spent.absorb(&ran.spent);
    record.last = Some(this.clone());
    record.at = now;
    let (forced, secs) = (this.forced, this.secs);
    log_usage(req, this);
    publish::set_status(
        adapter,
        req.repo,
        req.head,
        (StatusOf::Done(&record.findings), req.locale),
        &record.summary_url,
    )
    .await;
    log_done(
        req,
        &record,
        DoneLog {
            candidates: ran.candidates,
            refuted: ran.refuted,
            resolved: result.resolved.len(),
            placed: published.placed,
            forced,
            secs,
            spent: &ran.spent,
        },
    );
    store_record(req, record.clone());
    (record, Done::Reviewed)
}

struct DoneLog<'a> {
    candidates: usize,
    refuted: usize,
    resolved: usize,
    placed: usize,
    forced: bool,
    secs: u64,
    spent: &'a Spent,
}

fn log_done(req: &Request<'_>, record: &Record, done: DoneLog<'_>) {
    let model = if req.model.trim().is_empty() {
        "default"
    } else {
        req.model
    };
    tracing::info!(
        event = "review.done",
        issue = %req.key,
        pull = req.pull,
        agent = req.kind.id(),
        model,
        level = ?record.level,
        candidates = done.candidates,
        refuted = done.refuted,
        findings = record.findings.len(),
        important = super::findings::important(&record.findings),
        resolved = done.resolved,
        placed = done.placed,
        forced = done.forced,
        secs = done.secs,
        calls = done.spent.calls,
        input_tokens = done.spent.input,
        output_tokens = done.spent.output,
        cost_usd = done.spent.cost(),
        "the pull request review finished"
    );
}

/// Skip closed pulls and defer on transient state errors without writing a review record.
async fn skip_unless_open(
    adapter: &dyn ForgeAdapter,
    req: &Request<'_>,
    earlier: &Option<Record>,
    now: i64,
    phase: &str,
) -> Option<(Record, Done)> {
    let done = match adapter.pull_state(req.repo, req.pull).await {
        Ok(PullState::Open) => return None,
        Ok(state) => {
            tracing::info!(event = "review.skipped_closed", issue = %req.key, pull = req.pull, ?state, phase, "the pull request is no longer open");
            Done::Closed
        }
        Err(error) => {
            tracing::warn!(event = "review.state_unavailable", issue = %req.key, pull = req.pull, %error, phase, "deferring review until the pull request state is available");
            Done::Deferred
        }
    };
    let record = earlier
        .clone()
        .unwrap_or_else(|| Record::new(req.pull, req.settings.level, now));
    Some((record, done))
}

/// Consume the forced run once preparation has finished and the pull is still open.
fn take_forced(req: &Request<'_>, now: i64) {
    if let Err(err) = rerun::finish(req.state_dir, req.key, req.head, now) {
        tracing::warn!(event = "review.rerun_unwritable", issue = %req.key, error = %err, "the forced review was not marked as taken");
    }
}

/// The diff did not change in content: the last result holds for the new head.
async fn unchanged(
    adapter: &dyn ForgeAdapter,
    req: &Request<'_>,
    mut record: Record,
    now: i64,
) -> (Record, Done) {
    record.head = req.head.to_owned();
    record.at = now;
    publish::set_status(
        adapter,
        req.repo,
        req.head,
        (StatusOf::Done(&record.findings), req.locale),
        &record.summary_url,
    )
    .await;
    store_record(req, record.clone());
    (record, Done::Unchanged)
}

async fn failed(
    adapter: &dyn ForgeAdapter,
    req: &Request<'_>,
    earlier: Option<Record>,
    (failure, used): (Failure, Option<Usage>),
    now: i64,
) -> (Record, Done) {
    let mut record = earlier.unwrap_or_else(|| Record::new(req.pull, req.settings.level, now));
    if let Some(used) = used {
        // The calls that answered before the review failed count too (#2386).
        record.spent.absorb(&used.spent);
        log_usage(req, used);
    }
    record.tries = if record.head == req.head && matches!(record.outcome, Outcome::Failed { .. }) {
        record.tries + 1
    } else {
        1
    };
    record.head = req.head.to_owned();
    record.outcome = Outcome::Failed { failure };
    record.at = now;
    publish::set_status(
        adapter,
        req.repo,
        req.head,
        (StatusOf::Failed(failure), req.locale),
        &record.summary_url,
    )
    .await;
    tracing::info!(event = "review.failed", issue = %req.key, pull = req.pull, code = failure.code(), tries = record.tries, "the pull request review could not run");
    store_record(req, record.clone());
    (record, Done::Failed(failure))
}

fn log_usage(req: &Request<'_>, usage: Usage) {
    if let Err(err) = super::ledger::log(req.state_dir, req.key, req.pull, usage) {
        tracing::warn!(event = "review.usage_unwritable", issue = %req.key, error = %err, "what the review used was not written");
    }
}

fn store_record(req: &Request<'_>, record: Record) {
    if let Err(err) = store::put(req.state_dir, req.key, record) {
        tracing::warn!(event = "review.record_unwritable", issue = %req.key, error = %err, "the review record is not writable");
    }
}

/// The model a review on `kind` runs: the repository's choice, else the agent's worker model.
#[must_use]
pub fn model_for(
    settings: &Settings,
    kind: AgentKind,
    models: &crate::agent::model::StepModels,
) -> String {
    settings
        .model
        .clone()
        .filter(|m| !m.trim().is_empty())
        .or_else(|| {
            crate::agent::worker::model_for(
                kind,
                models,
                crate::agent::model::AgentStep::Orchestrator,
            )
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pr_review::Level;

    fn sample_request<'a>(
        repo: &'a Repo,
        token: &'a Token,
        settings: &'a Settings,
        kind: AgentKind,
        model: &'a str,
    ) -> Request<'a> {
        Request {
            key: "acc/acme/app#42",
            repo,
            pull: 7,
            title: "Fix redaction",
            body: "",
            clone: Path::new("/tmp/clone"),
            url: "https://forge.example/acme/app.git",
            branch: "gitoodo/42",
            head: "abc1234",
            credentials: ("bot", token, Path::new("/tmp/askpass")),
            settings,
            kind,
            model,
            locale: Locale::De,
            state_dir: Path::new("/tmp/state"),
            max_parallel: 2,
        }
    }

    #[test]
    fn review_done_logs_agent_model_secs_tokens_and_numeric_cost() {
        let repo = Repo {
            full_name: "acme/app".into(),
            owner: "acme".into(),
            forge_id: 1,
            html_url: "https://forge.example/acme/app".into(),
            size_kb: None,
        };
        let token = Token::new("secret-token-for-review-done-test");
        let settings = Settings::default();

        let known_cost = sample_request(
            &repo,
            &token,
            &settings,
            AgentKind::ClaudeCode,
            "claude-sonnet-4-6",
        );
        let record = Record::new(7, Level::Standard, 100);
        let spent = Spent {
            calls: 5,
            input: 45_000,
            output: 1_200,
            cost_usd: Some(0.185),
            uncosted: 0,
        };
        let lines = crate::logging::capture_json("dispatcher", || {
            log_done(
                &known_cost,
                &record,
                DoneLog {
                    candidates: 4,
                    refuted: 3,
                    resolved: 1,
                    placed: 0,
                    forced: false,
                    secs: 42,
                    spent: &spent,
                },
            );
        });
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["event"], "review.done");
        assert_eq!(lines[0]["issue"], "acc/acme/app#42");
        let ctx = &lines[0]["ctx"];
        assert_eq!(ctx["agent"], "claude_code");
        assert_eq!(ctx["model"], "claude-sonnet-4-6");
        assert_eq!(ctx["secs"], 42);
        assert_eq!(ctx["calls"], 5);
        assert_eq!(ctx["input_tokens"], 45_000);
        assert_eq!(ctx["output_tokens"], 1_200);
        assert_eq!(ctx["cost_usd"], 0.185);

        let unknown_cost = sample_request(&repo, &token, &settings, AgentKind::Codex, "");
        let spent_unknown = Spent {
            calls: 2,
            input: 12_000,
            output: 300,
            cost_usd: None,
            uncosted: 2,
        };
        let lines = crate::logging::capture_json("dispatcher", || {
            log_done(
                &unknown_cost,
                &record,
                DoneLog {
                    candidates: 2,
                    refuted: 2,
                    resolved: 0,
                    placed: 0,
                    forced: true,
                    secs: 15,
                    spent: &spent_unknown,
                },
            );
        });
        assert_eq!(lines.len(), 1);
        let ctx = &lines[0]["ctx"];
        assert_eq!(ctx["agent"], "codex");
        assert_eq!(ctx["model"], "default");
        assert_eq!(ctx["secs"], 15);
        assert_eq!(ctx["forced"], true);
        assert_eq!(ctx["input_tokens"], 12_000);
        assert_eq!(ctx["output_tokens"], 300);
        assert_eq!(ctx.get("cost_usd"), None);
    }

    use crate::forge::ForgeError;
    use crate::forge::review::CommitStatus;
    use crate::model::{Comment, Issue, IssueKind, IssueQuery, LabelCount, User};
    use crate::secrets::Token;
    use crate::triage::agent::{CallError, Reply};
    use async_trait::async_trait;
    use std::collections::VecDeque;
    use std::sync::Mutex;
    use std::time::Duration;

    struct StubForge {
        states: Mutex<VecDeque<Option<PullState>>>,
        statuses: Mutex<Vec<CommitStatus>>,
    }

    #[async_trait]
    impl ForgeAdapter for StubForge {
        async fn current_user(&self) -> Result<User, ForgeError> {
            Err(ForgeError::server(501))
        }
        async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
            Ok(Vec::new())
        }
        async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
            Ok(Vec::new())
        }
        async fn list_issues(
            &self,
            _repo: &Repo,
            _query: &IssueQuery,
        ) -> Result<Vec<Issue>, ForgeError> {
            Ok(Vec::new())
        }
        async fn get_issue(
            &self,
            _repo: &Repo,
            _number: u64,
            _kind: IssueKind,
        ) -> Result<Issue, ForgeError> {
            Err(ForgeError::server(501))
        }
        async fn list_comments(
            &self,
            _repo: &Repo,
            _number: u64,
            _kind: IssueKind,
        ) -> Result<Vec<Comment>, ForgeError> {
            Ok(Vec::new())
        }
        async fn post_comment(
            &self,
            _repo: &Repo,
            _number: u64,
            _kind: IssueKind,
            _body: &str,
        ) -> Result<Comment, ForgeError> {
            Err(ForgeError::server(501))
        }
        async fn close_issue(
            &self,
            _repo: &Repo,
            _number: u64,
            _kind: IssueKind,
        ) -> Result<(), ForgeError> {
            Ok(())
        }
        async fn label_counts(
            &self,
            _repo: &Repo,
            _labels: &[String],
        ) -> Result<Vec<LabelCount>, ForgeError> {
            Ok(Vec::new())
        }
        async fn pull_base_branch(&self, _: &Repo, _: u64) -> Result<String, ForgeError> {
            Ok("main".to_owned())
        }

        async fn pull_state(&self, _repo: &Repo, _number: u64) -> Result<PullState, ForgeError> {
            let mut q = self.states.lock().unwrap();
            let next = if q.len() > 1 {
                q.pop_front().unwrap()
            } else {
                q.front().copied().flatten()
            };
            next.ok_or_else(|| ForgeError::server(503))
        }

        async fn set_commit_status(
            &self,
            _repo: &Repo,
            _sha: &str,
            status: &CommitStatus,
        ) -> Result<(), ForgeError> {
            self.statuses.lock().unwrap().push(status.clone());
            Ok(())
        }
    }

    struct UnusedReviewer;

    #[async_trait]
    impl Reviewer for UnusedReviewer {
        fn installed(&self, _kind: AgentKind) -> bool {
            true
        }

        async fn ask(
            &self,
            _kind: AgentKind,
            _model: &str,
            _dir: &Path,
            (_system, _user): (&str, &str),
            _wait: Duration,
        ) -> Result<Reply, CallError> {
            panic!("reviewer must not be called for a closed/merged pull request");
        }
    }

    fn test_repo() -> Repo {
        Repo {
            full_name: "o/r".into(),
            owner: "o".into(),
            forge_id: 1,
            html_url: "https://example.invalid/o/r".into(),
            size_kb: None,
        }
    }

    /// Contract (#2422): already merged or closed pull requests must not start a checkout or
    /// fail with `Failure::Checkout`, and must not post a commit status.
    #[tokio::test]
    async fn closed_or_merged_pull_skips_review_without_checkout_or_status() {
        for (state, expected) in [
            (Some(PullState::Merged), Done::Closed),
            (Some(PullState::Closed), Done::Closed),
            (None, Done::Deferred),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let repo = test_repo();
            let settings = Settings::default();
            let token = Token::new("secret");
            let forge = StubForge {
                states: Mutex::new(VecDeque::from([state])),
                statuses: Mutex::new(Vec::new()),
            };
            let req = Request {
                key: "acc/o/r#1",
                repo: &repo,
                pull: 42,
                title: "Merged PR",
                body: "",
                clone: dir.path(),
                url: "https://example.invalid/o/r.git",
                branch: "gitoodo/1-merged",
                head: "deadbeef",
                credentials: ("u", &token, Path::new("gitoodo")),
                settings: &settings,
                kind: AgentKind::ClaudeCode,
                model: "",
                locale: Locale::De,
                state_dir: dir.path(),
                max_parallel: 2,
            };
            let (_, done) = run(&forge, &UnusedReviewer, &req, 100).await;
            assert_eq!(done, expected, "{state:?}");
            assert!(
                forge.statuses.lock().unwrap().is_empty(),
                "no commit status should be written for {state:?}"
            );
            assert!(
                store::get(dir.path(), "acc/o/r#1").is_none(),
                "no failure record should be persisted for {state:?}"
            );
        }
    }

    #[tokio::test]
    async fn review_compares_with_the_pull_base_and_cleans_up_if_closed() {
        for (state, expected) in [
            (Some(PullState::Open), Done::Unchanged),
            (Some(PullState::Merged), Done::Closed),
            (Some(PullState::Closed), Done::Closed),
            (None, Done::Deferred),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let git = |args: &[&str]| {
                let output = std::process::Command::new("git")
                    .current_dir(dir.path())
                    .args([
                        "-c",
                        "core.hooksPath=/dev/null",
                        "-c",
                        "commit.gpgsign=false",
                        "-c",
                        "user.name=Test",
                        "-c",
                        "user.email=test@example.invalid",
                    ])
                    .args(args)
                    .output()
                    .unwrap();
                assert!(
                    output.status.success(),
                    "{}",
                    String::from_utf8_lossy(&output.stderr)
                );
                String::from_utf8(output.stdout).unwrap().trim().to_owned()
            };
            git(&["init", "-b", "main"]);
            std::fs::write(dir.path().join("file.txt"), "before\n").unwrap();
            git(&["add", "."]);
            git(&["commit", "-m", "base"]);
            git(&["checkout", "-b", "change"]);
            std::fs::write(dir.path().join("file.txt"), "after\n").unwrap();
            git(&["commit", "-am", "change"]);
            let head = git(&["rev-parse", "HEAD"]);
            git(&["branch", "develop", &head]);
            git(&["checkout", "develop"]);
            let url = url::Url::from_directory_path(dir.path()).unwrap();
            let repo = test_repo();
            let settings = Settings::default();
            let token = Token::new("secret");
            let forge = StubForge {
                states: Mutex::new(VecDeque::from([Some(PullState::Open), state])),
                statuses: Mutex::new(Vec::new()),
            };
            let req = Request {
                key: "acc/o/r#3",
                repo: &repo,
                pull: 44,
                title: "Closed during checkout",
                body: "",
                clone: dir.path(),
                url: url.as_str(),
                branch: "change",
                head: &head,
                credentials: ("u", &token, Path::new("gitoodo")),
                settings: &settings,
                kind: AgentKind::ClaudeCode,
                model: "",
                locale: Locale::De,
                state_dir: dir.path(),
                max_parallel: 2,
            };
            // Prove this fixture reaches Ready, not the checkout-error race branch.
            let prepared = checkout::prepare(
                req.clone,
                req.url,
                ("main", req.branch, req.head),
                req.credentials,
            )
            .await
            .unwrap();
            if expected == Done::Unchanged {
                // Against develop the diff is empty. Only main reproduces this fingerprint.
                let mut record = Record::new(req.pull, settings.level, 99);
                record.outcome = Outcome::Reviewed;
                record.fingerprint = diff::fingerprint(&prepared.diff);
                store::put(req.state_dir, req.key, record).unwrap();
            }
            prepared.remove().await;
            let (_, done) = run(&forge, &UnusedReviewer, &req, 100).await;
            assert_eq!(done, expected);
            if expected != Done::Unchanged {
                assert!(forge.statuses.lock().unwrap().is_empty());
                assert!(store::get(dir.path(), req.key).is_none());
            }
            assert_eq!(
                git(&["worktree", "list", "--porcelain"])
                    .matches("worktree ")
                    .count(),
                1
            );
        }
    }

    /// Contract (#2422): if a pull request merges while the checkout is being prepared and the
    /// branch disappears, the review ends as `Done::Closed` instead of `Done::Failed(Checkout)`.
    #[tokio::test]
    async fn merge_during_checkout_returns_closed_instead_of_checkout_failure() {
        let dir = tempfile::tempdir().unwrap();
        let repo = test_repo();
        let settings = Settings::default();
        let token = Token::new("secret");
        let req = Request {
            key: "acc/o/r#2",
            repo: &repo,
            pull: 43,
            title: "Raced PR",
            body: "",
            clone: dir.path(),
            url: "https://example.invalid/o/r.git",
            branch: "gitoodo/2-raced",
            head: "deadbeef",
            credentials: ("u", &token, Path::new("gitoodo")),
            settings: &settings,
            kind: AgentKind::ClaudeCode,
            model: "",
            locale: Locale::De,
            state_dir: dir.path(),
            max_parallel: 2,
        };
        for (state, expected) in [
            (Some(PullState::Merged), Done::Closed),
            (None, Done::Deferred),
        ] {
            let forge = StubForge {
                states: Mutex::new(VecDeque::from([Some(PullState::Open), state])),
                statuses: Mutex::new(Vec::new()),
            };
            rerun::grant(req.state_dir, req.key, (req.pull, req.head), 100).unwrap();
            let (_, done) = run(&forge, &UnusedReviewer, &req, 100).await;
            assert_eq!(done, expected);
            assert!(forge.statuses.lock().unwrap().is_empty());
            assert!(store::get(req.state_dir, req.key).is_none());
            assert!(rerun::pending(req.state_dir, req.key, req.head));
        }
    }
}
