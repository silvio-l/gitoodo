//! Orphaned person pull requests (#2604, [`gitoodo_core::care_order::orphan`]).
//!
//! The hourly hygiene round ([`Dispatcher::orphan_round`]) looks at the open pull requests of
//! every repository whose autopilot is on: a deleted author's pull request is adopted (care label
//! with Gitoodo merging, a short note), a living author's pull request without activity for
//! [`orphan::NO_ACTIVITY`] gets one question per head commit. The care round reads the answers
//! about once a minute ([`Dispatcher::orphan_answers`]) and applies them: the care label, closing
//! the pull request, or leaving it until a new push. Each change logs once:
//! `dispatch.orphan_adopted`, `dispatch.orphan_asked`, `dispatch.orphan_answer_applied`.

use super::{Dispatcher, now_secs};
use gitoodo_core::care_order::orphan::{self, Book, Decision, Entry, Mark, Step};
use gitoodo_core::care_order::{self, MergeBy, Own};
use gitoodo_core::model::{IssueKind, PullStatus};
use gitoodo_core::orchestration::Target;
use gitoodo_core::orchestration::catalog;
use gitoodo_core::orchestration::config::{Backlog, Config, RepoConfig, RepoState};
use time::OffsetDateTime;

impl Dispatcher {
    /// Every hour: finds the orphaned person pull requests of the repositories whose autopilot is
    /// on and adopts or asks ([`orphan::step`]). A forge that cannot be read is tried next hour.
    pub(super) async fn orphan_round(&self, config: &Config) {
        let Ok(targets) = self.targets(config).await else {
            return;
        };
        let now = OffsetDateTime::now_utc();
        for target in &targets {
            let account = &target.config.account_id;
            let repo = &target.repo.full_name;
            // Never in an observed or paused repository: only where the autopilot is on.
            let Some(rule) = active_rule(config, account, repo) else {
                continue;
            };
            match target.adapter.open_pulls(&target.repo).await {
                Ok(pulls) => self.orphan_repo(config, target, rule, &pulls, now).await,
                Err(err) => {
                    tracing::debug!(event = "dispatch.orphan_unread", repo = %repo, error = %err, "open pull requests not read for orphans");
                }
            }
        }
    }

    /// [`Self::orphan_round`] for one repository with its open pull requests `pulls`.
    pub(super) async fn orphan_repo(
        &self,
        config: &Config,
        target: &Target,
        rule: &RepoConfig,
        pulls: &[PullStatus],
        now: OffsetDateTime,
    ) {
        let account = &target.config.account_id;
        let repo = &target.repo.full_name;
        let open: Vec<u64> = pulls.iter().map(|p| p.number).collect();
        self.orphan_book(|book| book.keep_open(account, repo, &open));
        let book = Book::load(&self.state_dir);
        let logins = self.care_own_logins(config, account);
        let own = Own {
            branch_prefix: &config.dispatch.branch_prefix,
            logins: &logins,
        };
        for pull in pulls
            .iter()
            .filter(|p| orphan::candidate(p, &config.profile, own))
        {
            let key = orphan::key(account, repo, pull.number);
            let entry = book.pulls.get(&key);
            if entry.is_some_and(|e| e.mark == Mark::Adopted) {
                // Adopted, and the care label is gone again: the person took it back.
                self.orphan_book(|book| {
                    if let Some(e) = book.pulls.get_mut(&key) {
                        e.mark = Mark::Left;
                        e.at = now_secs();
                    }
                });
                tracing::info!(event = "dispatch.orphan_withdrawn", pull = %key, "the care label of an adopted pull request was removed; it is left alone");
                continue;
            }
            // A recent update rules a living author's pull request out without a request.
            if !pull.author_gone && !orphan::quiet(pull.updated_at, None, now) {
                continue;
            }
            let Ok(head) = target
                .adapter
                .pull_head_sha(&target.repo, pull.number)
                .await
            else {
                continue;
            };
            if entry.is_some_and(|e| e.head == head) && !pull.author_gone {
                continue;
            }
            if rule.backlog == Backlog::New && in_old_backlog(target, rule, pull).await {
                continue;
            }
            let quiet = !pull.author_gone && {
                let head_at = target
                    .adapter
                    .commit_date(&target.repo, &head)
                    .await
                    .ok()
                    .flatten();
                orphan::quiet(pull.updated_at, head_at, now)
            };
            let adopted_before = if pull.author_gone && entry.is_none() {
                match target
                    .adapter
                    .list_comments(&target.repo, pull.number, IssueKind::Pull)
                    .await
                {
                    Ok(comments) => orphan::adopted_before(&comments),
                    Err(_) => continue,
                }
            } else {
                false
            };
            match orphan::step(pull, entry, &head, quiet, adopted_before) {
                Step::Skip => {}
                Step::Adopt => self.adopt_orphan(config, target, pull, &key, &head).await,
                Step::Ask(id) => self.ask_orphan(config, target, pull, &key, &head, id).await,
            }
        }
    }

