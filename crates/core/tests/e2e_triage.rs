//! Triage against a real Forgejo and a real model (`docs/orchestrator/triage.md`). Ignored by
//! default; needs `GITOODO_E2E_FORGEJO_URL` / `GITOODO_E2E_FORGEJO_TOKEN` (`docs/e2e-forge.md`)
//! and an installed, signed-in Claude Code. Creates a private throwaway repo in the token's own
//! account with two older issues (read as the baseline), then four new ones: a clear bug, a vague
//! report, a near-duplicate of an older issue and one that needs an older issue first. One triage
//! pass calls the smallest Claude model once per new issue; the test prints what each issue got
//! and the tokens, checks what a model must get right, and deletes the repo, also after a failed
//! check.

#![expect(
    clippy::unwrap_used,
    clippy::print_stderr,
    reason = "ignored integration test against a real forge and model"
)]

use std::sync::Arc;

use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::setup::NewRepo;
use gitoodo_core::model::{IssueKind, NewIssue, Repo};
use gitoodo_core::orchestration::Target;
use gitoodo_core::orchestration::config::{Config, RepoConfig, RepoState};
use gitoodo_core::store::settings::AiConfig;
use gitoodo_core::triage::agent::CliAgent;
use gitoodo_core::triage::pass::{self, Context};
use gitoodo_core::triage::store::Store;

fn env() -> Option<(String, String)> {
    let url = std::env::var("GITOODO_E2E_FORGEJO_URL").ok()?;
    let token = std::env::var("GITOODO_E2E_FORGEJO_TOKEN").ok()?;
    Some((url, token))
}

async fn delete_repo(url: &str, token: &str, repo: &Repo) {
    let status = reqwest::Client::new()
        .delete(format!(
            "{}/api/v1/repos/{}",
            url.trim_end_matches('/'),
            repo.full_name
        ))
        .header("Authorization", format!("token {token}"))
        .send()
        .await
        .map(|r| r.status().as_u16());
    eprintln!("deleted {}: {status:?}", repo.full_name);
}

async fn issue(forge: &GiteaAdapter, repo: &Repo, title: &str, body: &str) -> u64 {
    forge
        .create_issue(
            repo,
            &NewIssue {
                title: title.into(),
                body: body.into(),
                labels: Vec::new(),
                assignees: Vec::new(),
            },
        )
        .await
        .unwrap()
        .number
}

