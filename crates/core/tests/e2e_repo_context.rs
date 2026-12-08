//! Against a real Forgejo (#2241): one run of the context optimisation end to end, with a scripted
//! session instead of an agent. Ignored by default; see `docs/e2e-forge.md`.
//!
//! Two repository notes wait for the test repository (`GITOODO_E2E_REPO`, default
//! `silvio/gitoodo-e2e`): the precheck measures its context files on the forge and
//! picks it, the session reads the input and takes one note into the context file and skips the
//! other, and the publication commits onto a new `gitoodo/context-…` branch and opens the pull
//! request with the token table. While it is open, a new note and a request start no second run.
//! The test then closes the pull request, deletes its branch, and the next check settles the run as
//! closed. With `GITOODO_E2E_KEEP_PULL=1` the pull request stays open for a look.

#![expect(
    clippy::print_stderr,
    clippy::too_many_lines,
    reason = "ignored integration test against a real forge: one run, step by step, reported"
)]

use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge_language::Locale;
use gitoodo_core::memory::{Kind, Store};
use gitoodo_core::model::IssueKind;
use gitoodo_core::repo_context::pass::{self, Candidate, Published};
use gitoodo_core::repo_context::runs::RunState;
use gitoodo_core::repo_context::{job, plan};

const ACCOUNT: &str = "e2e";

async fn delete_branch(url: &str, token: &str, repo: &str, branch: &str) {
    let status = reqwest::Client::new()
        .delete(format!("{url}/api/v1/repos/{repo}/branches/{branch}"))
        .header("Authorization", format!("token {token}"))
        .send()
        .await
        .map(|r| r.status().as_u16());
    eprintln!("deleted branch {branch}: {status:?}");
}

