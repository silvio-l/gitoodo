use super::*;
use crate::forge::ForgeError;
use crate::forge::release::{FilesCommit, RepoEntry, RepoFile};
use crate::forge::settings::RepoSettings;
use crate::memory::Kind;
use crate::model::{
    Comment, Issue, IssueKind, IssueQuery, LabelCount, NewIssue, NewPull, PullState, User,
};
use crate::repo_context::plan::parse_response;
use async_trait::async_trait;
use std::sync::Mutex;

const CLAUDE: &str = "# App\n\n## Build\n\n- Run `make`.\n- Run `make`, it builds the app in \
                      the root folder of this repository.\n\n## Security\n\n- Tokens only in \
                      the keychain.\n";

/// A forge with one repository whose `CLAUDE.md` is [`CLAUDE`] and `AGENTS.md` a link; records
/// commits and pull requests.
struct Fake {
    pull: Mutex<PullState>,
    log: Mutex<Vec<String>>,
    fail_commit: bool,
    fail_list: bool,
    /// No context file at the top, and this `.gitignore` (when any).
    bare: Option<Option<&'static str>>,
}

fn fake() -> Fake {
    Fake {
        pull: Mutex::new(PullState::Open),
        log: Mutex::new(Vec::new()),
        fail_commit: false,
        fail_list: false,
        bare: None,
    }
}

fn repo() -> Repo {
    Repo {
        full_name: "acme/app".into(),
        owner: "acme".into(),
        forge_id: 1,
        html_url: String::new(),
        size_kb: None,
    }
}

