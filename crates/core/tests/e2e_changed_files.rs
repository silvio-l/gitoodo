//! Against a real Forgejo (#1576): the overlap wait's forge read, read only. Ignored by default;
//! see `docs/e2e-forge.md`.
//!
//! - `changed_files` names the files a known commit range changes (`GITOODO_E2E_COMPARE`:
//!   `owner/repo base-sha head-sha path-it-changes`; default: the commit of #1593 in this
//!   project's repository, which added `crates/core/src/orchestration/dispatch/overlap.rs`).
//! - The branch listing finds branches by prefix, and `overlap::read_forge` reads the files of a
//!   listed branch against the base without writing anything.

#![expect(
    clippy::unwrap_used,
    reason = "ignored integration test against a real forge"
)]

use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::model::Repo;
use gitoodo_core::orchestration::dispatch::overlap::{
    BranchFiles, ForgeWanted, branch_for, read_forge,
};

const DEFAULT: &str = "internal-repo af7b62fe7ec6ffafab053d96c9a292a6da50569a \
    c9619173102f8fee2a8ae57bff482d489138d5f6 crates/core/src/orchestration/dispatch/overlap.rs";

fn repo(url: &str, full: &str) -> Repo {
    Repo {
        full_name: full.to_owned(),
        owner: full.split('/').next().unwrap().to_owned(),
        forge_id: 0,
        html_url: format!("{url}/{full}"),
        size_kb: None,
    }
}

#[tokio::test]
#[ignore = "needs GITOODO_E2E_FORGEJO_URL and GITOODO_E2E_FORGEJO_TOKEN; see docs/e2e-forge.md"]
async fn the_forge_names_the_files_a_branch_changes() {
    let (Ok(url), Ok(token)) = (
        std::env::var("GITOODO_E2E_FORGEJO_URL"),
        std::env::var("GITOODO_E2E_FORGEJO_TOKEN"),
    ) else {
        eprintln!("skipped: GITOODO_E2E_FORGEJO_URL / GITOODO_E2E_FORGEJO_TOKEN not set");
        return;
    };
    let url = url.trim_end_matches('/').to_owned();
    let forge = GiteaAdapter::new(&url, &token).unwrap();
    let spec = std::env::var("GITOODO_E2E_COMPARE").unwrap_or_else(|_| DEFAULT.to_owned());
    let [full, base, head, path] = spec.split_whitespace().collect::<Vec<_>>()[..] else {
        panic!("GITOODO_E2E_COMPARE: owner/repo base head path");
    };
    let repo = repo(&url, full);

    let files = forge
        .changed_files(&repo, base, head)
        .await
        .expect("compare")
        .expect("the forge compares the two commits");
    eprintln!("changed_files {base:.8}...{head:.8}: {} files", files.len());
    assert!(files.iter().any(|f| f == path), "{path} not in {files:?}");
    // Unknown commits: no answer, no error.
    let unknown = forge
        .changed_files(&repo, base, "0123456789abcdef0123456789abcdef01234567")
        .await;
    eprintln!("unknown head: {unknown:?}");

    // The test repository's branches, found by prefix, read against its base.
    let e2e = repo_from_env(&url);
    let base_branch = std::env::var("GITOODO_E2E_BASE").unwrap_or_else(|_| "dev".to_owned());
    let prefix = std::env::var("GITOODO_E2E_PREFIX").unwrap_or_else(|_| "gitoodo".to_owned());
    let listed = forge.list_branches(&e2e, &prefix).await.expect("branches");
    eprintln!(
        "{} branches under {prefix}/ in {}",
        listed.len(),
        e2e.full_name
    );
    let wanted: Vec<ForgeWanted> = listed
        .iter()
        .filter_map(|b| {
            let rest = b.name.strip_prefix(&format!("{prefix}/"))?;
            let number: u64 = rest.split('-').next()?.parse().ok()?;
            assert!(branch_for(&listed, &prefix, number).is_some());
            Some(ForgeWanted {
                key: format!("e2e/{}#{number}", e2e.full_name),
                number,
                by_title: b.name.clone(),
            })
        })
        .take(3)
        .collect();
    let read = read_forge(
        &forge,
        &e2e,
        (&base_branch, &prefix),
        &wanted,
        &BranchFiles::default(),
        3,
    )
    .await
    .expect("read");
    for (key, files, head) in &read {
        eprintln!("{key} at {head:.8}: {files:?}");
    }
    // Every listed branch that still differs from the base is read, by its number alone.
    assert_eq!(read.len(), wanted.len(), "{read:?}");
}

fn repo_from_env(url: &str) -> Repo {
    let full = std::env::var("GITOODO_E2E_REPO").unwrap_or_else(|_| "silvio/gitoodo-e2e".into());
    repo(url, &full)
}