#[tokio::test]
#[ignore = "needs GITOODO_E2E_FORGEJO_URL and GITOODO_E2E_FORGEJO_TOKEN; see docs/e2e-forge.md"]
async fn a_due_repository_gets_one_context_pull_request_and_no_second_run_while_it_is_open() {
    let (Ok(url), Ok(token)) = (
        std::env::var("GITOODO_E2E_FORGEJO_URL"),
        std::env::var("GITOODO_E2E_FORGEJO_TOKEN"),
    ) else {
        eprintln!("skipped: GITOODO_E2E_FORGEJO_URL / GITOODO_E2E_FORGEJO_TOKEN not set");
        return;
    };
    let url = url.trim_end_matches('/').to_owned();
    let full = std::env::var("GITOODO_E2E_REPO").unwrap_or_else(|_| "silvio/gitoodo-e2e".into());
    let keep = std::env::var("GITOODO_E2E_KEEP_PULL").is_ok_and(|v| v == "1");
    let forge = GiteaAdapter::new(&url, &token).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let state = dir.path();
    let mut store = Store::open_in(state).unwrap();
    let candidates = [Candidate {
        account: ACCOUNT,
        repo: &full,
        enabled: true,
        locale: Locale::En,
        adapter: Some(&forge as &dyn ForgeAdapter),
        local: None,
        integration: None,
    }];
    let key = (ACCOUNT, full.as_str());
    let now = jiff::Timestamp::now();

    // Nothing waits: measured, not due.
    let idle = pass::precheck(&mut store, state, &candidates, now)
        .await
        .unwrap();
    assert!(idle.problems.is_empty(), "{:?}", idle.problems);
    assert!(idle.target.is_none());
    let measured = store.context_size(ACCOUNT, &full).unwrap().unwrap();
    eprintln!(
        "measured {full}: {} tokens in {:?}",
        measured.tokens, measured.files
    );

    // Two notes from workers: due.
    let (take, _) = store
        .add_note(
            key,
            Kind::Procedure,
            "Run the unit tests with `python -m unittest` from the repository root; they need no \
             network.",
            &format!("{ACCOUNT}/{full}#1637"),
        )
        .unwrap();
    let (skip, _) = store
        .add_note(
            key,
            Kind::Fact,
            "primes.py has is_prime(n).",
            &format!("{ACCOUNT}/{full}#1637"),
        )
        .unwrap();
    let checked = pass::precheck(&mut store, state, &candidates, now)
        .await
        .unwrap();
    let target = checked.target.expect("due with waiting notes");
    eprintln!(
        "target: base {} at {}, files {:?}, why {:?}",
        target.base,
        target.base_commit,
        target.files.iter().map(|f| &f.path).collect::<Vec<_>>(),
        target.why
    );

    // The scripted session: reads the input and answers in the documented format.
    let input = job::input(&store, state).unwrap();
    let file = input.files.first().expect("a context file to curate");
    let after = file
        .items
        .last()
        .map_or(String::new(), |i| format!(", \"after\": {}", i.id));
    let answer = format!(
        r#"{{"changes": [{{"op": "add", "file": "{}"{after}, "text": "- Run the unit tests with `python -m unittest` from the repository root; they need no network.", "notes": [{}], "reason": "Workers had to find out how the tests run."}}],
            "skipped_notes": [{{"note": {}, "reason": "The code shows it."}}]}}"#,
        file.path, take.id, skip.id
    );
    let response = plan::parse_response(&answer).unwrap();
    let checked_plan = job::submit(&store, state, &response, false).unwrap();
    assert!(
        checked_plan.skipped.is_empty(),
        "{:?}",
        checked_plan.skipped
    );
    let plan = job::submit(&store, state, &response, true).unwrap();
    eprintln!(
        "plan: {} change(s), {} -> {} tokens",
        plan.changes.len(),
        plan.tokens_before,
        plan.tokens_after
    );
    assert!(plan.tokens_after > plan.tokens_before);

    let stamp = jiff::Timestamp::now().as_second();
    let published = pass::publish(&mut store, state, Some(&forge), stamp)
        .await
        .unwrap();
    let Published::Opened {
        pull, url: link, ..
    } = published
    else {
        panic!("no pull request: {published:?}");
    };
    eprintln!("opened {link}");
    let branch = gitoodo_core::repo_context::forge::branch_name(stamp);
    let repo = gitoodo_core::model::Repo {
        full_name: full.clone(),
        owner: full.split('/').next().unwrap().to_owned(),
        forge_id: 0,
        html_url: format!("{url}/{full}"),
        size_kb: None,
    };
    let body = forge
        .get_issue(&repo, pull, IssueKind::Pull)
        .await
        .unwrap()
        .body;
    assert!(
        body.contains(&format!(
            "| **Total** | **{}** | **{}** |",
            plan.tokens_before, plan.tokens_after
        )),
        "{body}"
    );
    assert!(body.contains("The code shows it."), "{body}");
    assert!(store.notes(ACCOUNT, &full, true).unwrap().is_empty());

    // While it is open: a new note and a request start no second run.
    store
        .add_note(
            key,
            Kind::Fact,
            "The CI job runs on every push.",
            &format!("{ACCOUNT}/{full}#1635"),
        )
        .unwrap();
    job::request(state, state, ACCOUNT, &full).unwrap();
    let blocked = pass::precheck(&mut store, state, &candidates, now)
        .await
        .unwrap();
    assert!(
        blocked.target.is_none(),
        "a second run while #{pull} is open"
    );
    assert!(blocked.settled.is_empty());
    eprintln!("no second run while #{pull} is open");

    if keep {
        eprintln!("kept open: {link} (branch {branch})");
        return;
    }
    forge
        .close_issue(&repo, pull, IssueKind::Pull)
        .await
        .unwrap();
    delete_branch(&url, &token, &full, &branch).await;
    // Closed: the run settles, and the request starts the next one.
    let next = pass::precheck(&mut store, state, &candidates, now)
        .await
        .unwrap();
    assert_eq!(
        next.settled,
        [(format!("{ACCOUNT}/{full}"), RunState::Closed)]
    );
    assert!(next.target.is_some());
    eprintln!("closed {link}; the next check settles the run and may run again");
}