#[async_trait]
impl ForgeAdapter for Fake {
    async fn current_user(&self) -> Result<User, ForgeError> {
        unreachable!()
    }
    async fn missing_scopes(&self) -> Result<Vec<String>, ForgeError> {
        unreachable!()
    }
    async fn list_repos(&self) -> Result<Vec<Repo>, ForgeError> {
        if self.fail_list {
            return Err(ForgeError::Unreachable);
        }
        Ok(vec![repo()])
    }
    async fn list_issues(&self, _: &Repo, _: &IssueQuery) -> Result<Vec<Issue>, ForgeError> {
        unreachable!()
    }
    async fn get_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<Issue, ForgeError> {
        unreachable!()
    }
    async fn list_comments(
        &self,
        _: &Repo,
        _: u64,
        _: IssueKind,
    ) -> Result<Vec<Comment>, ForgeError> {
        unreachable!()
    }
    async fn post_comment(
        &self,
        _: &Repo,
        _: u64,
        _: IssueKind,
        _: &str,
    ) -> Result<Comment, ForgeError> {
        unreachable!()
    }
    async fn close_issue(&self, _: &Repo, _: u64, _: IssueKind) -> Result<(), ForgeError> {
        unreachable!()
    }
    async fn label_counts(&self, _: &Repo, _: &[String]) -> Result<Vec<LabelCount>, ForgeError> {
        unreachable!()
    }
    async fn repo_settings(&self, _: &Repo) -> Result<RepoSettings, ForgeError> {
        Ok(RepoSettings {
            default_branch: Some("main".into()),
            ..RepoSettings::default()
        })
    }
    async fn branch_head(&self, _: &Repo, b: &str) -> Result<Option<String>, ForgeError> {
        Ok((b == "main").then(|| "c0ffee".to_owned()))
    }
    async fn root_entries(&self, _: &Repo, _: &str) -> Result<Vec<RepoEntry>, ForgeError> {
        if self.bare.is_some() {
            return Ok(Vec::new());
        }
        Ok(vec![
            RepoEntry {
                name: "CLAUDE.md".into(),
                dir: false,
                link: false,
            },
            RepoEntry {
                name: "AGENTS.md".into(),
                dir: false,
                link: true,
            },
            RepoEntry {
                name: "src".into(),
                dir: true,
                link: false,
            },
        ])
    }
    async fn file_at(
        &self,
        _: &Repo,
        path: &str,
        git_ref: &str,
    ) -> Result<Option<RepoFile>, ForgeError> {
        assert_eq!(git_ref, "c0ffee");
        if let Some(gitignore) = self.bare {
            return Ok(gitignore
                .filter(|_| path == ".gitignore")
                .map(|text| RepoFile {
                    content: text.into(),
                    sha: "blob0".into(),
                }));
        }
        Ok((path == "CLAUDE.md").then(|| RepoFile {
            content: CLAUDE.into(),
            sha: "blob1".into(),
        }))
    }
    async fn commit_files(&self, _: &Repo, commit: &FilesCommit) -> Result<(), ForgeError> {
        if self.fail_commit {
            return Err(ForgeError::Rejected {
                status: 409,
                message: "conflict".into(),
            });
        }
        let files: Vec<String> = commit
            .files
            .iter()
            .map(|f| format!("{}@{:?}", f.path, f.existing))
            .collect();
        self.log.lock().unwrap().push(format!(
            "commit {} from {} {}: {}",
            commit.branch,
            commit.base,
            commit.base_commit,
            files.join(", ")
        ));
        Ok(())
    }
    async fn open_pull(&self, _: &Repo, new: &NewPull) -> Result<Issue, ForgeError> {
        self.log.lock().unwrap().push(format!(
            "pull {} -> {}: {}\n{}",
            new.head, new.base, new.title, new.body
        ));
        Ok(Issue {
            repo: "acme/app".into(),
            number: 42,
            kind: IssueKind::Pull,
            title: new.title.clone(),
            body: new.body.clone(),
            labels: Vec::new(),
            assignees: Vec::new(),
            author: String::new(),
            last_commenter: None,
            comments: 0,
            open: true,
            updated_at: time::OffsetDateTime::UNIX_EPOCH,
            html_url: "https://forge/acme/app/pulls/42".into(),
        })
    }
    async fn create_issue(&self, _: &Repo, new: &NewIssue) -> Result<Issue, ForgeError> {
        self.log
            .lock()
            .unwrap()
            .push(format!("issue {}\n{}", new.title, new.body));
        Ok(Issue {
            repo: "acme/app".into(),
            number: 43,
            kind: IssueKind::Issue,
            title: new.title.clone(),
            body: new.body.clone(),
            labels: Vec::new(),
            assignees: Vec::new(),
            author: String::new(),
            last_commenter: None,
            comments: 0,
            open: true,
            updated_at: time::OffsetDateTime::UNIX_EPOCH,
            html_url: "https://forge/acme/app/issues/43".into(),
        })
    }
    async fn pull_state(&self, _: &Repo, number: u64) -> Result<PullState, ForgeError> {
        assert_eq!(number, 42);
        Ok(*self.pull.lock().unwrap())
    }
}

fn candidate<'a>(forge: &'a Fake, enabled: bool) -> Candidate<'a> {
    Candidate {
        account: "forge",
        repo: "acme/app",
        enabled,
        locale: Locale::En,
        adapter: Some(forge),
        local: None,
        integration: None,
    }
}

const ANSWER: &str = r#"{"changes": [
    {"op": "merge", "file": "CLAUDE.md", "items": [3, 4], "text": "- Run `make` in the root folder.", "reason": "duplicate"},
    {"op": "add", "file": "CLAUDE.md", "after": 4, "text": "- Run the e2e tests with `make e2e`.", "notes": [1], "reason": "from a worker"}
]}"#;

