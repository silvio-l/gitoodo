//! The repository setup against a real Forgejo: the base branch rule and the gate check.
//! Ignored by default; see `docs/e2e-forge.md`. It creates a private throwaway repo in the
//! token's own account, sets it up the way "New project" does, and checks four things:
//! - nobody may push to the base branch directly, Gitoodo's own account included;
//! - the gate workflow runs on a runner the forge lists;
//! - its check is required only together with that workflow;
//! - a pull request reports the check and still merges through the API under the locked rule.
//!
//! Afterwards the readiness checklist has nothing to change on the rule. A second test locks the
//! base branch first (ki-einfach-verstehen, 2026-12-04): the workflow then comes as a pull request,
//! a second run opens no other, and after its merge the check is required. The repo is deleted
//! at the end, also after a failed check. It needs an online runner the token can see; it waits
//! up to five minutes for the gate job.

#![expect(
    clippy::unwrap_used,
    clippy::print_stderr,
    reason = "ignored integration test against a real forge"
)]

use std::time::Duration;

use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::settings::{Pushers, SettingFix};
use gitoodo_core::forge::setup::NewRepo;
use gitoodo_core::model::{ChecksState, ForgeKind, MergeMethod, NewPull, PullState, Repo};
use gitoodo_core::readiness::{self, ItemId, State};
use gitoodo_core::repo_setup::{self, GATE_CHECK, SetupProfile, StepKind, Target, gate_context};

fn env() -> Option<(String, String)> {
    let url = std::env::var("GITOODO_E2E_FORGEJO_URL").ok()?;
    let token = std::env::var("GITOODO_E2E_FORGEJO_TOKEN").ok()?;
    Some((url, token))
}

/// Writes `path` onto a new branch `branch` cut from `from`, through the contents API.
async fn commit_on_new_branch(url: &str, token: &str, repo: &Repo, from: &str, branch: &str) {
    let status = reqwest::Client::new()
        .post(format!(
            "{}/api/v1/repos/{}/contents/change.txt",
            url.trim_end_matches('/'),
            repo.full_name
        ))
        .header("Authorization", format!("token {token}"))
        .json(&serde_json::json!({"branch": from, "new_branch": branch,
            "content": "Y2hhbmdlCg==", "message": "A change"}))
        .send()
        .await
        .unwrap()
        .status();
    assert!(status.is_success(), "new branch: {status}");
}

