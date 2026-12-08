//! A test machine as CI runner against a real Forgejo and a real Linux machine. Ignored by
//! default; see `docs/e2e-forge.md`. Previews, installs and registers the runner for the test
//! repository on the machine (`GITOODO_E2E_RUNNER_SSH`, an SSH target with a systemd user
//! session), expects it registered, its service running and the forge listing it online with the
//! `gitoodo-gate` label the repository setup's gate picks, installs it again without a new
//! registration, then removes it and expects it gone at the forge and on the machine. The removal
//! also runs after a failed check.

#![expect(
    clippy::unwrap_used,
    reason = "ignored integration test against a real forge and machine"
)]

use std::time::{Duration, Instant};

use gitoodo_core::ci_runner::{self, CiRunnerConfig, Forge, GATE_LABEL, ServiceKind};
use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::runner_api::{RunnerApi, RunnerScope};
use gitoodo_core::model::{ForgeKind, Repo};
use gitoodo_core::orchestration::config::HostConfig;
use gitoodo_core::repo_setup::{Runner, pick_runner};
use gitoodo_core::satellite_host::Tools;

struct Env {
    url: String,
    token: String,
    repo: String,
    ssh: String,
}

fn env() -> Option<Env> {
    Some(Env {
        url: std::env::var("GITOODO_E2E_FORGEJO_URL").ok()?,
        token: std::env::var("GITOODO_E2E_FORGEJO_TOKEN").ok()?,
        repo: std::env::var("GITOODO_E2E_REPO").unwrap_or_else(|_| "silvio/gitoodo-e2e".to_owned()),
        ssh: std::env::var("GITOODO_E2E_RUNNER_SSH").ok()?,
    })
}