    /// Adopts a deleted author's pull request: the care label with Gitoodo merging, then the note.
    async fn adopt_orphan(
        &self,
        config: &Config,
        target: &Target,
        pull: &PullStatus,
        key: &str,
        head: &str,
    ) {
        let change =
            care_order::label_change(&pull.labels, Some(MergeBy::Gitoodo), &config.profile);
        if let Err(err) =
            care_order::set(target.adapter.as_ref(), &target.repo, pull.number, &change).await
        {
            tracing::warn!(event = "dispatch.orphan_adopt_failed", pull = %key, error = %err, "care label not set on an orphaned pull request");
            return;
        }
        let locale = self.orphan_locale(config, target, pull);
        let note = orphan::adopted_note(locale, config.profile.name(catalog::CARE_MERGE));
        if let Err(err) = target
            .adapter
            .post_comment(&target.repo, pull.number, IssueKind::Pull, &note)
            .await
        {
            tracing::warn!(event = "dispatch.orphan_note_failed", pull = %key, error = %err, "adoption note not posted");
        }
        self.orphan_book(|book| {
            book.pulls.insert(
                key.to_owned(),
                Entry {
                    mark: Mark::Adopted,
                    head: head.to_owned(),
                    question: None,
                    at: now_secs(),
                },
            );
        });
        tracing::info!(event = "dispatch.orphan_adopted", pull = %key, "the deleted author's pull request is adopted");
    }

    /// Asks once what should happen with a living author's quiet pull request.
    async fn ask_orphan(
        &self,
        config: &Config,
        target: &Target,
        pull: &PullStatus,
        key: &str,
        head: &str,
        id: String,
    ) {
        let Ok(comments) = target
            .adapter
            .list_comments(&target.repo, pull.number, IssueKind::Pull)
            .await
        else {
            return;
        };
        // Asked before (the state file was lost): it is not asked again.
        let posted = comments.iter().any(|c| {
            gitoodo_core::question::parse_questions(&c.body)
                .iter()
                .any(|b| b.id == id)
        });
        if !posted {
            let locale = self.orphan_locale(config, target, pull);
            let block = match orphan::question(pull, &id, locale) {
                Ok(block) => block,
                Err(err) => {
                    tracing::error!(event = "dispatch.orphan_ask_failed", pull = %key, error = %err, "orphan question not rendered");
                    return;
                }
            };
            if let Err(err) = crate::ask_cmd::post_to(target, config, key, &block).await {
                tracing::warn!(event = "dispatch.orphan_ask_failed", pull = %key, error = %err, "orphan question not posted");
                return;
            }
        }
        self.orphan_book(|book| {
            book.pulls.insert(
                key.to_owned(),
                Entry {
                    mark: Mark::Asked,
                    head: head.to_owned(),
                    question: Some(id.clone()),
                    at: now_secs(),
                },
            );
        });
        tracing::info!(event = "dispatch.orphan_asked", pull = %key, question = %id, already = posted, "a person is asked what happens with a quiet pull request");
    }