async fn check(url: &str, token: &str, forge: &GiteaAdapter, repo: &Repo) {
    seed_project(forge, repo).await;
    let profile = SetupProfile::recommended("dev", None, Vec::new());
    let target = Target {
        full_name: repo.full_name.clone(),
        create: None,
    };
    let results = repo_setup::apply(forge, ForgeKind::Gitea, &target, &profile)
        .await
        .unwrap();
    for r in &results {
        eprintln!("  {:?} done={} skipped={:?}", r.kind, r.done, r.skipped);
    }
    assert!(results.iter().all(|r| r.done), "{results:?}");
    let kinds: Vec<StepKind> = results.iter().map(|r| r.kind).collect();
    let at = |k: StepKind| kinds.iter().position(|x| *x == k).unwrap();
    assert!(at(StepKind::CiWorkflow) < at(StepKind::RequireGateCheck));
    // The file is written while the branch still takes pushes.
    assert!(at(StepKind::CiWorkflow) < at(StepKind::ProtectBase));

    let rules = forge.branch_rules(repo, "dev").await.unwrap();
    eprintln!(
        "  rule: direct {:?}, force {:?}, checks {:?}",
        rules.direct_push, rules.force_push, rules.required_contexts
    );
    assert_eq!(rules.direct_push, Some(Pushers::Nobody));
    assert_eq!(rules.force_push, Some(Pushers::Nobody));
    let context = gate_context(ForgeKind::Gitea, GATE_CHECK);
    assert_eq!(rules.required_contexts, Some(vec![context.clone()]));
    // The locked rule refuses a direct write, Gitoodo's own included.
    let refused = forge
        .put_repo_file(repo, "direct.txt", "dev", "x", "Direct")
        .await;
    assert!(refused.is_err(), "direct push went through");

    commit_on_new_branch(url, token, repo, "dev", "change").await;
    let pull = forge
        .open_pull(
            repo,
            &NewPull {
                title: "A change".into(),
                body: String::new(),
                head: "change".into(),
                base: "dev".into(),
            },
        )
        .await
        .unwrap();
    let number = pull.number;
    let mut state = ChecksState::None;
    for _ in 0..60 {
        let checks = forge.required_checks(repo, number).await.unwrap();
        state = checks
            .checks
            .iter()
            .find(|c| c.name == context)
            .map_or(ChecksState::None, |c| c.state);
        if matches!(state, ChecksState::Success | ChecksState::Failure) {
            break;
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
    eprintln!("  gate check on #{number}: {state:?}");
    assert_eq!(state, ChecksState::Success, "the gate job did not report");
    let head = forge.pull_head_sha(repo, number).await.unwrap();
    forge
        .merge_pull(repo, number, MergeMethod::Squash, Some(&head))
        .await
        .unwrap();
    assert_eq!(
        forge.pull_state(repo, number).await.unwrap(),
        PullState::Merged
    );

    let items = readiness::check(
        forge,
        ForgeKind::Gitea,
        &repo.full_name,
        &repo_setup::readiness_profile(&profile),
    )
    .await
    .unwrap();
    for id in [ItemId::BranchProtection, ItemId::BasePush] {
        let item = items.iter().find(|i| i.id == id);
        eprintln!("  readiness {id:?}: {item:?}");
        assert!(item.is_none_or(|i| i.state == State::Fits), "{id:?}");
    }
    assert!(
        items
            .iter()
            .filter(|i| i.id == ItemId::ReportingChecks)
            .all(|i| i.state == State::Fits)
    );
}

/// The base branch locked before the setup: the workflow arrives as a pull request.
async fn check_locked(forge: &GiteaAdapter, repo: &Repo) {
    seed_project(forge, repo).await;
    forge
        .put_repo_file(
            repo,
            "AGENTS.md",
            "dev",
            "# Project instructions\n",
            "Add context",
        )
        .await
        .unwrap();
    let profile = SetupProfile::recommended("dev", None, Vec::new());
    let target = Target {
        full_name: repo.full_name.clone(),
        create: None,
    };
    forge
        .apply_setting(repo, &SettingFix::ProtectBranch("dev".into()))
        .await
        .unwrap();
    let rules = forge.branch_rules(repo, "dev").await.unwrap();
    assert_eq!(rules.direct_push, Some(Pushers::Nobody));
    let plan = repo_setup::plan(forge, ForgeKind::Gitea, &target, &profile)
        .await
        .unwrap();
    let ci = plan
        .steps
        .iter()
        .find(|s| s.kind == StepKind::CiWorkflow)
        .unwrap();
    assert!(ci.via_pull, "{plan:?}");
    let results = repo_setup::apply(forge, ForgeKind::Gitea, &target, &profile)
        .await
        .unwrap();
    for r in &results {
        eprintln!(
            "  {:?} done={} skipped={:?} pull={:?} missing={:?}",
            r.kind, r.done, r.skipped, r.pull, r.missing_permission
        );
    }
    let ci = results
        .iter()
        .find(|r| r.kind == StepKind::CiWorkflow)
        .unwrap();
    assert!(ci.done, "{ci:?}");
    let pull = ci.pull.clone().unwrap();
    let gate = results
        .iter()
        .find(|r| r.kind == StepKind::RequireGateCheck)
        .unwrap();
    assert_eq!(gate.skipped, Some("workflow-pull"));
    assert!(results.iter().all(|r| r.fine()), "{results:?}");

    // A second run links the open pull request and opens no other.
    let again = repo_setup::apply(forge, ForgeKind::Gitea, &target, &profile)
        .await
        .unwrap();
    let ci = again
        .iter()
        .find(|r| r.kind == StepKind::CiWorkflow)
        .unwrap();
    assert_eq!(ci.skipped, Some("pull-open"), "{again:?}");
    assert_eq!(ci.settings_url.as_deref(), Some(pull.url.as_str()));
    let open = forge.open_pulls_into(repo, "dev", 10).await.unwrap();
    assert_eq!(open, vec![pull.number]);

    let head = forge.pull_head_sha(repo, pull.number).await.unwrap();
    forge
        .merge_pull(repo, pull.number, MergeMethod::Squash, Some(&head))
        .await
        .unwrap();
    let plan = repo_setup::plan(forge, ForgeKind::Gitea, &target, &profile)
        .await
        .unwrap();
    eprintln!("  after the merge: {plan:?}");
    assert!(!plan.steps.iter().any(|s| s.kind == StepKind::CiWorkflow));
    assert!(
        plan.steps
            .iter()
            .any(|s| s.kind == StepKind::RequireGateCheck)
    );
}

async fn seed_project(forge: &GiteaAdapter, repo: &Repo) {
    forge
        .put_repo_file(
            repo,
            "package.json",
            "dev",
            r#"{"name":"gate-fixture","version":"1.0.0","scripts":{"test:unit":"node --test"}}"#,
            "Add Node.js project",
        )
        .await
        .unwrap();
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

#[tokio::test]
#[ignore = "needs a real Forgejo: GITOODO_E2E_FORGEJO_URL / GITOODO_E2E_FORGEJO_TOKEN"]
async fn gate_setup_against_real_forgejo() {
    let Some((url, token)) = env() else {
        eprintln!(
            "e2e_gate_setup skipped: GITOODO_E2E_FORGEJO_URL / GITOODO_E2E_FORGEJO_TOKEN not set"
        );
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
            name: format!("gitoodo-gate-{run}"),
            private: true,
            default_branch: "dev".into(),
            init: true,
        })
        .await
        .expect("create throwaway repo");
    eprintln!("created {}", repo.full_name);
    let outcome = tokio::spawn({
        let (forge, repo, url, token) = (forge.clone(), repo.clone(), url.clone(), token.clone());
        async move { check(&url, &token, &forge, &repo).await }
    })
    .await;
    delete_repo(&url, &token, &repo).await;
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}

#[tokio::test]
#[ignore = "needs a real Forgejo: GITOODO_E2E_FORGEJO_URL / GITOODO_E2E_FORGEJO_TOKEN"]
async fn locked_base_gets_the_workflow_as_a_pull_request() {
    let Some((url, token)) = env() else {
        eprintln!(
            "e2e_gate_setup skipped: GITOODO_E2E_FORGEJO_URL / GITOODO_E2E_FORGEJO_TOKEN not set"
        );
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
            name: format!("gitoodo-gate-locked-{run}"),
            private: true,
            default_branch: "dev".into(),
            init: true,
        })
        .await
        .expect("create throwaway repo");
    eprintln!("created {}", repo.full_name);
    let outcome = tokio::spawn({
        let (forge, repo) = (forge.clone(), repo.clone());
        async move { check_locked(&forge, &repo).await }
    })
    .await;
    delete_repo(&url, &token, &repo).await;
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}
