//! "Release entfernen …" against a real Forgejo (#1512). Ignored by default; see
//! `docs/e2e-forge.md`. Creates a private throwaway repo in the token's own account with two
//! release milestones and open issues in the first, removes the first with its issues going to
//! the second, and checks that every issue moved, that the steps came in order and where the
//! issues went. Prints how long it took. The repo is deleted at the end, also after a failed check.

#![expect(
    clippy::unwrap_used,
    clippy::print_stderr,
    reason = "ignored integration test against a real forge"
)]

use std::sync::Mutex;
use std::time::Instant;

use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::setup::NewRepo;
use gitoodo_core::model::{ForgeKind, NewIssue, Repo};
use gitoodo_core::orchestration::config::Profile;
use gitoodo_core::orchestration::release::Destination;
use gitoodo_core::orchestration::release_remove::{self, Mode, Progress, Removal, Request};

/// Open issues in the release that goes.
const ISSUES: usize = 8;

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

async fn check(forge: &GiteaAdapter, repo: &Repo) {
    forge.create_milestone(repo, "v9.0.0").await.unwrap();
    forge.create_milestone(repo, "v9.1.0").await.unwrap();
    let milestones = forge.milestones(repo).await.unwrap();
    let id = |title: &str| milestones.iter().find(|m| m.title == title).unwrap().id;
    let (gone, kept) = (id("v9.0.0"), id("v9.1.0"));
    let mut numbers = Vec::new();
    for i in 0..ISSUES {
        let issue = forge
            .create_issue(
                repo,
                &NewIssue {
                    title: format!("release issue {i}"),
                    body: String::new(),
                    labels: Vec::new(),
                    assignees: Vec::new(),
                },
            )
            .await
            .unwrap();
        forge
            .set_milestone(repo, issue.number, Some(gone))
            .await
            .unwrap();
        numbers.push(issue.number);
    }
    let state = tempfile::tempdir().unwrap();
    let steps = Mutex::new(Vec::new());
    let started = Instant::now();
    let removal = release_remove::remove(
        forge,
        ForgeKind::Gitea,
        "",
        &Profile::default(),
        state.path(),
        "e2e",
        &repo.full_name,
        Request {
            milestone: gone,
            mode: Mode::Delete,
            open_to: Destination::Release { id: kept },
            unlink_closed: false,
            delete_tag: false,
        },
        &|step| steps.lock().unwrap().push((started.elapsed(), step)),
    )
    .await
    .unwrap();
    eprintln!("removed with {ISSUES} issues in {:?}", started.elapsed());
    let steps = steps.into_inner().unwrap();
    for (at, step) in &steps {
        eprintln!("  {at:?} {step:?}");
    }
    assert!(matches!(removal, Removal::Done(_)), "refused: {removal:?}");
    let Removal::Done(outcome) = removal else {
        return;
    };
    let mut moved = outcome.moved.clone();
    moved.sort_unstable();
    assert_eq!(moved, numbers);
    assert_eq!(outcome.moved_to.as_deref(), Some("v9.1.0"));
    let kinds: Vec<Progress> = steps.iter().map(|(_, s)| *s).collect();
    assert_eq!(
        kinds.first(),
        Some(&Progress::Move {
            done: 0,
            total: ISSUES
        })
    );
    assert_eq!(kinds.last(), Some(&Progress::Milestone));
    assert!(kinds.contains(&Progress::Move {
        done: ISSUES,
        total: ISSUES
    }));
    let after = forge.milestones(repo).await.unwrap();
    assert!(after.iter().all(|m| m.id != gone), "v9.0.0 is still there");
    let target = after.iter().find(|m| m.id == kept).unwrap();
    let mut held: Vec<u64> = forge
        .milestone_issues(repo, target)
        .await
        .unwrap()
        .iter()
        .map(|i| i.issue.number)
        .collect();
    held.sort_unstable();
    assert_eq!(held, numbers, "the issues are in v9.1.0");
}

#[tokio::test]
#[ignore = "needs a real Forgejo: GITOODO_E2E_FORGEJO_URL / GITOODO_E2E_FORGEJO_TOKEN"]
async fn release_removal_against_real_forgejo() {
    let Some((url, token)) = env() else {
        eprintln!("e2e_release_remove skipped: GITOODO_E2E_FORGEJO_URL / _TOKEN not set");
        return;
    };
    let forge = GiteaAdapter::new(&url, &token).unwrap();
    let run = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let repo = forge
        .create_repo(&NewRepo {
            owner: None,
            name: format!("gitoodo-release-remove-{run}"),
            private: true,
            default_branch: "main".into(),
            init: true,
        })
        .await
        .expect("create throwaway repo");
    eprintln!("created {}", repo.full_name);
    let outcome = tokio::spawn({
        let (forge, repo) = (forge.clone(), repo.clone());
        async move { check(&forge, &repo).await }
    })
    .await;
    delete_repo(&url, &token, &repo).await;
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}
