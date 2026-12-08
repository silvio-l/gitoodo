//! Repo list against a real Forgejo. Ignored by default; see `docs/e2e-forge.md`. Lists the
//! token's repos, creates a private throwaway repo in the token's own account, lists again and
//! expects it as new, deletes it and expects it as removed: the same listing and comparison every
//! poll, the sync button and a focused window use. The repo is deleted at the end, also after a
//! failed check.

#![expect(
    clippy::expect_used,
    clippy::print_stderr,
    reason = "ignored integration test against a real forge"
)]

use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::setup::NewRepo;
use gitoodo_core::model::Repo;
use gitoodo_core::sync::repo_list::{diff, sorted_names};

fn env() -> Option<(String, String)> {
    let url = std::env::var("GITOODO_E2E_FORGEJO_URL").ok()?;
    let token = std::env::var("GITOODO_E2E_FORGEJO_TOKEN").ok()?;
    Some((url, token))
}

async fn listing(forge: &GiteaAdapter) -> Vec<String> {
    sorted_names(&forge.list_repos().await.expect("list repos"))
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
async fn a_repo_created_on_the_forge_is_found_and_its_removal_noticed() {
    let Some((url, token)) = env() else {
        eprintln!(
            "e2e_repo_list skipped: GITOODO_E2E_FORGEJO_URL / GITOODO_E2E_FORGEJO_TOKEN not set"
        );
        return;
    };
    let forge = GiteaAdapter::new(&url, &token).unwrap();
    let before = listing(&forge).await;
    eprintln!("listed {} repos before", before.len());
    let run = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let repo = forge
        .create_repo(&NewRepo {
            owner: None,
            name: format!("gitoodo-repo-list-{run}"),
            private: true,
            default_branch: "main".into(),
            init: true,
        })
        .await
        .expect("create throwaway repo");
    eprintln!("created {}", repo.full_name);
    let outcome = tokio::spawn({
        let (forge, name, before) = (forge.clone(), repo.full_name.clone(), before.clone());
        async move {
            let after = listing(&forge).await;
            let change = diff(Some(&before), &after);
            eprintln!("after create: added {:?}", change.added);
            // Other runs may create repos meanwhile: only this one has to be among the new.
            assert!(change.added.contains(&name), "{name} not listed as new");
            after
        }
    })
    .await;
    delete_repo(&url, &token, &repo).await;
    let after = match outcome {
        Ok(after) => after,
        Err(e) => std::panic::resume_unwind(e.into_panic()),
    };
    let gone = listing(&forge).await;
    let change = diff(Some(&after), &gone);
    eprintln!("after delete: removed {:?}", change.removed);
    assert!(
        change.removed.contains(&repo.full_name),
        "{} not listed as removed",
        repo.full_name
    );
}