    /// About once a minute in the care round: applies the answers to the open orphan questions of
    /// `account`/`repo` (the care label, closing, or leaving it until a new push).
    pub(super) async fn orphan_answers(
        &self,
        config: &Config,
        target: &Target,
        account: &str,
        repo: &str,
        pulls: &[PullStatus],
    ) {
        let asked: Vec<(String, Entry)> = Book::load(&self.state_dir)
            .pulls
            .into_iter()
            .filter(|(key, e)| {
                e.mark == Mark::Asked && key.starts_with(&format!("{account}/{repo}!"))
            })
            .collect();
        for (key, entry) in asked {
            let Some(id) = entry.question.as_deref() else {
                continue;
            };
            let Some(pull) = gitoodo_core::work_key::WorkKey::parse(&key)
                .and_then(|w| w.item.pull_number())
                .and_then(|n| pulls.iter().find(|p| p.number == n))
            else {
                continue;
            };
            let Ok(comments) = target
                .adapter
                .list_comments(&target.repo, pull.number, IssueKind::Pull)
                .await
            else {
                continue;
            };
            let trusted = gitoodo_core::orchestration::intake::trusted_people(
                target,
                config,
                comments.iter().map(|c| c.author.as_str()),
            )
            .await;
            let Some(decision) = orphan::answer_of(&comments, id, &|login| {
                trusted.contains(&login.to_ascii_lowercase())
            }) else {
                continue;
            };
            let applied = match decision {
                Decision::TakeOver(merge_by) => {
                    let change =
                        care_order::label_change(&pull.labels, Some(merge_by), &config.profile);
                    care_order::set(target.adapter.as_ref(), &target.repo, pull.number, &change)
                        .await
                        .map(|()| Some(Mark::Adopted))
                }
                Decision::Close => target
                    .adapter
                    .close_issue(&target.repo, pull.number, IssueKind::Pull)
                    .await
                    .map(|()| None),
                Decision::Leave => Ok(Some(Mark::Left)),
            };
            match applied {
                Ok(mark) => {
                    self.orphan_book(|book| match mark {
                        Some(mark) => {
                            if let Some(e) = book.pulls.get_mut(&key) {
                                e.mark = mark;
                                e.question = None;
                                e.at = now_secs();
                            }
                        }
                        None => {
                            book.pulls.remove(&key);
                        }
                    });
                    tracing::info!(event = "dispatch.orphan_answer_applied", pull = %key, decision = ?decision, "the answer on an orphaned pull request is applied");
                }
                Err(err) => {
                    tracing::warn!(event = "dispatch.orphan_answer_failed", pull = %key, decision = ?decision, error = %err, "the answer on an orphaned pull request is not applied yet");
                }
            }
        }
    }

    fn orphan_locale(
        &self,
        config: &Config,
        target: &Target,
        pull: &PullStatus,
    ) -> gitoodo_core::forge_language::Locale {
        let text = format!("{}\n\n{}", pull.title, pull.body);
        config.forge_locale(&target.config.account_id, &target.repo.full_name, &text)
    }

    fn orphan_book<R>(&self, f: impl FnOnce(&mut Book) -> R) -> Option<R> {
        match Book::update(&self.state_dir, f) {
            Ok(out) => Some(out),
            Err(err) => {
                tracing::warn!(event = "dispatch.orphan_book_unwritable", error = %err, "orphan pull requests file not writable");
                None
            }
        }
    }
}

/// Whether `pull` is part of the backlog the repository leaves alone (`Backlog::New`: opened
/// before the autopilot was turned on). Unknown counts as backlog.
async fn in_old_backlog(target: &Target, rule: &RepoConfig, pull: &PullStatus) -> bool {
    match target.adapter.pull_opened(&target.repo, pull.number).await {
        Ok(Some(opened)) => rule.in_backlog(opened),
        _ => true,
    }
}