#[tokio::test]
async fn a_due_repository_gets_one_pull_request_and_no_second_run_while_it_is_open() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path();
    let mut store = Store::open_in(dir.path()).unwrap();
    let forge = fake();
    let now = jiff::Timestamp::now();
    // Nothing waits: no run.
    let checked = precheck(&mut store, state, &[candidate(&forge, true)], now)
        .await
        .unwrap();
    assert!(checked.target.is_none());
    let size = store.context_size("forge", "acme/app").unwrap().unwrap();
    assert_eq!(size.files.len(), 1, "the linked AGENTS.md is not curated");
    // The switch off: not even measured.
    store
        .add_note(
            ("forge", "acme/app"),
            Kind::Procedure,
            "Run the e2e tests with make e2e.",
            "forge/acme/app#5",
        )
        .unwrap();
    let off = precheck(&mut store, state, &[candidate(&forge, false)], now)
        .await
        .unwrap();
    assert!(off.target.is_none());
    // A waiting note: due.
    let checked = precheck(&mut store, state, &[candidate(&forge, true)], now)
        .await
        .unwrap();
    let target = checked.target.unwrap();
    assert_eq!(
        (
            target.base.as_str(),
            target.base_commit.as_str(),
            target.notes.as_slice()
        ),
        ("main", "c0ffee", &[1][..])
    );
    assert_eq!(job::target(state).unwrap().unwrap(), target);
    // The session answers.
    let input = job::input(&store, state).unwrap();
    assert_eq!(input.notes.len(), 1);
    let plan = job::submit(&store, state, &parse_response(ANSWER).unwrap(), true).unwrap();
    assert!(plan.skipped.is_empty(), "{:?}", plan.skipped);
    // While an answer waits, the precheck starts nothing.
    let waiting = precheck(&mut store, state, &[candidate(&forge, true)], now)
        .await
        .unwrap();
    assert!(waiting.target.is_none());
    let published = publish(&mut store, state, Some(&forge), 1_700_000_000)
        .await
        .unwrap();
    assert_eq!(
        published,
        Published::Opened {
            repo: "forge/acme/app".into(),
            pull: 42,
            url: "https://forge/acme/app/pulls/42".into(),
            proposed: Vec::new(),
        }
    );
    let log = forge.log.lock().unwrap().clone();
    assert_eq!(
        log[0],
        "commit gitoodo/context-1700000000 from main c0ffee: CLAUDE.md@Some(\"blob1\")"
    );
    let before = plan.tokens_before.to_string();
    let after = plan.tokens_after.to_string();
    assert!(log[1].starts_with("pull gitoodo/context-1700000000 -> main: Agent context: "));
    assert!(log[1].contains(&format!("| **Total** | **{before}** | **{after}** |")));
    assert!(log[1].contains("Run the e2e tests with make e2e. (forge/acme/app#5)"));
    assert!(job::outcome(state).unwrap().is_none() && job::target(state).unwrap().is_none());
    assert!(store.notes("forge", "acme/app", true).unwrap().is_empty());
    // A new note and a request: still no run while the pull request is open.
    store
        .add_note(
            ("forge", "acme/app"),
            Kind::Fact,
            "The staging server is slow.",
            "forge/acme/app#6",
        )
        .unwrap();
    std::fs::write(
        state.join(job::REQUEST_FILE),
        r#"[{"account":"forge","repo":"acme/app"}]"#,
    )
    .unwrap();
    let blocked = precheck(&mut store, state, &[candidate(&forge, true)], now)
        .await
        .unwrap();
    assert!(blocked.target.is_none());
    // Merged: the run settles and the request starts the next one at once.
    *forge.pull.lock().unwrap() = PullState::Merged;
    let next = precheck(&mut store, state, &[candidate(&forge, true)], now)
        .await
        .unwrap();
    assert_eq!(
        next.settled,
        [("forge/acme/app".to_owned(), RunState::Merged)]
    );
    assert!(next.target.is_some());
    let runs = store.context_runs("forge", "acme/app").unwrap();
    assert_eq!(runs[0].record.pull, Some(42));
    assert_eq!(runs[0].record.tokens_before, plan.tokens_before);
}