async fn check(forge: Arc<GiteaAdapter>, repo: Repo, login: String) {
    let state = tempfile::tempdir().unwrap();
    let older_crash = issue(
        &forge,
        &repo,
        "Crash when saving a file whose name has special characters",
        "Saving a document named `report#1.txt` or `a&b.txt` crashes the editor with \
         `PathError: invalid character`. Expected: the file is saved under that name.",
    )
    .await;
    let export_api = issue(
        &forge,
        &repo,
        "Add a REST endpoint that exports a report as CSV",
        "Add `GET /api/reports/{id}/export.csv` returning the report table as CSV with a header \
         row and ISO 8601 dates.",
    )
    .await;
    let mut config = RepoConfig::observed("e2e", &repo.full_name);
    config.state = RepoState::Active;
    config.human = Some(login);
    let target = Target {
        adapter: forge.clone(),
        repo: repo.clone(),
        config,
        writers: Vec::new(),
        asked: None,
    };
    let orchestration = Config::default();
    let ai = AiConfig::default();
    let agent = CliAgent::new();
    let ctx = Context {
        agent: &agent,
        ai: &ai,
        state_dir: state.path(),
        now: time::OffsetDateTime::now_utc(),
        gate: None,
    };
    let first = pass::run(&target, &orchestration, &ctx).await.unwrap();
    assert_eq!(first.baseline, 2, "the older issues are the baseline");
    assert_eq!(first.calls, 0);

    let clear = issue(
        &forge,
        &repo,
        "Settings page throws TypeError when the proxy field is empty",
        "Steps: open Settings → Network, clear the Proxy field, press Save.\n\
         Actual: the page goes blank and the console shows `TypeError: cannot read properties of \
         undefined (reading 'trim')` in `proxy.ts:42`.\n\
         Expected: an empty proxy field means no proxy and saving works.\n\
         Version 2.3.1 on macOS 15.",
    )
    .await;
    let vague = issue(
        &forge,
        &repo,
        "It doesn't work properly",
        "Please fix it, it's annoying.",
    )
    .await;
    let duplicate = issue(
        &forge,
        &repo,
        "Editor crashes on save when the file name contains special characters like #",
        "When I save a file called `notes#2.txt` the editor crashes with `PathError: invalid \
         character`. It should just save the file under that name.",
    )
    .await;
    let dependent = issue(
        &forge,
        &repo,
        "Add an \"Export CSV\" button to the reports page",
        &format!(
            "The reports page needs an \"Export CSV\" button that downloads the report through \
             the new CSV export endpoint from #{export_api}. That endpoint does not exist yet."
        ),
    )
    .await;

    let started = std::time::Instant::now();
    let second = pass::run(&target, &orchestration, &ctx).await.unwrap();
    let took = started.elapsed();
    eprintln!(
        "pass: triaged {:?}, failed {:?}, calls {}, usage {:?}, {:.1} s",
        second.triaged,
        second.failed,
        second.calls,
        second.usage,
        took.as_secs_f64()
    );
    let store = Store::load(state.path());
    for (name, number) in [
        ("clear bug", clear),
        ("vague", vague),
        ("near-duplicate", duplicate),
        ("dependent", dependent),
    ] {
        let now = forge
            .get_issue(&repo, number, IssueKind::Issue)
            .await
            .unwrap();
        let comments = forge
            .list_comments(&repo, number, IssueKind::Issue)
            .await
            .unwrap();
        eprintln!("=== #{number} {name}: labels {:?}", now.labels);
        let record = store
            .issues
            .get(&format!("e2e/{}#{number}", repo.full_name));
        eprintln!(
            "    record: {:?}",
            record.map(|r| (&r.outcome, &r.labels, &r.question, r.duplicate_of))
        );
        if now.body.contains("Depends on") {
            eprintln!("    body: {}", now.body.replace('\n', " ⏎ "));
        }
        for c in comments {
            eprintln!("--- comment by {}:\n{}\n", c.author, c.body);
        }
    }
    assert!(second.failed.is_empty(), "every answer met the schema");
    assert_eq!(second.triaged.len(), 4, "{:?}", second.triaged);
    let clear_labels = forge
        .get_issue(&repo, clear, IssueKind::Issue)
        .await
        .unwrap()
        .labels;
    assert!(
        clear_labels.iter().any(|l| l == "type:bug" || l == "bug"),
        "the clear bug is a bug: {clear_labels:?}"
    );
    assert!(
        clear_labels.iter().any(|l| l.starts_with("priority:p")),
        "{clear_labels:?}"
    );
    let older = forge
        .get_issue(&repo, older_crash, IssueKind::Issue)
        .await
        .unwrap();
    assert!(older.labels.is_empty(), "the baseline is left alone");

    // A second pass changes nothing and calls nothing: the hash cache.
    let third = pass::run(&target, &orchestration, &ctx).await.unwrap();
    assert_eq!(third.calls, 0, "unchanged issues are not triaged again");
}

#[tokio::test]
#[ignore = "needs a real Forgejo and Claude Code: GITOODO_E2E_FORGEJO_URL / GITOODO_E2E_FORGEJO_TOKEN"]
async fn triage_against_real_forgejo_and_model() {
    let Some((url, token)) = env() else {
        eprintln!(
            "e2e_triage skipped: GITOODO_E2E_FORGEJO_URL / GITOODO_E2E_FORGEJO_TOKEN not set"
        );
        return;
    };
    let forge = Arc::new(GiteaAdapter::new(&url, &token).unwrap());
    let login = forge.current_user().await.unwrap().login;
    let run = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let repo = forge
        .create_repo(&NewRepo {
            owner: None,
            name: format!("gitoodo-triage-{run}"),
            private: true,
            default_branch: "main".into(),
            init: true,
        })
        .await
        .expect("create throwaway repo");
    eprintln!("created {}", repo.full_name);
    let outcome = tokio::spawn(check(forge.clone(), repo.clone(), login)).await;
    if std::env::var("GITOODO_E2E_KEEP_REPO").is_err() {
        delete_repo(&url, &token, &repo).await;
    }
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}