/// Whether the runner's folder is still on the machine.
fn folder_left(ssh: &str) -> bool {
    let out = std::process::Command::new("ssh")
        .args([
            "-o",
            "BatchMode=yes",
            ssh,
            "test -e \"$HOME/.local/share/gitoodo-ci-runner\" && echo left || echo gone",
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).contains("left")
}

#[tokio::test]
#[ignore = "needs a real Forgejo and a Linux machine; see docs/e2e-forge.md"]
async fn test_machine_as_ci_runner() {
    let Some(env) = env() else {
        assert!(
            std::env::var("GITOODO_E2E_REQUIRED").is_err(),
            "GITOODO_E2E_REQUIRED is set but the credentials are missing"
        );
        eprintln!("skipped: GITOODO_E2E_FORGEJO_URL/_TOKEN or GITOODO_E2E_RUNNER_SSH missing");
        return;
    };
    let mut host = HostConfig {
        name: format!("e2e-{}", std::process::id()),
        ssh: env.ssh.clone(),
        ..HostConfig::default()
    };
    let scope = RunnerScope::Repo {
        full_name: env.repo.clone(),
    };
    let api = RunnerApi::new(ForgeKind::Gitea, &env.url, &env.token).unwrap();
    let tools = Tools::from_env();
    let forge = Forge {
        account: "e2e",
        kind: ForgeKind::Gitea,
        base_url: &env.url,
        api: &api,
    };

    // The preview: nothing changes yet.
    let (plan, _) = ci_runner::plan(&tools, &host, &forge, &scope)
        .await
        .unwrap();
    eprintln!(
        "plan: {} {} from {} ({}), {} as {:?} for {}, labels {:?}",
        plan.program,
        plan.version,
        plan.download_url,
        plan.sha256,
        plan.install_dir,
        plan.service,
        plan.user,
        plan.labels
    );
    assert_eq!(plan.service, ServiceKind::SystemdUser);
    assert!(plan.labels.iter().any(|l| l == GATE_LABEL));
    assert_eq!(plan.sha256.len(), 64);
    assert!(plan.existing.is_none(), "the machine is already a runner");
    assert!(!folder_left(&env.ssh), "the preview installed something");

    let installed = ci_runner::install(&tools, &host, &forge, &scope, &plan.sha256).await;
    let config: Option<CiRunnerConfig> = installed.as_ref().ok().map(|i| i.config.clone());
    eprintln!(
        "install: {:?}",
        installed.as_ref().map(|i| (i.registered, i.linger))
    );
    host.ci_runner.clone_from(&config);

    // The checks run in a task of their own, so the removal below runs after a failure too.
    let checks = {
        let (tools, host, scope, url, token, repo) = (
            Tools::from_env(),
            host.clone(),
            scope.clone(),
            env.url.clone(),
            env.token.clone(),
            env.repo.clone(),
        );
        tokio::spawn(async move {
            let config = host.ci_runner.clone().expect("installed");
            let api = RunnerApi::new(ForgeKind::Gitea, &url, &token).unwrap();
            let status = ci_runner::status(&tools, &host, &url, Some(&api))
                .await
                .unwrap();
            eprintln!(
                "status: version {}, registered {}, service {}, linger {:?}, online {:?}",
                status.version, status.registered, status.service, status.linger, status.online
            );
            assert!(status.registered);
            assert_eq!(status.service, "running");
            assert_eq!(status.version, config.version);

            // The forge lists it online with the gate's label.
            let deadline = Instant::now() + Duration::from_secs(90);
            let listed = loop {
                let listed = api.list(&scope).await.unwrap();
                let ours = listed.into_iter().find(|r| r.name == config.name);
                if ours.as_ref().is_some_and(|r| r.online) || Instant::now() > deadline {
                    break ours;
                }
                tokio::time::sleep(Duration::from_secs(3)).await;
            };
            let listed = listed.expect("the forge lists the runner");
            eprintln!(
                "forge: id {}, online {}, labels {:?}",
                listed.id, listed.online, listed.labels
            );
            assert!(listed.online);
            assert_eq!(Some(listed.id), config.forge_id);
            let adapter = GiteaAdapter::new(&url, &token).unwrap();
            let owner = repo.rsplit_once('/').unwrap().0.to_owned();
            let found = adapter
                .ci_runners(&Repo {
                    html_url: format!("{url}/{repo}"),
                    full_name: repo,
                    owner,
                    forge_id: 0,
                    size_kb: None,
                })
                .await
                .unwrap();
            assert_eq!(
                pick_runner(&found, Some(GATE_LABEL)),
                Runner::Found(GATE_LABEL.to_owned())
            );

            // Again: the registration stays.
            let api = RunnerApi::new(ForgeKind::Gitea, &url, &token).unwrap();
            let forge = Forge {
                account: "e2e",
                kind: ForgeKind::Gitea,
                base_url: &url,
                api: &api,
            };
            let (again, _) = ci_runner::plan(&tools, &host, &forge, &scope)
                .await
                .unwrap();
            assert!(again.existing.is_some());
            let second = ci_runner::install(&tools, &host, &forge, &scope, &again.sha256)
                .await
                .unwrap();
            assert!(!second.registered, "a second install registered anew");
            assert_eq!(second.config.forge_id, config.forge_id);
        })
        .await
    };

    // Removal: always, also after a failed check or install.
    if host.ci_runner.is_none() {
        // A failed install may have left a registration under the machine's runner name.
        host.ci_runner = Some(CiRunnerConfig {
            account: "e2e".into(),
            runner: ci_runner::RunnerKind::Forgejo,
            scope: scope.clone(),
            name: ci_runner::runner_name(&host.name),
            labels: Vec::new(),
            version: plan.version.clone(),
            forge_id: None,
        });
    }
    let removed = ci_runner::remove(&tools, &host, &forge).await;
    eprintln!("remove: {removed:?}");
    let left = api
        .list(&scope)
        .await
        .unwrap()
        .into_iter()
        .any(|r| r.name == ci_runner::runner_name(&host.name));
    let folder = folder_left(&env.ssh);

    installed.unwrap();
    checks.unwrap();
    removed.unwrap();
    assert!(!left, "the runner is still registered at the forge");
    assert!(!folder, "the runner's folder is still on the machine");
}