#[tokio::test]
async fn an_empty_answer_records_an_empty_run_and_a_failing_forge_gives_up() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path();
    let mut store = Store::open_in(dir.path()).unwrap();
    let forge = Fake {
        fail_commit: true,
        ..fake()
    };
    store
        .add_note(
            ("forge", "acme/app"),
            Kind::Procedure,
            "Run the e2e tests with make e2e.",
            "x",
        )
        .unwrap();
    let now = jiff::Timestamp::now();
    precheck(&mut store, state, &[candidate(&forge, true)], now)
        .await
        .unwrap();
    job::submit(&store, state, &parse_response("{}").unwrap(), true).unwrap();
    let published = publish(&mut store, state, Some(&forge), 1).await.unwrap();
    assert_eq!(
        published,
        Published::Empty {
            repo: "forge/acme/app".into()
        }
    );
    assert_eq!(
        store.context_runs("forge", "acme/app").unwrap()[0].state,
        RunState::Empty
    );
    // A week later a new note; the commit fails three times.
    let later = now
        .checked_add(jiff::SignedDuration::from_hours(8 * 24))
        .unwrap();
    store
        .add_note(
            ("forge", "acme/app"),
            Kind::Fact,
            "The staging server is slow.",
            "y",
        )
        .unwrap();
    let checked = precheck(&mut store, state, &[candidate(&forge, true)], later)
        .await
        .unwrap();
    assert!(checked.target.is_some());
    job::submit(
        &store,
        state,
        &parse_response(ANSWER.replace("[1]", "[2]").as_str()).unwrap(),
        true,
    )
    .unwrap();
    for attempt in 1..=MAX_ATTEMPTS {
        let published = publish(&mut store, state, Some(&forge), 2).await.unwrap();
        let Published::Failed { given_up, .. } = published else {
            panic!("{published:?}");
        };
        assert_eq!(given_up, attempt == MAX_ATTEMPTS);
    }
    let runs = store.context_runs("forge", "acme/app").unwrap();
    assert_eq!(runs[0].state, RunState::Failed);
    assert_eq!(
        store.notes("forge", "acme/app", true).unwrap().len(),
        1,
        "the note of a failed run waits on"
    );
}

/// The shape `RepoContext` in src/core/api.ts reads: the run's record flattened into the run.
#[tokio::test]
async fn the_view_has_the_shape_the_settings_read() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_in(dir.path()).unwrap();
    store
        .add_note(
            ("forge", "acme/app"),
            Kind::Fact,
            "The staging server is slow.",
            "forge/acme/app#6",
        )
        .unwrap();
    store
        .record_context_run(
            ("forge", "acme/app"),
            RunState::Open,
            &runs::RunRecord {
                pull: Some(57),
                url: Some("https://forge/acme/app/pulls/57".into()),
                tokens_before: 133,
                tokens_after: 118,
                changes: 3,
                ..runs::RunRecord::default()
            },
        )
        .unwrap();
    let first = view(
        &mut store,
        dir.path(),
        ("forge", "acme/app"),
        true,
        None,
        None,
    )
    .await
    .unwrap();
    let json = serde_json::to_value(&first).unwrap();
    assert_eq!(json["enabled"], true);
    assert_eq!(json["size"], serde_json::Value::Null);
    assert_eq!(json["waiting_notes"], 1);
    assert_eq!(json["requested"], false);
    let run = &json["last_run"];
    assert_eq!(run["state"], "open");
    assert_eq!(run["pull"], 57);
    assert_eq!(run["url"], "https://forge/acme/app/pulls/57");
    assert_eq!(
        (run["tokens_before"].as_u64(), run["tokens_after"].as_u64()),
        (Some(133), Some(118))
    );
    assert_eq!(run["changes"], 3);
    assert!(json.get("error").is_none());
    assert_eq!(json["proposals"], serde_json::json!([]));

    // #2546: a waiting proposal of a local file, with what the before/after view reads.
    let copy = tempfile::tempdir().unwrap();
    proposals::propose(
        dir.path(),
        Proposal {
            id: String::new(),
            account: "forge".into(),
            repo: "acme/app".into(),
            file: "CLAUDE.md".into(),
            path: copy.path().join("CLAUDE.md"),
            before: "old\n".into(),
            after: "new\n".into(),
            at: "2026-11-30T08:00:00Z".into(),
            tokens_before: 3,
            tokens_after: 2,
            changes: Vec::new(),
        },
        1_700,
    )
    .unwrap();
    let with_proposal = view(
        &mut store,
        dir.path(),
        ("forge", "acme/app"),
        true,
        None,
        None,
    )
    .await
    .unwrap();
    let json = serde_json::to_value(&with_proposal).unwrap();
    let proposal = &json["proposals"][0];
    assert_eq!(proposal["id"], "1700-CLAUDE.md");
    assert_eq!(proposal["file"], "CLAUDE.md");
    assert_eq!(
        (proposal["before"].as_str(), proposal["after"].as_str()),
        (Some("old\n"), Some("new\n"))
    );
    assert_eq!(
        (
            proposal["tokens_before"].as_u64(),
            proposal["tokens_after"].as_u64()
        ),
        (Some(3), Some(2))
    );
    assert_eq!(proposal["changes"], serde_json::json!([]));
}

