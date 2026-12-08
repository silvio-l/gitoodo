//! Rules, house rules and context files are read from the repository's target branch, not from
//! the forge's default branch (#2713, part of #2708): a repository whose default branch is `main`
//! and whose target is `develop` keeps them on `develop`.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::time::Duration;

use base64::Engine as _;
use gitoodo_core::forge::RetryPolicy;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::model::Repo;
use gitoodo_core::{approvals, pr_care, repo_branches, repo_context};
use serde_json::json;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const FAST: RetryPolicy = RetryPolicy {
    max_retries: 0,
    base_delay: Duration::from_millis(1),
    max_delay: Duration::from_millis(1),
};

fn repo() -> Repo {
    Repo {
        full_name: "acme/app".into(),
        owner: "acme".into(),
        size_kb: None,
        forge_id: 1,
        html_url: "http://internal/acme/app".into(),
    }
}

fn file(text: &str) -> serde_json::Value {
    json!({
        "type": "file",
        "sha": "blob1",
        "encoding": "base64",
        "content": base64::engine::general_purpose::STANDARD.encode(text),
    })
}

/// `main` is the forge's default branch with its own copy of every file; `develop` exists and
/// carries the copies that count.
async fn forge() -> (MockServer, GiteaAdapter) {
    let server = MockServer::start().await;
    let get = |p: &'static str| Mock::given(method("GET")).and(path(p));
    get("/api/v1/repos/acme/app")
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"default_branch": "main"})))
        .mount(&server)
        .await;
    for (name, commit) in [("develop", "dev111"), ("main", "main111")] {
        Mock::given(method("GET"))
            .and(path(format!("/api/v1/repos/acme/app/branches/{name}")))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"commit": {"id": commit}})),
            )
            .mount(&server)
            .await;
    }
    for (git_ref, tag) in [("develop", "develop"), ("main", "main")] {
        for (file_path, body) in [
            (
                ".gitoodo/approvals.yml",
                format!("mode: observe\n# {tag}\n"),
            ),
            (".gitoodo/pr-care.md", format!("house rules of {tag}\n")),
        ] {
            get_file(&server, file_path, git_ref, &body).await;
        }
    }
    get_file(&server, "AGENTS.md", "dev111", "context of develop\n").await;
    get_file(&server, "AGENTS.md", "main111", "context of main\n").await;
    get_file(&server, ".gitignore", "dev111", "target/\n").await;
    for git_ref in ["dev111", "main111"] {
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/acme/app/contents"))
            .and(query_param("ref", git_ref))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!([{"name": "AGENTS.md", "type": "file"}])),
            )
            .mount(&server)
            .await;
    }
    let adapter = GiteaAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST);
    (server, adapter)
}

async fn get_file(server: &MockServer, file_path: &str, git_ref: &str, body: &str) {
    Mock::given(method("GET"))
        .and(path(format!("/api/v1/repos/acme/app/contents/{file_path}")))
        .and(query_param("ref", git_ref))
        .respond_with(ResponseTemplate::new(200).set_body_json(file(body)))
        .mount(server)
        .await;
}

