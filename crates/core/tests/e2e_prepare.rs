//! Switching the autopilot on against a real Forgejo (#380). Ignored by default; see
//! `docs/e2e-forge.md`. Creates a private throwaway repo in the token's own account that the
//! worker account (`GITOODO_E2E_WORKER_LOGIN`, an existing user) cannot see, prepares it as the
//! app does after the switch, and expects the worker's write access and every catalog label; a
//! second run changes nothing. The repo is deleted at the end, also after a failed check.

#![expect(
    clippy::expect_used,
    clippy::print_stderr,
    reason = "ignored integration test against a real forge"
)]

use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::http::Secret;
use gitoodo_core::forge::setup::NewRepo;
use gitoodo_core::forge::worker_setup::Provisioner;
use gitoodo_core::model::{ForgeKind, Repo};
use gitoodo_core::orchestration::config::Profile;
use gitoodo_core::orchestration::prepare::{self, Labels, OwnerGrant, WorkerAccess};

fn env() -> Option<(String, String, String)> {
    let url = std::env::var("GITOODO_E2E_FORGEJO_URL").ok()?;
    let token = std::env::var("GITOODO_E2E_FORGEJO_TOKEN").ok()?;
    let worker = std::env::var("GITOODO_E2E_WORKER_LOGIN").ok()?;
    Some((url, token, worker))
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

async fn check(url: String, token: String, worker: String, repo: Repo) {
    let owner = GiteaAdapter::new(&url, &token).expect("adapter");
    let before = owner.user_permission(&repo, &worker).await;
    eprintln!("worker permission before: {before:?}");
    assert!(
        !before.is_ok_and(|p| p.trusted()),
        "the worker could write before"
    );
    let grant = OwnerGrant {
        kind: ForgeKind::Gitea,
        base_url: url.clone(),
        owner: Provisioner::new(ForgeKind::Gitea, &url, &token).expect("provisioner"),
        worker_token: None::<Secret>,
    };
    let profile = Profile::default();
    let first = prepare::prepare(&owner, &repo, Some((&worker, &grant)), &profile).await;
    eprintln!("first: {first:?}");
    assert_eq!(
        first.access,
        WorkerAccess::Granted {
            login: worker.clone()
        }
    );
    assert!(matches!(first.labels, Labels::Created { count } if count > 0));
    let after = owner.user_permission(&repo, &worker).await;
    eprintln!("worker permission after: {after:?}");
    assert!(after.is_ok_and(|p| p.trusted()), "the worker cannot write");
    let held: Vec<String> = owner
        .repo_labels(&repo)
        .await
        .expect("labels")
        .into_iter()
        .map(|l| l.spec.name)
        .collect();
    for spec in profile.catalog() {
        assert!(held.contains(&spec.name), "label {} missing", spec.name);
    }
    let second = prepare::prepare(&owner, &repo, Some((&worker, &grant)), &profile).await;
    eprintln!("second: {second:?}");
    assert_eq!(second.access, WorkerAccess::Present { login: worker });
    assert_eq!(second.labels, Labels::Present);
}

#[tokio::test]
#[ignore = "needs a real Forgejo: GITOODO_E2E_FORGEJO_URL / _TOKEN / GITOODO_E2E_WORKER_LOGIN"]
async fn switching_on_gives_the_worker_access_and_the_labels_once() {
    let Some((url, token, worker)) = env() else {
        eprintln!("e2e_prepare skipped: GITOODO_E2E_FORGEJO_URL / _TOKEN / _WORKER_LOGIN not set");
        return;
    };
    let forge = GiteaAdapter::new(&url, &token).expect("adapter");
    let run = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_secs();
    let repo = forge
        .create_repo(&NewRepo {
            owner: None,
            name: format!("gitoodo-prepare-{run}"),
            private: true,
            default_branch: "main".into(),
            init: true,
        })
        .await
        .expect("create throwaway repo");
    eprintln!("created {}", repo.full_name);
    let outcome = tokio::spawn(check(url.clone(), token.clone(), worker, repo.clone())).await;
    delete_repo(&url, &token, &repo).await;
    if let Err(err) = outcome {
        std::panic::resume_unwind(err.into_panic());
    }
}