/// #2241: contradictions are never resolved by the session. Their items stay as they are, no
/// change may touch them, and a run that changes no file but found some asks a person in an issue.
#[tokio::test]
async fn contradictions_go_to_a_person_and_their_items_stay() {
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path();
    let mut store = Store::open_in(dir.path()).unwrap();
    let forge = fake();
    store
        .add_note(
            ("forge", "acme/app"),
            Kind::Procedure,
            "Build with make release, not make.",
            "forge/acme/app#5",
        )
        .unwrap();
    precheck(
        &mut store,
        state,
        &[candidate(&forge, true)],
        jiff::Timestamp::now(),
    )
    .await
    .unwrap();
    let answer = r#"{"changes": [
        {"op": "remove", "file": "CLAUDE.md", "items": [3], "reason": "the other one says more"}],
        "conflicts": [
        {"items": ["CLAUDE.md#3", "CLAUDE.md#4"], "reason": "One says make builds the app, the note says make release."},
        {"items": ["CLAUDE.md#3"], "reason": "one item"},
        {"items": ["CLAUDE.md#3", "README.md#1"], "reason": "not a context file"}]}"#;
    let plan = job::submit(&store, state, &parse_response(answer).unwrap(), true).unwrap();
    assert!(plan.changes.is_empty());
    assert_eq!(plan.conflicts.len(), 1);
    assert_eq!(
        plan.conflicts[0]
            .items
            .iter()
            .map(|i| (i.file.as_str(), i.item))
            .collect::<Vec<_>>(),
        [("CLAUDE.md", 3), ("CLAUDE.md", 4)]
    );
    let skipped = plan.skipped.join("\n");
    assert!(skipped.contains("a reported conflict"), "{skipped}");
    assert!(skipped.contains("two items or more"), "{skipped}");
    assert!(
        skipped.contains("not one of the context files"),
        "{skipped}"
    );

    let published = publish(&mut store, state, Some(&forge), 7).await.unwrap();
    assert_eq!(
        published,
        Published::Reported {
            repo: "forge/acme/app".into(),
            url: "https://forge/acme/app/issues/43".into()
        }
    );
    let log = forge.log.lock().unwrap().join("\n");
    assert!(
        log.starts_with("issue Agent context: contradictions to decide"),
        "{log}"
    );
    assert!(log.contains("## Contradictions for a person"), "{log}");
    assert!(log.contains("make release"), "{log}");
    assert!(
        log.contains("`CLAUDE.md` items 4: - Run `make`, it builds"),
        "{log}"
    );
    assert!(!log.contains("commit "), "no file changes: {log}");
    let run = &store.context_runs("forge", "acme/app").unwrap()[0];
    assert_eq!(run.state, RunState::Empty);
    assert_eq!(run.record.conflicts, 1);
    assert_eq!(
        run.record.url.as_deref(),
        Some("https://forge/acme/app/issues/43")
    );
}