#[tokio::test]
async fn the_approval_policy_comes_from_the_target_branch() {
    let (_server, forge) = forge().await;
    let found = approvals::read(&forge, &repo(), Some("develop"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.branch, "develop");
    assert!(found.text.contains("# develop"));
    let default = approvals::read(&forge, &repo(), None)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(default.branch, "main", "no setting follows the default");
}

#[tokio::test]
async fn the_house_rules_come_from_the_target_branch() {
    let (_server, forge) = forge().await;
    let found = pr_care::read(&forge, &repo(), Some("develop"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(found.branch, "develop");
    assert!(found.text.contains("house rules of develop"));
}

#[tokio::test]
async fn the_context_files_come_from_the_target_branch() {
    let (_server, forge) = forge().await;
    let snapshot = repo_context::forge::snapshot(&forge, &repo(), Some("develop"))
        .await
        .unwrap();
    assert_eq!(snapshot.base, "develop");
    assert_eq!(snapshot.base_commit, "dev111");
    assert_eq!(
        snapshot.files[0].content.as_deref(),
        Some("context of develop\n")
    );
}

#[tokio::test]
async fn a_target_branch_that_is_gone_falls_back_to_the_default_branch() {
    let (_server, forge) = forge().await;
    let target = repo_branches::target(&forge, &repo(), Some("gone"))
        .await
        .unwrap();
    assert_eq!(target.as_deref(), Some("main"));
}

#[tokio::test]
async fn cached_house_rules_follow_a_branch_switch() {
    let (_server, forge) = forge().await;
    for branch in ["main", "develop", "main"] {
        let found = pr_care::cached(&forge, &repo(), branch, "a/acme/app")
            .await
            .unwrap();
        assert_eq!(found.branch, branch);
        assert!(found.text.contains(branch));
    }
}

async fn verified_context_copy(
    adapter: &GiteaAdapter,
    copy: &std::path::Path,
) -> gitoodo_core::repository_instructions::LocalContextDirectory {
    let selected = repo();
    assert!(
        std::process::Command::new("git")
            .args(["config", "remote.origin.url", &selected.html_url])
            .current_dir(copy)
            .status()
            .unwrap()
            .success()
    );
    gitoodo_core::repository_instructions::verified_working_copy(
        adapter,
        &selected,
        copy.to_owned(),
    )
    .await
    .unwrap()
    .unwrap()
}

#[tokio::test]
async fn repository_instructions_read_the_target_commit_and_local_context() {
    use gitoodo_core::repository_instructions::sources;

    let (server, forge) = forge().await;
    get_file(
        &server,
        ".gitoodo/pr-care.md",
        "dev111",
        "House rules from develop",
    )
    .await;
    let copy = tempfile::tempdir().unwrap();
    let init = std::process::Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(copy.path())
        .status()
        .unwrap();
    assert!(init.success());
    std::fs::write(
        copy.path().join(".gitignore"),
        "AGENTS.md\nCLAUDE.local.md\n",
    )
    .unwrap();
    std::fs::write(copy.path().join("AGENTS.md"), "Older context").unwrap();
    std::fs::write(copy.path().join("CLAUDE.local.md"), "Local exception").unwrap();
    let sources = sources(
        &forge,
        &repo(),
        Some("develop"),
        Some(&verified_context_copy(&forge, copy.path()).await),
    )
    .await
    .unwrap();
    let shown: Vec<_> = sources
        .sources
        .iter()
        .map(|s| (s.path.as_str(), s.text.as_str(), s.local))
        .collect();
    assert_eq!(
        shown,
        [
            ("AGENTS.md", "context of develop\n", false),
            (".gitoodo/pr-care.md", "House rules from develop", false),
            ("CLAUDE.local.md", "Local exception", true),
        ]
    );
}

#[tokio::test]
async fn repository_without_rules_has_no_repository_sources() {
    use gitoodo_core::repository_instructions::sources;

    let server = MockServer::start().await;
    for (url, body) in [
        ("", json!({"default_branch": "main"})),
        ("/branches/main", json!({"commit": {"id": "main111"}})),
        ("/contents", json!([{"name": "README.md", "type": "file"}])),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("/api/v1/repos/acme/app{url}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
    }
    let adapter = GiteaAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST);
    assert!(
        sources(&adapter, &repo(), None, None)
            .await
            .unwrap()
            .sources
            .is_empty()
    );
}

#[tokio::test]
async fn instructions_find_context_after_the_browsing_limit_and_skip_directories() {
    use gitoodo_core::repository_instructions::sources;

    let server = MockServer::start().await;
    let mut entries: Vec<_> = (0..100)
        .map(|n| json!({"name": format!("{n:03}"), "type": "file"}))
        .collect();
    entries.extend([
        json!({"name": "AGENTS.md", "type": "dir"}),
        json!({"name": "CLAUDE.md", "type": "file"}),
    ]);
    for (url, body) in [
        ("", json!({"default_branch": "main"})),
        ("/branches/main", json!({"commit": {"id": "main111"}})),
        ("/contents", json!(entries)),
        (
            "/contents/AGENTS.md",
            json!([{"name": "README.md", "type": "file"}]),
        ),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("/api/v1/repos/acme/app{url}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
    }
    get_file(&server, "CLAUDE.md", "main111", "Repository context").await;
    let adapter = GiteaAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST);
    let shown = sources(&adapter, &repo(), None, None).await.unwrap();
    assert_eq!(shown.sources.len(), 1);
    assert_eq!(shown.sources[0].path, "CLAUDE.md");
    assert_eq!(shown.sources[0].text, "Repository context");
}

#[cfg(unix)]
#[tokio::test]
async fn instructions_show_the_content_of_an_ignored_context_link() {
    use gitoodo_core::repository_instructions::sources;

    let (_server, forge) = forge().await;
    let copy = tempfile::tempdir().unwrap();
    let init = std::process::Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(copy.path())
        .status()
        .unwrap();
    assert!(init.success());
    std::fs::write(copy.path().join(".gitignore"), "CLAUDE.local.md\n").unwrap();
    std::fs::write(copy.path().join("CLAUDE.md"), "Local rule text").unwrap();
    std::os::unix::fs::symlink("CLAUDE.md", copy.path().join("CLAUDE.local.md")).unwrap();
    let shown = sources(
        &forge,
        &repo(),
        Some("develop"),
        Some(&verified_context_copy(&forge, copy.path()).await),
    )
    .await
    .unwrap();
    assert!(shown.sources.iter().any(|source| {
        source.path == "CLAUDE.local.md" && source.local && source.text == "Local rule text"
    }));
    std::fs::remove_file(copy.path().join("CLAUDE.md")).unwrap();
    let shown = sources(
        &forge,
        &repo(),
        Some("develop"),
        Some(&verified_context_copy(&forge, copy.path()).await),
    )
    .await
    .unwrap();
    assert!(
        shown
            .sources
            .iter()
            .any(|source| source.path == "AGENTS.md")
    );
    assert!(shown.sources.iter().all(|source| !source.local));
    assert!(shown.unreadable_local.is_empty());
}

#[tokio::test]
async fn the_checkout_origin_identifies_the_selected_forge() {
    use gitoodo_core::repository_instructions::verified_working_copy;

    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ssh_url": "ssh://git@[2001:db8::1]:2222/acme/app.git"
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/site"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "ssh_url": "ssh://git@forge.example/acme/site.git"
        })))
        .mount(&server)
        .await;
    let adapter = GiteaAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST);
    let copy = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        assert!(
            std::process::Command::new("git")
                .args(args)
                .current_dir(copy.path())
                .status()
                .unwrap()
                .success()
        );
    };
    git(&["init", "--quiet"]);
    git(&[
        "remote",
        "add",
        "origin",
        "http://forge.example:3000/git/acme/app.git",
    ]);
    let mut selected = repo();
    for (web, matches) in [
        ("http://forge.example:3000/git/acme/app", true),
        ("http://other.example:3000/git/acme/app", false),
        ("http://forge.example:4000/git/acme/app", false),
        ("http://forge.example:3000/other/acme/app", false),
        ("http://forge.example:3000/Git/acme/app", false),
    ] {
        selected.html_url = web.into();
        let verified = verified_working_copy(&adapter, &selected, copy.path().to_owned())
            .await
            .unwrap();
        assert_eq!(verified.is_some(), matches, "{web}");
    }

    git(&[
        "remote",
        "set-url",
        "origin",
        "http://forge.example:3000/git/ACME/App.git",
    ]);
    let mut verified = Vec::new();
    for (name, web) in [
        ("acme/app", "http://forge.example:3000/git/acme/app"),
        ("acme/app.git", "http://forge.example:3000/git/acme/app.git"),
    ] {
        selected.full_name = name.into();
        selected.html_url = web.into();
        verified.push(
            verified_working_copy(&adapter, &selected, copy.path().to_owned())
                .await
                .unwrap()
                .is_some(),
        );
    }
    assert_eq!(verified, [true, false]);
    git(&[
        "remote",
        "set-url",
        "origin",
        "http://forge.example:3000/git/ACME/App.git.git",
    ]);
    assert!(
        verified_working_copy(&adapter, &selected, copy.path().to_owned())
            .await
            .unwrap()
            .is_some()
    );
    selected.full_name = "acme/app".into();
    selected.html_url = "https://forge.example/git/acme/app".into();
    for (origin, matches) in [
        ("ssh://git@[2001:db8::1]:2222/acme/app.git", true),
        ("ssh://git@[2001:db8::2]:2222/acme/app.git", false),
        ("ssh://git@[2001:db8::1]:2223/acme/app.git", false),
    ] {
        git(&["remote", "set-url", "origin", origin]);
        let verified = verified_working_copy(&adapter, &selected, copy.path().to_owned())
            .await
            .unwrap();
        assert_eq!(verified.is_some(), matches, "{origin}");
    }
    selected.full_name = "acme/site".into();
    selected.html_url = "https://forge.example/git/acme/site".into();
    git(&[
        "remote",
        "set-url",
        "origin",
        "git@forge.example:acme/site.git",
    ]);
    assert!(
        verified_working_copy(&adapter, &selected, copy.path().to_owned())
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn github_context_uses_the_commits_root_tree() {
    use gitoodo_core::forge::{ForgeAdapter, github::GithubAdapter};

    let server = MockServer::start().await;
    for (url, body) in [
        ("/git/commits/pinned", json!({"tree": {"sha": "tree1"}})),
        (
            "/git/trees/tree1",
            json!({"tree": [
                {"path": "AGENTS.md", "type": "blob", "mode": "100644"},
                {"path": "CLAUDE.md", "type": "blob", "mode": "120000"}
            ], "truncated": false}),
        ),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("/api/v3/repos/acme/app{url}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
    }
    let adapter = GithubAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST);
    let entries = adapter
        .context_root_entries(&repo(), "pinned")
        .await
        .unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].name, "AGENTS.md");
    assert!(!entries[0].link);
    assert_eq!(entries[1].name, "CLAUDE.md");
    assert!(entries[1].link);
}

