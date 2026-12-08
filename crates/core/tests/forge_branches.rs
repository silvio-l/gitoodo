//! Remote branch calls of the hygiene (#771) on all three forge families: list `<prefix>/*`
//! branches, open pull heads, delete (and a branch that is gone already is fine); the open and
//! merged pull requests by branch of the Storage page (#1543).

use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::branches::{BranchPull, PullOpen, RemoteBranch};
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::github::GithubAdapter;
use gitoodo_core::forge::gitlab::GitLabAdapter;
use gitoodo_core::model::Repo;
use serde_json::json;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "s3cr3t-token-value";

fn repo() -> Repo {
    Repo {
        full_name: "acme/app".into(),
        owner: "acme".into(),
        size_kb: None,
        forge_id: 7,
        html_url: "http://internal/acme/app".into(),
    }
}

#[tokio::test]
async fn gitea_lists_filters_and_deletes() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/branches"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"name": "dev", "commit": {"timestamp": "2026-11-01T00:00:00Z"}},
            {"name": "gitoodo/3-fix", "commit": {"timestamp": "2026-11-16T10:00:00Z"}},
            {"name": "gitoodo-backup/3-fix-1", "commit": {"timestamp": "2026-11-16T10:00:00Z"}},
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls"))
        .and(query_param("state", "open"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!([{"number": 4, "head": {"ref": "gitoodo/4-x"}}])),
        )
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v1/repos/acme/app/branches/gitoodo/3-fix"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v1/repos/acme/app/branches/gitoodo/9-gone"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let forge = GiteaAdapter::new(&server.uri(), TOKEN).unwrap();
    assert_eq!(
        forge.list_branches(&repo(), "gitoodo").await.unwrap(),
        vec![RemoteBranch {
            name: "gitoodo/3-fix".into(),
            committed_at: Some(1_794_823_200)
        }]
    );
    assert_eq!(
        forge.open_pull_heads(&repo()).await.unwrap(),
        vec!["gitoodo/4-x".to_owned()]
    );
    forge
        .delete_remote_branch(&repo(), "gitoodo/3-fix")
        .await
        .unwrap();
    forge
        .delete_remote_branch(&repo(), "gitoodo/9-gone")
        .await
        .unwrap();
}

#[tokio::test]
async fn github_uses_matching_refs_and_git_refs() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(
            "/api/v3/repos/acme/app/git/matching-refs/heads/gitoodo",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"ref": "refs/heads/gitoodo/5-a"},
            {"ref": "refs/heads/gitoodo-old"},
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/acme/app/pulls"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v3/repos/acme/app/git/refs/heads/gitoodo/5-a"))
        .respond_with(
            ResponseTemplate::new(422)
                .set_body_json(json!({"message": "Reference does not exist"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let forge = GithubAdapter::new(&server.uri(), TOKEN).unwrap();
    assert_eq!(
        forge.list_branches(&repo(), "gitoodo").await.unwrap(),
        vec![RemoteBranch {
            name: "gitoodo/5-a".into(),
            committed_at: None
        }]
    );
    assert!(forge.open_pull_heads(&repo()).await.unwrap().is_empty());
    forge
        .delete_remote_branch(&repo(), "gitoodo/5-a")
        .await
        .unwrap();
}

#[tokio::test]
async fn gitlab_searches_and_deletes_by_encoded_name() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v4/projects/7/repository/branches"))
        .and(query_param("search", "^gitoodo/"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"name": "gitoodo/6-b", "commit": {"committed_date": "2026-11-16T11:00:00.000+01:00"}},
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v4/projects/7/merge_requests"))
        .and(query_param("state", "opened"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!([{"iid": 2, "source_branch": "gitoodo/2-c"}])),
        )
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/api/v4/projects/7/repository/branches/gitoodo%2F6-b"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let forge = GitLabAdapter::new(&server.uri(), TOKEN).unwrap();
    assert_eq!(
        forge.list_branches(&repo(), "gitoodo").await.unwrap(),
        vec![RemoteBranch {
            name: "gitoodo/6-b".into(),
            committed_at: Some(1_794_823_200)
        }]
    );
    assert_eq!(
        forge.open_pull_heads(&repo()).await.unwrap(),
        vec!["gitoodo/2-c".to_owned()]
    );
    forge
        .delete_remote_branch(&repo(), "gitoodo/6-b")
        .await
        .unwrap();
}

fn pull(branch: &str, number: u64, state: PullOpen, url: &str, head: &str) -> BranchPull {
    BranchPull {
        branch: branch.into(),
        number,
        url: url.into(),
        state,
        head: Some(head.into()),
        base: Some("dev".into()),
    }
}

#[tokio::test]
async fn gitea_lists_open_and_merged_pulls_by_branch() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls"))
        .and(query_param("state", "open"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"number": 4, "state": "open", "html_url": "http://internal/acme/app/pulls/4",
             "head": {"ref": "gitoodo/4-x", "sha": "aaa", "repo": {"full_name": "acme/app"}},
             "base": {"ref": "dev"}},
            {"number": 5, "state": "open", "html_url": "http://internal/acme/app/pulls/5",
             "head": {"ref": "dev", "sha": "fff", "repo": {"full_name": "someone/app"}},
             "base": {"ref": "dev"}},
        ])))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls"))
        .and(query_param("state", "closed"))
        .and(query_param("sort", "recentupdate"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"number": 3, "state": "closed", "merged": true,
             "html_url": "http://internal/acme/app/pulls/3",
             "head": {"ref": "gitoodo/3-y", "sha": "bbb", "repo": null},
             "base": {"ref": "dev"}},
            {"number": 2, "state": "closed", "merged": false,
             "html_url": "http://internal/acme/app/pulls/2",
             "head": {"ref": "gitoodo/2-z", "sha": "ccc"}, "base": {"ref": "dev"}},
        ])))
        .expect(1)
        .mount(&server)
        .await;
    let forge = GiteaAdapter::new(&server.uri(), TOKEN).unwrap();
    assert_eq!(
        forge.branch_pulls(&repo()).await.unwrap(),
        vec![
            pull(
                "gitoodo/3-y",
                3,
                PullOpen::Merged,
                "http://internal/acme/app/pulls/3",
                "bbb"
            ),
            pull(
                "gitoodo/4-x",
                4,
                PullOpen::Open,
                "http://internal/acme/app/pulls/4",
                "aaa"
            ),
        ]
    );
}