#[tokio::test]
async fn forge_errors_set_forge_failed_while_missing_tokens_do_not() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_in(dir.path()).unwrap();
    let now = jiff::Timestamp::now();

    // Missing token alone is not a transient forge error.
    let no_token = Candidate {
        account: "forge",
        repo: "acme/app",
        enabled: true,
        locale: Locale::En,
        adapter: None,
        local: None,
        integration: None,
    };
    let checked = precheck(&mut store, dir.path(), &[no_token], now)
        .await
        .unwrap();
    assert!(checked.target.is_none());
    assert!(!checked.problems.is_empty());
    assert!(!checked.forge_failed);

    // A transient network/forge failure during measure sets `forge_failed` so the dispatcher
    // retries instead of settling the catch-up run as `no_hit`.
    let offline = Fake {
        fail_list: true,
        ..fake()
    };
    let checked = precheck(&mut store, dir.path(), &[candidate(&offline, true)], now)
        .await
        .unwrap();
    assert!(checked.target.is_none());
    assert!(checked.forge_failed);
    assert!(!checked.problems.is_empty());
}

#[tokio::test]
async fn a_repository_that_ignores_its_context_file_gets_none_created() {
    let ignoring = Fake {
        bare: Some(Some("node_modules/\nCLAUDE.md\n/AGENTS.md\n")),
        ..fake()
    };
    let snapshot = forge::snapshot(&ignoring, &repo(), None).await.unwrap();
    assert!(
        snapshot.files.is_empty(),
        "an ignored AGENTS.md is never created"
    );
    // A waiting note does not make it due: no run, no commit, no pull request.
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_in(dir.path()).unwrap();
    store
        .add_note(
            ("forge", "acme/app"),
            Kind::Procedure,
            "Build the release APK with a larger heap.",
            "forge/acme/app#12",
        )
        .unwrap();
    let checked = precheck(
        &mut store,
        dir.path(),
        &[candidate(&ignoring, true)],
        jiff::Timestamp::now(),
    )
    .await
    .unwrap();
    assert!(checked.target.is_none());
    assert!(ignoring.log.lock().unwrap().is_empty());
    // Without the rule, AGENTS.md is still offered for creation.
    for gitignore in [None, Some("target/\n")] {
        let open = Fake {
            bare: Some(gitignore),
            ..fake()
        };
        let files = forge::snapshot(&open, &repo(), None).await.unwrap().files;
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "AGENTS.md");
        assert!(files[0].content.is_none());
    }
}

#[test]
fn gitignore_rules_for_a_top_level_file() {
    use super::forge::ignores;
    assert!(ignores("AGENTS.md\n", "AGENTS.md"));
    assert!(ignores("/AGENTS.md\n", "AGENTS.md"));
    assert!(ignores("**/AGENTS.md\n", "AGENTS.md"));
    assert!(ignores("*.md\n", "AGENTS.md"));
    assert!(ignores("AGENTS.*\n", "AGENTS.md"));
    assert!(!ignores("*.md\n!AGENTS.md\n", "AGENTS.md"));
    assert!(!ignores("# AGENTS.md\n", "AGENTS.md"));
    assert!(!ignores("AGENTS.md/\n", "AGENTS.md"));
    assert!(!ignores("internal-notes\n", "AGENTS.md"));
    assert!(!ignores("CLAUDE.md\n", "AGENTS.md"));
}

/// A working copy whose `.gitignore` names `ignored` and that holds `files` (#2545).
fn working_copy(ignored: &str, files: &[(&str, &str)]) -> tempfile::TempDir {
    let copy = tempfile::tempdir().unwrap();
    let ok = std::process::Command::new("git")
        .arg("-C")
        .arg(copy.path())
        .args(["init", "-q"])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git init");
    std::fs::write(copy.path().join(".gitignore"), ignored).unwrap();
    for (name, text) in files {
        std::fs::write(copy.path().join(name), text).unwrap();
    }
    copy
}

const LOCAL_ANSWER: &str = r#"{"changes": [
    {"op": "add", "file": "CLAUDE.md", "after": 4, "text": "- Run the e2e tests with `make e2e`.", "notes": [1], "reason": "from a worker"}
]}"#;

