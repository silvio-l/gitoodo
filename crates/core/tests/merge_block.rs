//! Why a merge was refused (#942), against a mocked Forgejo and GitHub: the merge allowlist,
//! missing approvals, the branch rules each forge reports, and "Allow the merge account".

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::github::GithubAdapter;
use gitoodo_core::forge::settings::SettingFix;
use gitoodo_core::forge::{CheckRerun, ForgeAdapter, RetryPolicy};
use gitoodo_core::merge_block::{BlockCause, Fine, Subject, diagnose};
use gitoodo_core::model::{ForgeKind, Repo};
use serde_json::{Value, json};
use std::time::Duration;
use wiremock::matchers::{body_json, method, path};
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
        forge_id: 7,
        html_url: "https://forge.example/acme/app".into(),
    }
}

fn gitea(server: &MockServer) -> GiteaAdapter {
    GiteaAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST)
}

async fn ok(server: &MockServer, m: &str, p: &str, body: Value) {
    Mock::given(method(m))
        .and(path(p))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server)
        .await;
}

/// A green, current pull request 6 into `dev` and the protection rule `rule`.
async fn forgejo(server: &MockServer, rule: Value) {
    ok(
        server,
        "GET",
        "/api/v1/repos/acme/app/pulls/6",
        json!({"head": {"sha": "abc"}, "base": {"ref": "dev"}, "merge_base": "b1"}),
    )
    .await;
    ok(
        server,
        "GET",
        "/api/v1/repos/acme/app/branches/dev",
        json!({"commit": {"id": "b1"}}),
    )
    .await;
    ok(
        server,
        "GET",
        "/api/v1/repos/acme/app/commits/abc/status",
        json!({"state": "success", "total_count": 1,
               "statuses": [{"context": "gate", "status": "success"}]}),
    )
    .await;
    ok(
        server,
        "GET",
        "/api/v1/repos/acme/app/branch_protections",
        json!([rule]),
    )
    .await;
}

fn subject(repo: &Repo, forge: ForgeKind) -> Subject<'_> {
    Subject {
        forge,
        repo,
        pull: 6,
        branch: "dev",
        login: "gitoodo-bot",
    }
}

#[tokio::test]
async fn forgejo_names_the_merge_allowlist_and_links_the_rule() {
    let server = MockServer::start().await;
    forgejo(
        &server,
        json!({"rule_name": "dev", "enable_merge_whitelist": true,
               "merge_whitelist_usernames": ["owner"], "enable_status_check": true,
               "status_check_contexts": ["gate"], "required_approvals": 0}),
    )
    .await;
    let forge = gitea(&server);
    let repo = repo();
    let block = diagnose(&[&forge], subject(&repo, ForgeKind::Gitea), "").await;
    assert_eq!(block.cause, BlockCause::MergeAllowlist);
    assert!(block.fixable);
    assert_eq!(block.login, "gitoodo-bot");
    assert_eq!(block.rule.as_deref(), Some("dev"));
    assert_eq!(
        block.settings_url,
        "https://forge.example/acme/app/settings/branches/edit?rule_name=dev"
    );
}

/// #1880: a refusal the rule does not explain says what was read and found fine, quotes the
/// forge and links the pull request (the whispaste rule: allowlist with the worker account,
/// `gate` green, no approvals).
#[tokio::test]
async fn an_unexplained_refusal_names_what_is_fine_and_quotes_the_forge() {
    let server = MockServer::start().await;
    forgejo(
        &server,
        json!({"rule_name": "dev", "enable_merge_whitelist": true,
               "merge_whitelist_usernames": ["silvio", "gitoodo-bot"], "enable_status_check": true,
               "status_check_contexts": ["gate"], "required_approvals": 0,
               "block_on_outdated_branch": true}),
    )
    .await;
    let forge = gitea(&server);
    let repo = repo();
    let block = diagnose(
        &[&forge],
        subject(&repo, ForgeKind::Gitea),
        "  Not all required\n status checks successful ",
    )
    .await;
    assert_eq!(block.cause, BlockCause::Unknown);
    assert_eq!(
        block.fine,
        [
            Fine::Allowlist,
            Fine::Checks,
            Fine::Approvals,
            Fine::UpToDate
        ]
    );
    assert_eq!(
        block.message.as_deref(),
        Some("Not all required status checks successful")
    );
    assert_eq!(block.pull_url, "https://forge.example/acme/app/pulls/6");
    // The card's JSON as the app reads it.
    let wire = serde_json::to_value(&block).unwrap();
    assert_eq!(
        wire["fine"],
        json!(["allowlist", "checks", "approvals", "up_to_date"])
    );
}