#[tokio::test]
async fn github_tells_merged_from_closed_by_merged_at() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/acme/app/pulls"))
        .and(query_param("state", "open"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v3/repos/acme/app/pulls"))
        .and(query_param("state", "closed"))
        .and(query_param("sort", "updated"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"number": 9, "state": "closed", "merged_at": "2026-11-20T10:00:00Z",
             "html_url": "https://github.test/acme/app/pull/9",
             "head": {"ref": "fix", "sha": "ddd", "repo": {"full_name": "acme/app"}},
             "base": {"ref": "dev"}},
            {"number": 8, "state": "closed", "merged_at": null,
             "html_url": "https://github.test/acme/app/pull/8",
             "head": {"ref": "gone", "sha": "eee", "repo": {"full_name": "acme/app"}},
             "base": {"ref": "dev"}},
        ])))
        .mount(&server)
        .await;
    let forge = GithubAdapter::new(&server.uri(), TOKEN).unwrap();
    assert_eq!(
        forge.branch_pulls(&repo()).await.unwrap(),
        vec![pull(
            "fix",
            9,
            PullOpen::Merged,
            "https://github.test/acme/app/pull/9",
            "ddd"
        )]
    );
}

#[tokio::test]
async fn gitlab_lists_opened_and_merged_merge_requests() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v4/projects/7/merge_requests"))
        .and(query_param("state", "opened"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"iid": 2, "state": "opened", "source_branch": "gitoodo/2-c", "sha": "abc",
             "target_branch": "dev", "web_url": "https://gitlab.test/acme/app/-/merge_requests/2",
             "source_project_id": 7, "target_project_id": 7},
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v4/projects/7/merge_requests"))
        .and(query_param("state", "merged"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"iid": 1, "state": "merged", "source_branch": "gitoodo/1-a", "sha": "def",
             "target_branch": "dev", "web_url": "https://gitlab.test/acme/app/-/merge_requests/1",
             "source_project_id": 7, "target_project_id": 7},
            {"iid": 6, "state": "merged", "source_branch": "dev", "sha": "999",
             "target_branch": "dev", "web_url": "https://gitlab.test/acme/app/-/merge_requests/6",
             "source_project_id": 12, "target_project_id": 7},
        ])))
        .mount(&server)
        .await;
    let forge = GitLabAdapter::new(&server.uri(), TOKEN).unwrap();
    assert_eq!(
        forge.branch_pulls(&repo()).await.unwrap(),
        vec![
            pull(
                "gitoodo/1-a",
                1,
                PullOpen::Merged,
                "https://gitlab.test/acme/app/-/merge_requests/1",
                "def"
            ),
            pull(
                "gitoodo/2-c",
                2,
                PullOpen::Open,
                "https://gitlab.test/acme/app/-/merge_requests/2",
                "abc"
            ),
        ]
    );
}

#[tokio::test]
async fn a_forge_error_is_no_empty_list() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    let forge = GiteaAdapter::new(&server.uri(), TOKEN).unwrap();
    assert!(forge.branch_pulls(&repo()).await.is_err());
}