#[tokio::test]
async fn an_ignored_local_context_file_gets_a_proposal_and_no_pull_request() {
    let ignoring = Fake {
        bare: Some(Some("CLAUDE.md\n")),
        ..fake()
    };
    let copy = working_copy("CLAUDE.md\n", &[("CLAUDE.md", CLAUDE)]);
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path();
    let mut store = Store::open_in(state).unwrap();
    store
        .add_note(
            ("forge", "acme/app"),
            Kind::Procedure,
            "Run the e2e tests with make e2e.",
            "forge/acme/app#5",
        )
        .unwrap();
    let local = Candidate {
        local: Some(copy.path()),
        integration: None,
        ..candidate(&ignoring, true)
    };
    let checked = precheck(&mut store, state, &[local], jiff::Timestamp::now())
        .await
        .unwrap();
    let target = checked
        .target
        .expect("the local file makes the repository due");
    assert_eq!(target.local, ["CLAUDE.md"]);
    assert_eq!(target.local_copy.as_deref(), Some(copy.path()));
    assert_eq!(target.files.len(), 1, "no AGENTS.md to create next to it");
    assert_eq!(target.files[0].content.as_deref(), Some(CLAUDE));
    let plan = job::submit(&store, state, &parse_response(LOCAL_ANSWER).unwrap(), true).unwrap();
    assert!(plan.changes_files(), "{:?}", plan.skipped);

    let published = publish(&mut store, state, Some(&ignoring), 1_700_000_000)
        .await
        .unwrap();
    assert_eq!(
        published,
        Published::Proposed {
            repo: "forge/acme/app".into(),
            files: vec!["CLAUDE.md".into()],
        }
    );
    assert!(
        ignoring.log.lock().unwrap().is_empty(),
        "no branch, no pull request"
    );
    assert!(job::outcome(state).unwrap().is_none());
    let runs = store.context_runs("forge", "acme/app").unwrap();
    assert_eq!(runs[0].state, RunState::Proposed);
    assert!(store.notes("forge", "acme/app", true).unwrap().is_empty());
    let waiting = proposals::list(state).unwrap();
    assert_eq!(waiting.len(), 1);
    let proposal = &waiting[0];
    assert_eq!(
        (
            proposal.account.as_str(),
            proposal.repo.as_str(),
            proposal.file.as_str()
        ),
        ("forge", "acme/app", "CLAUDE.md")
    );
    assert_eq!(proposal.path, copy.path().join("CLAUDE.md"));
    assert_eq!(proposal.before, CLAUDE);
    assert!(proposal.after.contains("make e2e"));
    assert_eq!(proposal.changes.len(), 1);
    assert_eq!(
        std::fs::read_to_string(copy.path().join("CLAUDE.md")).unwrap(),
        CLAUDE,
        "nothing is written before a person accepts"
    );

    let backup = proposals::accept(state, &proposal.id, jiff::Timestamp::now()).unwrap();
    assert!(backup.starts_with(state.join(proposals::BACKUP_DIR)));
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), CLAUDE);
    assert_eq!(
        std::fs::read_to_string(copy.path().join("CLAUDE.md")).unwrap(),
        proposal.after
    );
    assert!(proposals::list(state).unwrap().is_empty());
}