#[tokio::test]
async fn forgejo_counts_only_approvals_that_count() {
    let server = MockServer::start().await;
    forgejo(
        &server,
        json!({"rule_name": "dev", "enable_status_check": true,
               "status_check_contexts": ["gate"], "required_approvals": 2}),
    )
    .await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/pulls/6/reviews",
        json!([
            {"user": {"login": "ana"}, "state": "APPROVED", "official": true},
            {"user": {"login": "ben"}, "state": "APPROVED", "official": true, "stale": true},
            {"user": {"login": "cem"}, "state": "APPROVED", "official": false},
            {"user": {"login": "dia"}, "state": "APPROVED", "official": true},
            {"user": {"login": "dia"}, "state": "REQUEST_CHANGES", "official": true},
            {"user": {"login": "ana"}, "state": "COMMENT", "official": true}
        ]),
    )
    .await;
    let forge = gitea(&server);
    let repo = repo();
    let block = diagnose(&[&forge], subject(&repo, ForgeKind::Gitea), "").await;
    assert_eq!(block.cause, BlockCause::Approvals);
    assert_eq!(block.required_approvals, Some(2));
    assert_eq!(block.approvals, Some(1));
    assert!(!block.fixable);
}

#[tokio::test]
async fn a_required_check_that_never_reports_is_named() {
    let server = MockServer::start().await;
    forgejo(
        &server,
        json!({"rule_name": "dev", "enable_status_check": true,
               "status_check_contexts": ["ci / test"]}),
    )
    .await;
    let forge = gitea(&server);
    let repo = repo();
    let block = diagnose(&[&forge], subject(&repo, ForgeKind::Gitea), "").await;
    assert_eq!(block.cause, BlockCause::CheckMissing);
    assert_eq!(block.checks, vec!["ci / test".to_owned()]);
    // Gitoodo looked on the base head too before it says "reports nowhere".
    assert!(block.looked_elsewhere);
}

/// The PR #2034 case: a force-push in the same second as a title edit left the head without
/// `gate/nas`, which reports on the base branch. That is no setting: the cause is
/// `CheckNotRun`, never "remove the check".
#[tokio::test]
async fn a_required_check_that_reports_on_the_base_branch_did_not_run() {
    let server = MockServer::start().await;
    forgejo(
        &server,
        json!({"rule_name": "dev", "enable_status_check": true,
               "status_check_contexts": ["gate/nas"]}),
    )
    .await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/commits/b1/status",
        json!({"state": "success", "total_count": 1,
               "statuses": [{"context": "gate/nas", "status": "success"}]}),
    )
    .await;
    let forge = gitea(&server);
    let repo = repo();
    let block = diagnose(&[&forge], subject(&repo, ForgeKind::Gitea), "").await;
    assert_eq!(block.cause, BlockCause::CheckNotRun);
    assert_eq!(block.checks, vec!["gate/nas".to_owned()]);
    assert!(block.looked_elsewhere);
    assert!(!block.cause.in_settings());
}

/// The base head has no status (a fresh branch), but another open pull request reports it.
#[tokio::test]
async fn a_required_check_that_reports_on_another_pull_did_not_run() {
    let server = MockServer::start().await;
    forgejo(
        &server,
        json!({"rule_name": "dev", "enable_status_check": true,
               "status_check_contexts": ["gate/nas"]}),
    )
    .await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/pulls",
        json!([{"number": 6, "base": {"ref": "dev"}},
               {"number": 5, "base": {"ref": "dev"}},
               {"number": 4, "base": {"ref": "main"}}]),
    )
    .await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/pulls/5",
        json!({"head": {"sha": "def"}, "base": {"ref": "dev"}, "merge_base": "b1"}),
    )
    .await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/commits/def/status",
        json!({"state": "pending", "total_count": 1,
               "statuses": [{"context": "gate/nas", "status": "pending"}]}),
    )
    .await;
    let forge = gitea(&server);
    let repo = repo();
    let block = diagnose(&[&forge], subject(&repo, ForgeKind::Gitea), "").await;
    assert_eq!(block.cause, BlockCause::CheckNotRun);
    assert!(block.looked_elsewhere);
}