#[tokio::test]
async fn gitlab_context_reads_subsequent_pages_at_the_same_commit() {
    use gitoodo_core::forge::{ForgeAdapter, gitlab::GitLabAdapter};

    let server = MockServer::start().await;
    for (page, next, name) in [("1", "2", "README.md"), ("2", "", "AGENTS.md")] {
        Mock::given(method("GET"))
            .and(path("/api/v4/projects/1/repository/tree"))
            .and(query_param("ref", "pinned"))
            .and(query_param("page", page))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("x-next-page", next)
                    .set_body_json(json!([{"name": name, "type": "blob", "mode": "100644"}])),
            )
            .mount(&server)
            .await;
    }
    let adapter = GitLabAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST);
    let entries = adapter
        .context_root_entries(&repo(), "pinned")
        .await
        .unwrap();
    let names: Vec<_> = entries.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["README.md", "AGENTS.md"]);
}

#[tokio::test]
async fn local_rule_read_errors_reach_the_caller() {
    use gitoodo_core::repository_instructions::sources;

    let (server, forge) = forge().await;
    get_file(
        &server,
        ".gitoodo/pr-care.md",
        "dev111",
        "House rules from develop",
    )
    .await;
    let copy = tempfile::tempdir().unwrap();
    assert!(
        std::process::Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(copy.path())
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(copy.path().join(".gitignore"), "CLAUDE.local.md\n").unwrap();
    let local = copy.path().join("CLAUDE.local.md");
    for content in [vec![0xff], vec![b'a'; 1024 * 1024 + 1]] {
        std::fs::write(&local, content).unwrap();
        let shown = sources(
            &forge,
            &repo(),
            Some("develop"),
            Some(&verified_context_copy(&forge, copy.path()).await),
        )
        .await
        .unwrap();
        assert!(
            shown
                .sources
                .iter()
                .any(|source| source.path == "AGENTS.md")
        );
        assert!(
            shown
                .sources
                .iter()
                .any(|source| source.path == ".gitoodo/pr-care.md")
        );
        assert!(shown.sources.iter().all(|source| !source.local));
        assert_eq!(shown.unreadable_local, ["CLAUDE.local.md"]);
    }
}

#[tokio::test]
async fn a_directory_on_the_target_commit_reserves_its_context_name() {
    use gitoodo_core::repository_instructions::sources;

    let server = MockServer::start().await;
    for (url, body) in [
        ("", json!({"default_branch": "main"})),
        ("/branches/main", json!({"commit": {"id": "main111"}})),
        ("/contents", json!([{"name": "AGENTS.md", "type": "dir"}])),
    ] {
        Mock::given(method("GET"))
            .and(path(format!("/api/v1/repos/acme/app{url}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&server)
            .await;
    }
    let adapter = GiteaAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST);
    let copy = tempfile::tempdir().unwrap();
    assert!(
        std::process::Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(copy.path())
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(
        copy.path().join(".gitignore"),
        "AGENTS.md\nCLAUDE.local.md\n",
    )
    .unwrap();
    std::fs::write(copy.path().join("AGENTS.md"), "Another branch").unwrap();
    std::fs::write(copy.path().join("CLAUDE.local.md"), "Applicable rule").unwrap();
    let shown = sources(
        &adapter,
        &repo(),
        None,
        Some(&verified_context_copy(&adapter, copy.path()).await),
    )
    .await
    .unwrap();
    assert_eq!(
        shown
            .sources
            .iter()
            .map(|source| source.path.as_str())
            .collect::<Vec<_>>(),
        ["CLAUDE.local.md"]
    );
}