#[tokio::test]
async fn local_files_stay_out_of_the_pull_request_of_the_files_the_repository_has() {
    let forge = fake();
    let gemini = "# Local\n\n- Keep the staging token in the keychain.\n- Use the slow lane.\n";
    let copy = working_copy("GEMINI.md\n", &[("GEMINI.md", gemini)]);
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path();
    let mut store = Store::open_in(state).unwrap();
    store
        .add_note(
            ("forge", "acme/app"),
            Kind::Procedure,
            "Run the e2e tests with make e2e.",
            "forge/acme/app#5",
        )
        .unwrap();
    let both = Candidate {
        local: Some(copy.path()),
        integration: None,
        ..candidate(&forge, true)
    };
    let target = precheck(&mut store, state, &[both], jiff::Timestamp::now())
        .await
        .unwrap()
        .target
        .unwrap();
    assert_eq!(target.local, ["GEMINI.md"]);
    let names: Vec<&str> = target.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(names, ["CLAUDE.md", "GEMINI.md"]);
    let answer = r#"{"changes": [
        {"op": "add", "file": "CLAUDE.md", "after": 4, "text": "- Run the e2e tests with `make e2e`.", "notes": [1], "reason": "from a worker"},
        {"op": "remove", "file": "GEMINI.md", "items": [3], "reason": "SLOWLANE outdated"}
    ]}"#;
    let plan = job::submit(&store, state, &parse_response(answer).unwrap(), true).unwrap();
    assert!(plan.skipped.is_empty(), "{:?}", plan.skipped);
    let published = publish(&mut store, state, Some(&forge), 1_700_000_000)
        .await
        .unwrap();
    let Published::Opened { proposed, .. } = published else {
        panic!("no pull request: {published:?}");
    };
    assert_eq!(proposed, ["GEMINI.md"]);
    let log = forge.log.lock().unwrap().clone();
    assert_eq!(
        log[0],
        "commit gitoodo/context-1700000000 from main c0ffee: CLAUDE.md@Some(\"blob1\")"
    );
    assert!(
        !log[1].contains("GEMINI") && !log[1].contains("slow lane") && !log[1].contains("SLOWLANE"),
        "the pull request names no local file: {}",
        log[1]
    );
    let waiting = proposals::list(state).unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].file, "GEMINI.md");
    assert!(!waiting[0].after.contains("slow lane"));
}

#[tokio::test]
async fn a_tracked_or_linked_local_file_is_no_local_file() {
    // Not ignored: the repository's own file, curated through the forge only.
    let copy = working_copy("target/\n", &[("CLAUDE.md", CLAUDE)]);
    assert!(proposals::local_files(copy.path()).is_empty());
    // Ignored, but a link: its target is curated.
    let linked = working_copy("CLAUDE.md\nAGENTS.md\n", &[("CLAUDE.md", CLAUDE)]);
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink("CLAUDE.md", linked.path().join("AGENTS.md")).is_ok();
    #[cfg(windows)]
    let made =
        std::os::windows::fs::symlink_file("CLAUDE.md", linked.path().join("AGENTS.md")).is_ok();
    let names: Vec<String> = proposals::local_files(linked.path())
        .into_iter()
        .map(|f| f.path)
        .collect();
    assert_eq!(names, ["CLAUDE.md"], "links made: {made}");
}

/// #2547: duplicate local context files get a merge proposal on every pass of a repository with
/// its switch on, without a forge call or a run; the settings view carries it.
#[tokio::test]
async fn duplicate_local_context_files_get_a_merge_proposal() {
    let forge = fake();
    let copy = working_copy(
        "AGENTS.md\nCLAUDE.md\n",
        &[("CLAUDE.md", CLAUDE), ("AGENTS.md", CLAUDE)],
    );
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path();
    let mut store = Store::open_in(state).unwrap();
    let off = Candidate {
        local: Some(copy.path()),
        integration: None,
        ..candidate(&forge, false)
    };
    let checked = precheck(&mut store, state, &[off], jiff::Timestamp::now())
        .await
        .unwrap();
    assert!(checked.merges.is_empty(), "the switch is off");
    assert!(merges::list(state).unwrap().is_empty());

    let on = Candidate {
        local: Some(copy.path()),
        integration: None,
        ..candidate(&forge, true)
    };
    let checked = precheck(&mut store, state, &[on], jiff::Timestamp::now())
        .await
        .unwrap();
    assert_eq!(checked.merges.len(), 1);
    assert_eq!(checked.merges[0].0, "forge/acme/app");
    let on = Candidate {
        local: Some(copy.path()),
        integration: None,
        ..candidate(&forge, true)
    };
    let again = precheck(&mut store, state, &[on], jiff::Timestamp::now())
        .await
        .unwrap();
    assert!(again.merges.is_empty(), "named once, when it is new");
    let shown = view(&mut store, state, ("forge", "acme/app"), true, None, None)
        .await
        .unwrap();
    assert_eq!(shown.merges.len(), 1);
    assert_eq!(shown.merges[0].similarity, 100);
}