/// Forgejo and Gitea start CI for the head again by closing and reopening the pull request.
#[tokio::test]
async fn forgejo_reruns_checks_by_closing_and_reopening() {
    let server = MockServer::start().await;
    for state in ["closed", "open"] {
        Mock::given(method("PATCH"))
            .and(path("/api/v1/repos/acme/app/issues/6"))
            .and(body_json(json!({"state": state})))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({"number": 6})))
            .expect(1)
            .mount(&server)
            .await;
    }
    let forge = gitea(&server);
    let way = forge.rerun_checks(&repo(), 6).await.unwrap();
    assert_eq!(way, CheckRerun::Reopened);
}

/// GitLab creates a new merge request pipeline instead.
#[tokio::test]
async fn gitlab_reruns_checks_with_a_new_pipeline() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/v4/projects/7/merge_requests/6/pipelines"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({"id": 1})))
        .expect(1)
        .mount(&server)
        .await;
    let forge = gitoodo_core::forge::gitlab::GitLabAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST);
    let way = forge.rerun_checks(&repo(), 6).await.unwrap();
    assert_eq!(way, CheckRerun::NewPipeline);
}

#[tokio::test]
async fn rules_nobody_may_read_leave_the_cause_unreadable() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/branch_protections"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({})))
        .mount(&server)
        .await;
    let forge = gitea(&server);
    let repo = repo();
    let block = diagnose(&[&forge, &forge], subject(&repo, ForgeKind::Gitea), "").await;
    assert_eq!(block.cause, BlockCause::Unreadable);
    assert_eq!(
        block.settings_url,
        "https://forge.example/acme/app/settings/branches"
    );
}

#[tokio::test]
async fn forgejo_allows_the_merge_account_once() {
    let server = MockServer::start().await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/branch_protections",
        json!([{"rule_name": "dev", "enable_merge_whitelist": true,
                "merge_whitelist_usernames": ["owner"]}]),
    )
    .await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/branch_protections/dev"))
        .and(body_json(
            json!({"merge_whitelist_usernames": ["owner", "gitoodo-bot"]}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    let forge = gitea(&server);
    let fix = SettingFix::AllowMerge {
        branch: "dev".into(),
        login: "gitoodo-bot".into(),
    };
    forge.apply_setting(&repo(), &fix).await.unwrap();
    // Already listed (any case): nothing is written.
    let listed = SettingFix::AllowMerge {
        branch: "dev".into(),
        login: "OWNER".into(),
    };
    forge.apply_setting(&repo(), &listed).await.unwrap();
}

#[tokio::test]
async fn github_reports_push_restrictions_approvals_and_strict_checks() {
    let server = MockServer::start().await;
    ok(
        &server,
        "GET",
        "/api/v3/repos/acme/app/branches/dev/protection",
        json!({
            "required_status_checks": {"strict": true, "contexts": ["gate"],
                                       "checks": [{"context": "gate"}, {"context": "lint"}]},
            "required_pull_request_reviews": {"required_approving_review_count": 1},
            "restrictions": {"users": [{"login": "owner"}], "teams": [{"slug": "core"}]}
        }),
    )
    .await;
    Mock::given(method("POST"))
        .and(path(
            "/api/v3/repos/acme/app/branches/dev/protection/restrictions/users",
        ))
        .and(body_json(json!({"users": ["gitoodo-bot"]})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .expect(1)
        .mount(&server)
        .await;
    let forge = GithubAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST);
    let rules = forge.branch_rules(&repo(), "dev").await.unwrap();
    assert_eq!(rules.may_merge("gitoodo-bot"), Some(false));
    assert_eq!(rules.merge_teams, vec!["core".to_owned()]);
    assert_eq!(
        rules.required_contexts,
        Some(vec!["gate".to_owned(), "lint".to_owned()])
    );
    assert_eq!(rules.required_approvals, Some(1));
    assert_eq!(rules.block_outdated, Some(true));
    let repo = repo();
    let block = diagnose(&[&forge], subject(&repo, ForgeKind::GitHub), "").await;
    assert_eq!(block.cause, BlockCause::MergeAllowlist);
    assert!(block.fixable);
    let fix = SettingFix::AllowMerge {
        branch: "dev".into(),
        login: "gitoodo-bot".into(),
    };
    forge.apply_setting(&repo, &fix).await.unwrap();
}

#[tokio::test]
async fn gitlab_says_honestly_that_it_did_not_check() {
    let server = MockServer::start().await;
    let forge = gitoodo_core::forge::gitlab::GitLabAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST);
    let repo = repo();
    let block = diagnose(&[&forge], subject(&repo, ForgeKind::GitLab), "").await;
    assert_eq!(block.cause, BlockCause::Unreadable);
    assert_eq!(block.forge, ForgeKind::GitLab);
    assert!(!block.fixable);
}