/// The rule of `account`/`repo` while its autopilot is on; `None` for an observed, paused or
/// switched-off repository, whose pull requests are never touched.
fn active_rule<'a>(config: &'a Config, account: &str, repo: &str) -> Option<&'a RepoConfig> {
    config
        .repo(account, repo)
        .filter(|r| r.state == RepoState::Active)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatcher::state_merge_tests::{bare_dispatcher, fast};
    use gitoodo_core::forge::RetryPolicy;
    use gitoodo_core::forge::gitea::GiteaAdapter;
    use gitoodo_core::model::{ChecksState, Mergeable, Repo};
    use serde_json::json;
    use std::sync::Arc;
    use std::time::Duration;
    use time::macros::datetime;
    use wiremock::matchers::{body_string_contains, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const NOW: OffsetDateTime = datetime!(2026-11-30 12:00 UTC);
    const OLD: &str = "2026-11-20T10:00:00Z";

    fn config(state: RepoState) -> Config {
        let mut config = Config::default();
        config.repos.push(
            serde_json::from_value(json!({
                "account_id": "a",
                "full_name": "o/r",
                "state": state,
            }))
            .unwrap(),
        );
        config
    }

    fn target(server: &MockServer) -> Target {
        let adapter = GiteaAdapter::new(&server.uri(), "tok")
            .unwrap()
            .with_retry(RetryPolicy {
                max_retries: 0,
                base_delay: Duration::from_millis(1),
                max_delay: Duration::from_millis(1),
            });
        Target {
            adapter: Arc::new(adapter),
            repo: Repo {
                full_name: "o/r".into(),
                owner: "o".into(),
                forge_id: 1,
                html_url: format!("{}/o/r", server.uri()),
                size_kb: None,
            },
            config: serde_json::from_value(json!({"account_id": "a", "full_name": "o/r"})).unwrap(),
            writers: vec!["maik".into()],
            asked: None,
        }
    }

    fn pull(number: u64) -> PullStatus {
        PullStatus {
            number,
            title: format!("PR {number}"),
            html_url: format!("https://f/o/r/pulls/{number}"),
            linked_issues: Vec::new(),
            checks: ChecksState::Failure,
            failed_checks: Vec::new(),
            mergeable: Mergeable::Yes,
            updated_at: Some(datetime!(2026-11-20 10:00 UTC)),
            author: "alice".into(),
            by_orchestrator: false,
            author_gone: false,
            outside_care: false,
            orphan: None,
            body: String::new(),
            labels: Vec::new(),
            head_branch: "alice/fix".into(),
            draft: false,
            fork: false,
        }
    }

    fn ghost(number: u64) -> PullStatus {
        PullStatus {
            author: "Ghost".into(),
            author_gone: true,
            ..pull(number)
        }
    }

    async fn get(server: &MockServer, at: &str, body: serde_json::Value) {
        Mock::given(method("GET"))
            .and(path(format!("/api/v1/repos/o/r/{at}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(server)
            .await;
    }

    async fn head(server: &MockServer, number: u64, sha: &str) {
        let refs = json!({
            "head": {"ref": "alice/fix", "sha": sha},
            "base": {"ref": "dev", "sha": "b1"},
            "created_at": OLD,
        });
        get(server, &format!("pulls/{number}"), refs).await;
        let commit = json!({"commit": {"committer": {"date": OLD}}});
        get(server, &format!("git/commits/{sha}"), commit).await;
    }

    /// The pull request as the issues API shows it, for the question's addressee.
    fn issue(number: u64) -> serde_json::Value {
        json!({
            "number": number, "pull_request": {}, "title": format!("PR {number}"), "body": "",
            "state": "open", "labels": [], "assignees": [], "user": {"login": "alice"},
            "updated_at": OLD, "html_url": format!("https://f/o/r/pulls/{number}"),
        })
    }

    fn comment_json(author: &str, body: &str) -> serde_json::Value {
        json!({
            "id": 1,
            "user": {"login": author},
            "body": body,
            "created_at": "2026-11-29T10:00:00Z",
            "html_url": "",
        })
    }

    /// Answers a comment POST on `number` whose body holds `contains`, `times` times.
    async fn expect_comment(server: &MockServer, number: u64, contains: &str, times: u64) {
        Mock::given(method("POST"))
            .and(path(format!("/api/v1/repos/o/r/issues/{number}/comments")))
            .and(body_string_contains(contains))
            .respond_with(ResponseTemplate::new(201).set_body_json(comment_json("bot", "x")))
            .expect(times)
            .mount(server)
            .await;
    }

    async fn expect_label(server: &MockServer, number: u64, times: u64) {
        let labels = json!([
            {"id": 5, "name": "gitoodo:care-merge"},
            {"id": 6, "name": "gitoodo:care"},
        ]);
        get(server, "labels", labels).await;
        Mock::given(method("POST"))
            .and(path(format!("/api/v1/repos/o/r/issues/{number}/labels")))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
            .expect(times)
            .mount(server)
            .await;
    }

    fn rule(config: &Config) -> &RepoConfig {
        active_rule(config, "a", "o/r").unwrap()
    }

    fn mark(d: &Dispatcher, number: u64) -> Option<Mark> {
        Book::load(&d.state_dir).mark("a", "o/r", number)
    }

    #[test]
    fn only_a_repository_with_the_autopilot_on_is_looked_at() {
        for (state, looked_at) in [
            (RepoState::Active, true),
            (RepoState::Paused, false),
            (RepoState::Observed, false),
            (RepoState::Off, false),
        ] {
            let config = config(state);
            let found = active_rule(&config, "a", "o/r").is_some();
            assert_eq!(found, looked_at, "{state:?}");
        }
    }

    #[tokio::test]
    async fn a_deleted_authors_pull_is_adopted_with_label_and_note_once() {
        let dir = tempfile::tempdir().unwrap();
        let d = bare_dispatcher(dir.path(), fast(6000, 1).0);
        let config = config(RepoState::Active);
        let server = MockServer::start().await;
        head(&server, 7, "h7").await;
        get(&server, "issues/7/comments", json!([])).await;
        expect_label(&server, 7, 1).await;
        expect_comment(&server, 7, "gitoodo:orphan-adopted", 1).await;
        let target = target(&server);
        d.orphan_repo(&config, &target, rule(&config), &[ghost(7)], NOW)
            .await;
        assert_eq!(mark(&d, 7), Some(Mark::Adopted));
        // The next round sees it with the care label: nothing more is written.
        let cared = PullStatus {
            labels: vec!["gitoodo:care-merge".into()],
            ..ghost(7)
        };
        d.orphan_repo(&config, &target, rule(&config), &[cared], NOW)
            .await;
        assert_eq!(mark(&d, 7), Some(Mark::Adopted));
        // The label was removed later: the person's decision, never adopted again.
        d.orphan_repo(&config, &target, rule(&config), &[ghost(7)], NOW)
            .await;
        assert_eq!(mark(&d, 7), Some(Mark::Left));
        d.orphan_repo(&config, &target, rule(&config), &[ghost(7)], NOW)
            .await;
        assert_eq!(mark(&d, 7), Some(Mark::Left));
    }

    #[tokio::test]
    async fn a_quiet_living_authors_pull_gets_exactly_one_question() {
        let dir = tempfile::tempdir().unwrap();
        let d = bare_dispatcher(dir.path(), fast(6000, 1).0);
        let config = config(RepoState::Active);
        let server = MockServer::start().await;
        head(&server, 8, "h8").await;
        get(&server, "issues/8/comments", json!([])).await;
        get(&server, "issues/8", issue(8)).await;
        expect_comment(&server, 8, "orphan-pull-8-h8", 1).await;
        let target = target(&server);
        d.orphan_repo(&config, &target, rule(&config), &[pull(8)], NOW)
            .await;
        assert_eq!(mark(&d, 8), Some(Mark::Asked));
        d.orphan_repo(&config, &target, rule(&config), &[pull(8)], NOW)
            .await;
        // A recent update is activity: nothing is asked.
        let fresh = PullStatus {
            updated_at: Some(NOW - time::Duration::hours(2)),
            ..pull(10)
        };
        d.orphan_repo(&config, &target, rule(&config), &[fresh], NOW)
            .await;
        assert_eq!(mark(&d, 10), None);
    }

    #[tokio::test]
    async fn leaving_it_suppresses_the_question_until_a_new_push() {
        let dir = tempfile::tempdir().unwrap();
        let d = bare_dispatcher(dir.path(), fast(6000, 1).0);
        let config = config(RepoState::Active);
        let left = Entry {
            mark: Mark::Left,
            head: "h8".into(),
            question: None,
            at: 0,
        };
        Book::update(&d.state_dir, |b| {
            b.pulls.insert(orphan::key("a", "o/r", 8), left)
        })
        .unwrap();
        let same = MockServer::start().await;
        head(&same, 8, "h8").await;
        expect_comment(&same, 8, "orphan-pull", 0).await;
        d.orphan_repo(&config, &target(&same), rule(&config), &[pull(8)], NOW)
            .await;
        assert_eq!(mark(&d, 8), Some(Mark::Left));

        let pushed = MockServer::start().await;
        head(&pushed, 8, "h9").await;
        get(&pushed, "issues/8/comments", json!([])).await;
        get(&pushed, "issues/8", issue(8)).await;
        expect_comment(&pushed, 8, "orphan-pull-8-h9", 1).await;
        d.orphan_repo(&config, &target(&pushed), rule(&config), &[pull(8)], NOW)
            .await;
        assert_eq!(mark(&d, 8), Some(Mark::Asked));
    }

    #[tokio::test]
    async fn drafts_forks_and_cared_pulls_are_never_touched() {
        let dir = tempfile::tempdir().unwrap();
        let d = bare_dispatcher(dir.path(), fast(6000, 1).0);
        let config = config(RepoState::Active);
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(201))
            .expect(0)
            .mount(&server)
            .await;
        let pulls = [
            PullStatus {
                draft: true,
                ..ghost(1)
            },
            PullStatus {
                fork: true,
                ..pull(2)
            },
            PullStatus {
                labels: vec!["gitoodo:care".into()],
                ..ghost(3)
            },
            PullStatus {
                head_branch: "gitoodo/4-fix".into(),
                ..pull(4)
            },
        ];
        d.orphan_repo(&config, &target(&server), rule(&config), &pulls, NOW)
            .await;
        assert!(Book::load(&d.state_dir).pulls.is_empty());
    }

    #[tokio::test]
    async fn every_answer_is_applied_once() {
        let id = orphan::question_id(9, "h9");
        let locale = gitoodo_core::forge_language::Locale::En;
        let block = orphan::question(&pull(9), &id, locale)
            .unwrap()
            .replace("@-to-", "@maik");
        for (reply, want) in [
            ("1a", Some(Mark::Adopted)),
            ("1b", Some(Mark::Adopted)),
            ("1c", None),
            ("1d", Some(Mark::Left)),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let d = bare_dispatcher(dir.path(), fast(6000, 1).0);
            let config = config(RepoState::Active);
            let asked = Entry {
                mark: Mark::Asked,
                head: "h9".into(),
                question: Some(id.clone()),
                at: 0,
            };
            Book::update(&d.state_dir, |b| {
                b.pulls.insert(orphan::key("a", "o/r", 9), asked)
            })
            .unwrap();
            let server = MockServer::start().await;
            let thread = json!([comment_json("bot", &block), comment_json("maik", reply)]);
            get(&server, "issues/9/comments", thread).await;
            expect_label(&server, 9, u64::from(want == Some(Mark::Adopted))).await;
            Mock::given(method("PATCH"))
                .and(path("/api/v1/repos/o/r/issues/9"))
                .and(body_string_contains("closed"))
                .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
                .expect(u64::from(reply == "1c"))
                .mount(&server)
                .await;
            let target = target(&server);
            d.orphan_answers(&config, &target, "a", "o/r", &[pull(9)])
                .await;
            assert_eq!(mark(&d, 9), want, "{reply}");
            // Applied once: the entry no longer waits for an answer.
            d.orphan_answers(&config, &target, "a", "o/r", &[pull(9)])
                .await;
        }
    }
}
