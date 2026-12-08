//! Repository readiness (#380) against recorded-shape API responses: facts gathered from the
//! three forge families and the one-call fixes (idempotent, no write when nothing is to do).

use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::github::GithubAdapter;
use gitoodo_core::forge::gitlab::GitLabAdapter;
use gitoodo_core::forge::maintenance::LabelSpec;
use gitoodo_core::forge::settings::{Pushers, SettingFix};
use gitoodo_core::model::{ForgeKind, MergeMethod, Repo};
use gitoodo_core::readiness::{
    Item, ItemId, NEWEST_PULLS, ReadinessError, ReadinessProfile, Reason, RuleFacts, State, check,
    fix, gather_rules,
};
use serde_json::{Value, json};
use wiremock::matchers::{body_json, method, path, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn repo() -> Repo {
    Repo {
        full_name: "acme/app".into(),
        owner: "acme".into(),
        size_kb: None,
        forge_id: 7,
        html_url: "http://internal/acme/app".into(),
    }
}

fn profile() -> ReadinessProfile {
    ReadinessProfile {
        base_branch: "dev".into(),
        merge_method: MergeMethod::Squash,
        labels: vec![
            LabelSpec {
                name: "ready".into(),
                color: "00ff00".into(),
                description: "d".into(),
            },
            LabelSpec {
                name: "blocked".into(),
                color: "ff0000".into(),
                description: "d".into(),
            },
        ],
        merge_login: None,
        own_login: None,
        review_required: false,
        runner_label: None,
    }
}

async fn reply(server: &MockServer, m: &str, p: &str, status: u16, body: Value) {
    Mock::given(method(m))
        .and(path(p))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server)
        .await;
}

#[expect(
    clippy::unwrap_used,
    reason = "test helper; a broken fixture should fail loudly"
)]
fn item(items: &[Item], id: ItemId) -> &Item {
    items.iter().find(|i| i.id == id).unwrap()
}

async fn gitea_server(repo_json: Value, protections: Value, labels: Value) -> MockServer {
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v1/user/repos",
        200,
        json!([{"full_name": "acme/app", "id": 7, "html_url": "http://internal/acme/app",
            "owner": {"login": "acme"}}]),
    )
    .await;
    reply(&server, "GET", "/api/v1/repos/acme/app", 200, repo_json).await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/branch_protections",
        200,
        protections,
    )
    .await;
    reply(&server, "GET", "/api/v1/repos/acme/app/labels", 200, labels).await;
    reply(&server, "GET", "/api/v1/orgs/acme/labels", 404, json!({})).await;
    server
}

#[expect(
    clippy::unwrap_used,
    reason = "test helper; a broken fixture should fail loudly"
)]
fn gitea(server: &MockServer) -> GiteaAdapter {
    GiteaAdapter::new(&server.uri(), "t").unwrap()
}

#[tokio::test]
async fn gitea_reports_each_item_with_reason() {
    let server = gitea_server(
        json!({"default_branch": "main", "default_delete_branch_after_merge": false,
            "allow_merge_commits": true, "allow_squash_merge": false, "allow_rebase": false,
            "allow_fast_forward_only_merge": false, "permissions": {"admin": true}}),
        json!([]),
        json!([{"id": 1, "name": "Ready", "color": "00ff00", "description": ""}]),
    )
    .await;
    let items = check(&gitea(&server), ForgeKind::Gitea, "acme/app", &profile())
        .await
        .unwrap();
    let find = |id| item(&items, id);
    assert_eq!(find(ItemId::TokenPermissions).state, State::Fits);
    // The configured target branch `dev` does not exist: said so, never switched (#2714).
    let branch = find(ItemId::TargetBranch);
    assert_eq!(branch.reason, Some(Reason::TargetBranchMissing));
    assert_eq!(branch.detail.as_deref(), Some("dev"));
    assert!(!branch.fixable);
    let styles = find(ItemId::MergeStyles);
    assert_eq!(styles.reason, Some(Reason::MethodNotAllowed));
    assert_eq!(styles.detail.as_deref(), Some("merge"));
    assert_eq!(
        find(ItemId::DeleteBranchAfterMerge).state,
        State::NeedsChange
    );
    assert_eq!(
        find(ItemId::BranchProtection).reason,
        Some(Reason::NotProtected)
    );
    // No branch, no rule to create on it.
    assert!(!find(ItemId::BranchProtection).fixable);
    assert_eq!(
        find(ItemId::RequiredChecks).reason,
        Some(Reason::NoRequiredChecks)
    );
    assert!(!find(ItemId::RequiredChecks).fixable);
    assert_eq!(find(ItemId::Labels).detail.as_deref(), Some("blocked"));
}

#[tokio::test]
async fn gitea_fits_when_configured() {
    let server = gitea_server(
        json!({"default_branch": "dev", "default_delete_branch_after_merge": true,
            "allow_merge_commits": false, "allow_squash_merge": true, "allow_rebase": false,
            "allow_fast_forward_only_merge": false, "permissions": {"admin": true}}),
        json!([{"rule_name": "dev", "enable_status_check": true}]),
        json!([{"id": 1, "name": "ready", "color": "00ff00", "description": ""},
               {"id": 2, "name": "blocked", "color": "ff0000", "description": ""}]),
    )
    .await;
    branches(&server, &["dev"]).await;
    let items = check(&gitea(&server), ForgeKind::Gitea, "acme/app", &profile())
        .await
        .unwrap();
    assert!(items.iter().all(|i| i.state == State::Fits), "{items:?}");
}

#[tokio::test]
async fn gitea_unknown_repo_is_an_error_not_an_item() {
    let server = gitea_server(json!({}), json!([]), json!([])).await;
    let result = check(&gitea(&server), ForgeKind::Gitea, "acme/other", &profile()).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn gitea_fix_protects_once_and_leaves_a_fitting_item_alone() {
    let server = gitea_server(
        json!({"default_branch": "dev", "default_delete_branch_after_merge": true,
            "allow_merge_commits": false, "allow_squash_merge": true, "allow_rebase": false,
            "allow_fast_forward_only_merge": false, "permissions": {"admin": true}}),
        json!([]),
        json!([{"id": 1, "name": "ready", "color": "00ff00", "description": ""},
               {"id": 2, "name": "blocked", "color": "ff0000", "description": ""}]),
    )
    .await;
    branches(&server, &["dev"]).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/branch_protections"))
        .and(body_json(
            json!({"rule_name": "dev", "enable_push": false, "enable_force_push": false}),
        ))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    fix(
        &gitea(&server),
        ForgeKind::Gitea,
        "acme/app",
        ItemId::BranchProtection,
        &profile(),
    )
    .await
    .unwrap();
    // Already fitting: no write (the single expected POST above stays at one on drop).
    let items = fix(
        &gitea(&server),
        ForgeKind::Gitea,
        "acme/app",
        ItemId::Labels,
        &profile(),
    )
    .await
    .unwrap();
    assert_eq!(item(&items, ItemId::Labels).state, State::Fits);
}

#[tokio::test]
async fn gitea_fix_switches_the_configured_merge_style_on_and_creates_missing_labels() {
    let server = gitea_server(
        json!({"default_branch": "dev", "default_delete_branch_after_merge": true,
            "allow_merge_commits": true, "allow_squash_merge": false, "allow_rebase": false,
            "allow_fast_forward_only_merge": false, "permissions": {"admin": true}}),
        json!([{"rule_name": "dev"}]),
        json!([]),
    )
    .await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app"))
        .and(body_json(json!({"allow_squash_merge": true})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/labels"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
        .expect(2)
        .mount(&server)
        .await;
    fix(
        &gitea(&server),
        ForgeKind::Gitea,
        "acme/app",
        ItemId::MergeStyles,
        &profile(),
    )
    .await
    .unwrap();
    fix(
        &gitea(&server),
        ForgeKind::Gitea,
        "acme/app",
        ItemId::Labels,
        &profile(),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn a_fix_that_is_not_supported_or_not_permitted_writes_nothing() {
    let server = gitea_server(
        json!({"default_branch": "main", "default_delete_branch_after_merge": true,
            "allow_merge_commits": false, "allow_squash_merge": true, "allow_rebase": false,
            "allow_fast_forward_only_merge": false, "permissions": {"admin": false}}),
        json!([{"rule_name": "dev", "enable_status_check": false}]),
        json!([{"id": 1, "name": "ready", "color": "00ff00", "description": ""},
               {"id": 2, "name": "blocked", "color": "ff0000", "description": ""}]),
    )
    .await;
    // No PATCH/POST mock: a write would answer 404 and fail differently.
    for id in [
        ItemId::RequiredChecks,
        ItemId::TargetBranch,
        ItemId::TokenPermissions,
    ] {
        let result = fix(
            &gitea(&server),
            ForgeKind::Gitea,
            "acme/app",
            id,
            &profile(),
        )
        .await;
        assert!(matches!(result, Err(ReadinessError::NotFixable)), "{id:?}");
    }
}

#[tokio::test]
async fn github_reads_settings_and_treats_404_protection_as_unprotected() {
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v3/repos/acme/app",
        200,
        json!({"default_branch": "dev", "delete_branch_on_merge": true,
            "permissions": {"admin": true, "push": true}}),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v3/repos/acme/app/branches/dev/protection",
        404,
        json!({"message": "Branch not protected"}),
    )
    .await;
    let github = GithubAdapter::new(&server.uri(), "t").unwrap();
    let settings = github.repo_settings(&repo()).await.unwrap();
    assert_eq!(settings.default_branch.as_deref(), Some("dev"));
    assert_eq!(settings.can_admin, Some(true));
    assert_eq!(settings.can_manage_labels, Some(true));
    let rules = github.branch_rules(&repo(), "dev").await.unwrap();
    assert!(!rules.protected);
    assert_eq!(rules.required_checks, Some(false));
}

#[tokio::test]
async fn github_protection_lists_required_checks() {
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v3/repos/acme/app/branches/dev/protection",
        200,
        json!({"required_status_checks": {"contexts": ["ci"], "checks": []}}),
    )
    .await;
    let github = GithubAdapter::new(&server.uri(), "t").unwrap();
    let rules = github.branch_rules(&repo(), "dev").await.unwrap();
    assert!(rules.protected);
    assert_eq!(rules.required_checks, Some(true));
}

#[tokio::test]
async fn github_has_no_fast_forward_setting() {
    let server = MockServer::start().await;
    let github = GithubAdapter::new(&server.uri(), "t").unwrap();
    let err = github
        .apply_setting(
            &repo(),
            &SettingFix::AllowMergeMethod(MergeMethod::FastForward),
        )
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        gitoodo_core::forge::ForgeError::Rejected { status: 501, .. }
    ));
}

#[tokio::test]
async fn gitlab_derives_admin_from_access_level_and_reads_pipeline_gate() {
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v4/projects/7",
        200,
        json!({"default_branch": "dev", "remove_source_branch_after_merge": false,
            "only_allow_merge_if_pipeline_succeeds": true,
            "permissions": {"project_access": {"access_level": 30},
                "group_access": {"access_level": 50}}}),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v4/projects/7/protected_branches/dev",
        404,
        json!({"message": "404 Not found"}),
    )
    .await;
    let gitlab = GitLabAdapter::new(&server.uri(), "t").unwrap();
    let settings = gitlab.repo_settings(&repo()).await.unwrap();
    assert_eq!(settings.can_admin, Some(true));
    assert_eq!(settings.can_manage_labels, Some(true));
    assert_eq!(settings.delete_branch_after_merge, Some(false));
    let rules = gitlab.branch_rules(&repo(), "dev").await.unwrap();
    assert!(!rules.protected);
    assert_eq!(rules.required_checks, Some(true));
}

/// GitLab is skipped quietly by the setup check (#942): no request, no item.
#[tokio::test]
async fn gitlab_setup_check_reads_nothing() {
    let server = MockServer::start().await;
    let gitlab = GitLabAdapter::new(&server.uri(), "t").unwrap();
    let mut profile = profile();
    profile.merge_login = Some("gitoodo-bot".into());
    let rules = gather_rules(&gitlab, ForgeKind::GitLab, &repo(), &profile).await;
    assert_eq!(rules, RuleFacts::default());
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn gitlab_merge_style_is_not_changeable() {
    let server = MockServer::start().await;
    let gitlab = GitLabAdapter::new(&server.uri(), "t").unwrap();
    let err = gitlab
        .apply_setting(&repo(), &SettingFix::AllowMergeMethod(MergeMethod::Squash))
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        gitoodo_core::forge::ForgeError::Rejected { status: 501, .. }
    ));
}

/// The setup check (#942): the base branch rule read against what the autopilot needs.
#[tokio::test]
async fn gitea_setup_check_reads_the_base_branch_rule_for_the_merge_account() {
    let server = gitea_server(
        json!({"default_branch": "dev", "default_delete_branch_after_merge": true,
            "allow_merge_commits": false, "allow_squash_merge": true, "allow_rebase": false,
            "allow_fast_forward_only_merge": false, "permissions": {"admin": true}}),
        json!([{"rule_name": "dev", "enable_status_check": true,
            "status_check_contexts": ["ci / test", "lint"], "enable_merge_whitelist": true,
            "merge_whitelist_usernames": ["owner"], "required_approvals": 1}]),
        json!([{"id": 1, "name": "ready", "color": "00ff00", "description": ""},
               {"id": 2, "name": "blocked", "color": "ff0000", "description": ""}]),
    )
    .await;
    branches(&server, &["dev"]).await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/collaborators/gitoodo-bot/permission",
        200,
        json!({"permission": "read"}),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/pulls",
        200,
        // Pull 9 targets another branch: its rule is not the one checked.
        json!([{"number": 9, "head": {"sha": "zzz"}, "base": {"ref": "main"}},
               {"number": 6, "head": {"sha": "abc"}, "base": {"ref": "dev"}}]),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/pulls/6",
        200,
        json!({"head": {"sha": "abc"}, "base": {"ref": "dev"}}),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/commits/abc/status",
        200,
        json!({"state": "success", "total_count": 1,
            "statuses": [{"context": "lint", "status": "success"}]}),
    )
    .await;
    let mut profile = profile();
    profile.merge_login = Some("gitoodo-bot".into());
    let items = check(&gitea(&server), ForgeKind::Gitea, "acme/app", &profile)
        .await
        .unwrap();
    let find = |id| item(&items, id);
    let allow = find(ItemId::MergeAccount);
    assert_eq!(allow.reason, Some(Reason::MergeAccountNotAllowed));
    assert_eq!(allow.detail.as_deref(), Some("gitoodo-bot"));
    assert!(allow.fixable);
    assert_eq!(find(ItemId::WorkerPush).reason, Some(Reason::CannotPush));
    let checks = find(ItemId::ReportingChecks);
    assert_eq!(checks.reason, Some(Reason::CheckNeverReports));
    assert_eq!(checks.detail.as_deref(), Some("ci / test"));
    assert_eq!(find(ItemId::Approvals).detail.as_deref(), Some("1"));
}

/// A busy repo costs a bounded number of reads (#942): one listing, then at most
/// `NEWEST_PULLS` pull requests into the base branch, newest first; when none of them has
/// finished checks, the item is left out.
#[tokio::test]
async fn many_open_pulls_cost_a_bounded_number_of_status_reads() {
    let server = gitea_server(
        json!({"default_branch": "dev", "default_delete_branch_after_merge": true,
            "allow_merge_commits": false, "allow_squash_merge": true, "allow_rebase": false,
            "allow_fast_forward_only_merge": false, "permissions": {"admin": true}}),
        json!([{"rule_name": "dev", "enable_status_check": true,
            "status_check_contexts": ["ci / test"]}]),
        json!([]),
    )
    .await;
    let pulls: Vec<Value> = (1..=40)
        .map(|n| json!({"number": n, "head": {"sha": format!("s{n}")}, "base": {"ref": "dev"}}))
        .collect();
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/pulls",
        200,
        Value::Array(pulls),
    )
    .await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/api/v1/repos/acme/app/pulls/\d+$"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"head": {"sha": "s"}, "base": {"ref": "dev"}})),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/api/v1/repos/acme/app/commits/[^/]+/status$"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"state": "pending",
            "total_count": 1, "statuses": [{"context": "ci / test", "status": "pending"}]})),
        )
        .mount(&server)
        .await;
    let items = check(&gitea(&server), ForgeKind::Gitea, "acme/app", &profile())
        .await
        .unwrap();
    assert!(items.iter().all(|i| i.id != ItemId::ReportingChecks));
    let requests = server.received_requests().await.unwrap();
    let reads = |suffix: &str| {
        requests
            .iter()
            .filter(|r| r.url.path().ends_with(suffix))
            .count()
    };
    assert_eq!(reads("/status"), NEWEST_PULLS);
    assert_eq!(reads("/pulls"), 1);
    // Newest first: pull 40 is read, pull 1 is not.
    let read = |n: u32| {
        requests
            .iter()
            .any(|r| r.url.path() == format!("/api/v1/repos/acme/app/pulls/{n}"))
    };
    assert!(read(40) && read(36) && !read(35) && !read(1));
}

/// Rules nobody may read add no setup items: nothing alarming (#942).
#[tokio::test]
async fn unreadable_rules_add_no_setup_items() {
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v1/user/repos",
        200,
        json!([{"full_name": "acme/app", "id": 7, "html_url": "http://internal/acme/app",
            "owner": {"login": "acme"}}]),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app",
        200,
        json!({"default_branch": "dev", "permissions": {"admin": false}}),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/branch_protections",
        403,
        json!({}),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/labels",
        200,
        json!([]),
    )
    .await;
    reply(&server, "GET", "/api/v1/orgs/acme/labels", 404, json!({})).await;
    let mut profile = profile();
    profile.merge_login = Some("gitoodo-bot".into());
    let items = check(&gitea(&server), ForgeKind::Gitea, "acme/app", &profile)
        .await
        .unwrap();
    for id in [
        ItemId::MergeAccount,
        ItemId::WorkerPush,
        ItemId::ReportingChecks,
        ItemId::Approvals,
    ] {
        assert!(items.iter().all(|i| i.id != id), "{id:?} in {items:?}");
    }
}

/// An approval policy that enforces (#2135), base64 as the contents APIs return it.
fn enforcing_policy() -> Value {
    use base64::Engine as _;
    let text = "mode: enforce\ndefault:\n  seats: 0\n  gitoodo: merges\n";
    json!({"type": "file", "sha": "p1", "encoding": "base64",
        "content": base64::engine::general_purpose::STANDARD.encode(text)})
}

fn strict() -> ReadinessProfile {
    ReadinessProfile {
        review_required: true,
        ..profile()
    }
}

fn has(items: &[Item], id: ItemId) -> bool {
    items.iter().any(|i| i.id == id)
}

/// A Forgejo rule on `dev` that lets every writer push and force-push and requires `gate`.
fn open_gitea_rule() -> Value {
    json!([{"rule_name": "dev", "enable_push": true, "enable_push_whitelist": false,
        "enable_force_push": true, "enable_force_push_allowlist": false,
        "enable_status_check": true, "status_check_contexts": ["gate"],
        "required_approvals": 0}])
}

fn gitea_admin_repo() -> Value {
    json!({"default_branch": "dev", "default_delete_branch_after_merge": true,
        "allow_merge_commits": false, "allow_squash_merge": true, "allow_rebase": false,
        "allow_fast_forward_only_merge": false, "permissions": {"admin": true, "push": true}})
}

/// #2387: the push rule and the Gitoodo checks are read from Forgejo/Gitea, and appear only
/// while the review must pass or the policy enforces.
#[tokio::test]
async fn gitea_recommends_gitoodo_checks_only_while_they_hold_the_merge() {
    let server = gitea_server(gitea_admin_repo(), open_gitea_rule(), json!([])).await;
    branches(&server, &["dev"]).await;
    let items = check(&gitea(&server), ForgeKind::Gitea, "acme/app", &profile())
        .await
        .unwrap();
    assert!(!has(&items, ItemId::ReviewCheck) && !has(&items, ItemId::ApprovalsCheck));
    let push = item(&items, ItemId::BasePush);
    assert_eq!(
        (push.reason, push.detail.as_deref(), push.fixable),
        (Some(Reason::ForcePushAllowed), None, true)
    );
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/contents/.gitoodo/approvals.yml",
        200,
        enforcing_policy(),
    )
    .await;
    // The next read follows the changed review mode and policy.
    let items = check(&gitea(&server), ForgeKind::Gitea, "acme/app", &strict())
        .await
        .unwrap();
    for (id, context) in [
        (ItemId::ReviewCheck, "gitoodo/review"),
        (ItemId::ApprovalsCheck, "gitoodo/approvals"),
    ] {
        let found = item(&items, id);
        assert_eq!(
            (found.reason, found.detail.as_deref(), found.fixable),
            (Some(Reason::CheckNotRequired), Some(context), true)
        );
    }
}

/// #2387: the one-click fix adds the check next to `gate` and forbids force-push without
/// touching the rest of the rule.
#[tokio::test]
async fn gitea_adds_the_review_check_and_keeps_the_existing_ones() {
    let server = gitea_server(gitea_admin_repo(), open_gitea_rule(), json!([])).await;
    branches(&server, &["dev"]).await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/branch_protections/dev"))
        .and(body_json(json!({"enable_status_check": true,
            "status_check_contexts": ["gate", "gitoodo/review"]})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/branch_protections/dev"))
        .and(body_json(json!({"enable_force_push": false})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    // The same click closes direct pushes past pull requests as well.
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/branch_protections/dev"))
        .and(body_json(
            json!({"enable_push": false, "enable_push_whitelist": false,
            "push_whitelist_usernames": [], "push_whitelist_teams": []}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    for id in [ItemId::ReviewCheck, ItemId::BasePush] {
        fix(&gitea(&server), ForgeKind::Gitea, "acme/app", id, &strict())
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn gitea_without_a_rule_creates_one_that_requires_the_check() {
    let server = gitea_server(gitea_admin_repo(), json!([]), json!([])).await;
    branches(&server, &["dev"]).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/branch_protections"))
        .and(body_json(json!({"rule_name": "dev", "enable_push": false,
            "enable_force_push": false, "enable_status_check": true,
            "status_check_contexts": ["gitoodo/review"]})))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    let items = check(&gitea(&server), ForgeKind::Gitea, "acme/app", &strict())
        .await
        .unwrap();
    // No rule: the protection item speaks for the push; no second item about it.
    assert!(!has(&items, ItemId::BasePush));
    fix(
        &gitea(&server),
        ForgeKind::Gitea,
        "acme/app",
        ItemId::ReviewCheck,
        &strict(),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn gitea_names_the_accounts_that_may_push_directly() {
    let rule = json!([{"rule_name": "dev", "enable_push": true, "enable_push_whitelist": true,
        "push_whitelist_usernames": ["alice"], "push_whitelist_teams": ["release"],
        "enable_force_push": false, "enable_status_check": true,
        "status_check_contexts": ["gitoodo/*"]}]);
    let server = gitea_server(gitea_admin_repo(), rule, json!([])).await;
    branches(&server, &["dev"]).await;
    let items = check(&gitea(&server), ForgeKind::Gitea, "acme/app", &strict())
        .await
        .unwrap();
    let push = item(&items, ItemId::BasePush);
    assert_eq!(
        (push.reason, push.detail.as_deref(), push.fixable),
        (
            Some(Reason::DirectPushAllowed),
            Some("alice, release"),
            true
        )
    );
    assert_eq!(item(&items, ItemId::ReviewCheck).state, State::Fits);
}

/// A Forgejo/Gitea rule with status checks but no names requires every reported status: the
/// Gitoodo checks fit, and the fix leaves the rule alone instead of narrowing it to one check.
#[tokio::test]
async fn gitea_rule_requiring_every_status_already_holds_the_gitoodo_checks() {
    let rule = json!([{"rule_name": "dev", "enable_push": false, "enable_force_push": false,
        "enable_status_check": true, "status_check_contexts": []}]);
    let server = gitea_server(gitea_admin_repo(), rule, json!([])).await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/contents/.gitoodo/approvals.yml",
        200,
        enforcing_policy(),
    )
    .await;
    Mock::given(method("PATCH"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(0)
        .mount(&server)
        .await;
    let items = check(&gitea(&server), ForgeKind::Gitea, "acme/app", &strict())
        .await
        .unwrap();
    for id in [ItemId::ReviewCheck, ItemId::ApprovalsCheck] {
        assert_eq!(item(&items, id).state, State::Fits, "{id:?}");
    }
    gitea(&server)
        .apply_setting(
            &repo(),
            &SettingFix::AddRequiredCheck {
                branch: "dev".into(),
                context: "gitoodo/review".into(),
            },
        )
        .await
        .unwrap();
}

/// Forgejo/Gitea before 1.22 report no force-push switch: a protected branch never took one.
#[tokio::test]
async fn gitea_without_the_force_push_switch_forbids_it() {
    let rule = json!([{"rule_name": "dev", "enable_push": false}]);
    let server = gitea_server(gitea_admin_repo(), rule, json!([])).await;
    let items = check(&gitea(&server), ForgeKind::Gitea, "acme/app", &profile())
        .await
        .unwrap();
    assert_eq!(item(&items, ItemId::BasePush).state, State::Fits);
}

async fn github_server(protection: (u16, Value)) -> MockServer {
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v3/user/repos",
        200,
        json!([{"full_name": "acme/app", "id": 7, "html_url": "http://internal/acme/app",
            "owner": {"login": "acme"}}]),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v3/repos/acme/app",
        200,
        json!({"default_branch": "dev", "delete_branch_on_merge": true,
            "allow_squash_merge": true, "permissions": {"admin": true, "push": true}}),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v3/repos/acme/app/branches/dev/protection",
        protection.0,
        protection.1,
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v3/repos/acme/app/branches/dev",
        200,
        json!({"name": "dev", "commit": {"sha": "abc123"}}),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v3/repos/acme/app/labels",
        200,
        json!([]),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v3/repos/acme/app/contents/.gitoodo/approvals.yml",
        200,
        enforcing_policy(),
    )
    .await;
    server
}

#[expect(
    clippy::unwrap_used,
    reason = "test helper; a broken fixture should fail loudly"
)]
fn github(server: &MockServer) -> GithubAdapter {
    GithubAdapter::new(&server.uri(), "t").unwrap()
}

/// #2387 on GitHub: the classic rule tells force-pushes and whether pull requests are required;
/// the one-click fix adds a context through the list endpoint, which keeps the others.
#[tokio::test]
async fn github_adds_the_approvals_check_to_the_list_it_has() {
    let server = github_server((
        200,
        json!({"required_status_checks": {"strict": false, "contexts": ["gate"], "checks": []},
            "required_pull_request_reviews": {"required_approving_review_count": 0},
            "allow_force_pushes": {"enabled": true}}),
    ))
    .await;
    Mock::given(method("POST"))
        .and(path(
            "/api/v3/repos/acme/app/branches/dev/protection/required_status_checks/contexts",
        ))
        .and(body_json(json!({"contexts": ["gitoodo/approvals"]})))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!(["gate", "gitoodo/approvals"])),
        )
        .expect(1)
        .mount(&server)
        .await;
    let items = check(&github(&server), ForgeKind::GitHub, "acme/app", &profile())
        .await
        .unwrap();
    let push = item(&items, ItemId::BasePush);
    // Only a whole new rule changes force-pushes on GitHub: a link instead.
    assert_eq!(
        (push.reason, push.fixable),
        (Some(Reason::ForcePushAllowed), false)
    );
    let approvals = item(&items, ItemId::ApprovalsCheck);
    assert_eq!(
        (approvals.reason, approvals.fixable),
        (Some(Reason::CheckNotRequired), true)
    );
    assert!(!has(&items, ItemId::ReviewCheck));
    fix(
        &github(&server),
        ForgeKind::GitHub,
        "acme/app",
        ItemId::ApprovalsCheck,
        &profile(),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn github_rule_without_status_checks_is_left_to_the_user() {
    let server = github_server((
        200,
        json!({"required_pull_request_reviews": {"required_approving_review_count": 0},
            "enforce_admins": {"enabled": true},
            "allow_force_pushes": {"enabled": false}}),
    ))
    .await;
    let items = check(&github(&server), ForgeKind::GitHub, "acme/app", &strict())
        .await
        .unwrap();
    assert_eq!(item(&items, ItemId::BasePush).state, State::Fits);
    let review = item(&items, ItemId::ReviewCheck);
    assert_eq!((review.state, review.fixable), (State::NeedsChange, false));
    let err = fix(
        &github(&server),
        ForgeKind::GitHub,
        "acme/app",
        ItemId::ReviewCheck,
        &strict(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, ReadinessError::NotFixable));
}

/// A GitHub rule that asks for pull requests still lets admins (without `enforce_admins`) and
/// the accounts allowed to bypass it push directly.
#[tokio::test]
async fn github_names_admins_and_bypass_accounts_as_direct_pushers() {
    let server = github_server((
        200,
        json!({"required_status_checks": {"strict": false, "contexts": ["gate"], "checks": []},
            "required_pull_request_reviews": {"required_approving_review_count": 1,
                "bypass_pull_request_allowances": {"users": [{"login": "alice"}],
                    "teams": [{"slug": "release"}], "apps": [{"slug": "deploy-bot"}]}},
            "enforce_admins": {"enabled": false},
            "allow_force_pushes": {"enabled": false}}),
    ))
    .await;
    let items = check(&github(&server), ForgeKind::GitHub, "acme/app", &profile())
        .await
        .unwrap();
    let push = item(&items, ItemId::BasePush);
    assert_eq!(
        (push.reason, push.detail.as_deref(), push.fixable),
        (
            Some(Reason::DirectPushAllowed),
            Some("admins, alice, release, deploy-bot"),
            false
        )
    );
}

#[tokio::test]
async fn github_without_a_rule_creates_one_that_requires_the_check() {
    let server = github_server((404, json!({"message": "Branch not protected"}))).await;
    Mock::given(method("PUT"))
        .and(path("/api/v3/repos/acme/app/branches/dev/protection"))
        .and(body_json(json!({
            "required_status_checks": {"strict": false, "contexts": ["gitoodo/review"]},
            "enforce_admins": true,
            "required_pull_request_reviews": {"required_approving_review_count": 0},
            "restrictions": null,
            "allow_force_pushes": false,
            "allow_deletions": false,
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    fix(
        &github(&server),
        ForgeKind::GitHub,
        "acme/app",
        ItemId::ReviewCheck,
        &strict(),
    )
    .await
    .unwrap();
}

/// #2387 on GitLab: who may push and force-push comes from the protected branch; named
/// required checks do not exist there, so the Gitoodo checks link to the forge.
#[tokio::test]
async fn gitlab_reads_push_rights_and_links_for_gitoodo_checks() {
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v4/projects",
        200,
        json!([{"path_with_namespace": "acme/app", "id": 7, "web_url": "http://internal/acme/app",
            "namespace": {"full_path": "acme"}}]),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v4/projects/7",
        200,
        json!({"default_branch": "dev", "remove_source_branch_after_merge": true,
            "only_allow_merge_if_pipeline_succeeds": true,
            "permissions": {"project_access": {"access_level": 40}}}),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v4/projects/7/repository/branches/dev",
        200,
        json!({"name": "dev", "commit": {"id": "abc123"}}),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v4/projects/7/protected_branches/dev",
        200,
        json!({"name": "dev", "allow_force_push": true, "push_access_levels": [
            {"access_level": 40, "access_level_description": "Maintainers",
             "user_id": null, "group_id": null}]}),
    )
    .await;
    reply(&server, "GET", "/api/v4/projects/7/labels", 200, json!([])).await;
    Mock::given(method("PATCH"))
        .and(path("/api/v4/projects/7/protected_branches/dev"))
        .and(body_json(json!({"allow_force_push": false})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    let gitlab = GitLabAdapter::new(&server.uri(), "t").unwrap();
    let rules = gitlab.branch_rules(&repo(), "dev").await.unwrap();
    assert_eq!(
        rules.force_push,
        Some(Pushers::Named(vec!["Maintainers".into()]))
    );
    let items = fix(
        &gitlab,
        ForgeKind::GitLab,
        "acme/app",
        ItemId::BasePush,
        &strict(),
    )
    .await
    .unwrap();
    let push = item(&items, ItemId::BasePush);
    assert_eq!(
        (push.reason, push.detail.as_deref()),
        (Some(Reason::ForcePushAllowed), Some("Maintainers"))
    );
    let review = item(&items, ItemId::ReviewCheck);
    assert_eq!(
        (review.state, review.reason, review.fixable),
        (State::Unreadable, Some(Reason::Unsupported), false)
    );
    let err = gitlab
        .apply_setting(
            &repo(),
            &SettingFix::AddRequiredCheck {
                branch: "dev".into(),
                context: "gitoodo/review".into(),
            },
        )
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        gitoodo_core::forge::ForgeError::Rejected { status: 501, .. }
    ));
}

/// A Forgejo/Gitea repo whose `dev` rule (`rule`, as a function of whether the token's account
/// may push for the moment) requires checks, and whose open pull request 6 reported `reported`.
async fn reporting_server(
    rule: impl Fn(bool) -> Value + Send + Sync + 'static,
    reported: &str,
) -> (MockServer, std::sync::Arc<std::sync::atomic::AtomicBool>) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let server = MockServer::start().await;
    reply(
        &server,
        "GET",
        "/api/v1/user/repos",
        200,
        json!([{"full_name": "acme/app", "id": 7, "html_url": "http://internal/acme/app",
            "owner": {"login": "acme"}}]),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app",
        200,
        gitea_admin_repo(),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/labels",
        200,
        json!([]),
    )
    .await;
    reply(&server, "GET", "/api/v1/orgs/acme/labels", 404, json!({})).await;
    branches(&server, &["dev"]).await;
    reply(
        &server,
        "GET",
        "/api/v1/user",
        200,
        json!({"login": "gitoodo"}),
    )
    .await;
    let open = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&open);
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/branch_protections"))
        .respond_with(move |_: &wiremock::Request| {
            ResponseTemplate::new(200).set_body_json(rule(seen.load(Ordering::SeqCst)))
        })
        .mount(&server)
        .await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/pulls",
        200,
        json!([{"number": 6, "head": {"sha": "abc"}, "base": {"ref": "dev"}}]),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/pulls/6",
        200,
        json!({"head": {"sha": "abc"}, "base": {"ref": "dev"}}),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/commits/abc/status",
        200,
        json!({"state": "success", "total_count": 1,
            "statuses": [{"context": reported, "status": "success"}]}),
    )
    .await;
    (server, open)
}

/// Dataport (2026-11-30): the rule required a check no CI ever reported, so every merge
/// waited. A check that is not the gate leaves the rule; the others stay.
#[tokio::test]
async fn gitea_takes_a_check_nothing_reports_off_the_rule() {
    let (server, _) = reporting_server(
        |_| {
            json!([{"rule_name": "dev", "enable_push": false, "enable_force_push": false,
                "enable_status_check": true, "status_check_contexts": ["ci / test", "lint"]}])
        },
        "lint",
    )
    .await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/branch_protections/dev"))
        .and(body_json(
            json!({"enable_status_check": true, "status_check_contexts": ["lint"]}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    let items = check(&gitea(&server), ForgeKind::Gitea, "acme/app", &profile())
        .await
        .unwrap();
    let checks = item(&items, ItemId::ReportingChecks);
    assert_eq!(
        (checks.detail.as_deref(), checks.fixable),
        (Some("ci / test"), true)
    );
    fix(
        &gitea(&server),
        ForgeKind::Gitea,
        "acme/app",
        ItemId::ReportingChecks,
        &profile(),
    )
    .await
    .unwrap();
}

/// The gate check that never reports gets its workflow, on a runner the forge lists. The
/// locked base branch refuses the file, so Gitoodo's own account may push for that one write,
/// and the rule is closed again.
#[tokio::test]
async fn gitea_writes_the_missing_gate_workflow_past_the_lock() {
    use std::sync::atomic::Ordering;
    let (server, open) = reporting_server(
        |open| {
            json!([{"rule_name": "dev", "enable_push": open, "enable_push_whitelist": open,
                "push_whitelist_usernames": if open { json!(["gitoodo"]) } else { json!([]) },
                "enable_force_push": false, "enable_status_check": true,
                "status_check_contexts": ["gate / gate (pull_request)"]}])
        },
        "gitoodo/review",
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/actions/runners",
        200,
        json!([{"id": 1, "name": "nas", "status": "idle", "labels": ["nas-gate"]}]),
    )
    .await;
    let gate = "/api/v1/repos/acme/app/contents/.forgejo/workflows/gate.yml";
    reply(&server, "GET", gate, 404, json!({})).await;
    let first = std::sync::Arc::clone(&open);
    Mock::given(method("POST"))
        .and(path(gate))
        .respond_with(move |_: &wiremock::Request| {
            if first.load(Ordering::SeqCst) {
                ResponseTemplate::new(201).set_body_json(json!({}))
            } else {
                ResponseTemplate::new(403)
                    .set_body_json(json!({"message": "user cannot commit to repo"}))
            }
        })
        .expect(2)
        .mount(&server)
        .await;
    let unlock = std::sync::Arc::clone(&open);
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/branch_protections/dev"))
        .and(body_json(
            json!({"enable_push": true, "enable_push_whitelist": true,
            "push_whitelist_usernames": ["gitoodo"], "push_whitelist_teams": []}),
        ))
        .respond_with(move |_: &wiremock::Request| {
            unlock.store(true, Ordering::SeqCst);
            ResponseTemplate::new(200).set_body_json(json!({}))
        })
        .expect(1)
        .mount(&server)
        .await;
    let lock = std::sync::Arc::clone(&open);
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/branch_protections/dev"))
        .and(body_json(
            json!({"enable_push": false, "enable_push_whitelist": false,
            "push_whitelist_usernames": [], "push_whitelist_teams": []}),
        ))
        .respond_with(move |_: &wiremock::Request| {
            lock.store(false, Ordering::SeqCst);
            ResponseTemplate::new(200).set_body_json(json!({}))
        })
        .expect(1)
        .mount(&server)
        .await;
    // The check stays required: its workflow reports it from the next pull request on.
    Mock::given(method("PATCH"))
        .and(body_json(
            json!({"enable_status_check": false, "status_check_contexts": []}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(0)
        .mount(&server)
        .await;
    fix(
        &gitea(&server),
        ForgeKind::Gitea,
        "acme/app",
        ItemId::ReportingChecks,
        &profile(),
    )
    .await
    .unwrap();
    assert!(!open.load(Ordering::SeqCst), "the rule is closed again");
    let requests = server.received_requests().await.unwrap();
    let written = requests
        .iter()
        .rfind(|r| r.method.as_str() == "POST" && r.url.path() == gate)
        .unwrap();
    let body: Value = serde_json::from_slice(&written.body).unwrap();
    use base64::Engine as _;
    let text = String::from_utf8(
        base64::engine::general_purpose::STANDARD
            .decode(body["content"].as_str().unwrap())
            .unwrap(),
    )
    .unwrap();
    assert!(text.contains("runs-on: nas-gate\n"), "{text}");
    assert!(!text.contains("uses:"), "{text}");
}

/// No runner anywhere the token can see: a workflow would never start, so the gate check
/// leaves the rule instead, and no merge waits for it.
#[tokio::test]
async fn gitea_without_a_runner_takes_the_gate_check_off_the_rule() {
    let (server, _) = reporting_server(
        |_| {
            json!([{"rule_name": "dev", "enable_push": false, "enable_force_push": false,
                "enable_status_check": true,
                "status_check_contexts": ["gate / gate (pull_request)"]}])
        },
        "gitoodo/review",
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/actions/runners",
        200,
        json!([]),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/contents/.forgejo/workflows/gate.yml",
        404,
        json!({}),
    )
    .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
        .expect(0)
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/branch_protections/dev"))
        .and(body_json(
            json!({"enable_status_check": false, "status_check_contexts": []}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    fix(
        &gitea(&server),
        ForgeKind::Gitea,
        "acme/app",
        ItemId::ReportingChecks,
        &profile(),
    )
    .await
    .unwrap();
}

/// The runners come from the repository, its owner (here the token's own account, since the
/// owner is no organisation) and the instance; a scope the token may not list makes the
/// answer incomplete instead of empty.
#[tokio::test]
async fn gitea_lists_the_runners_of_every_scope_it_may_read() {
    let server = MockServer::start().await;
    let runners =
        |labels: Value| json!([{"id": 1, "name": "r", "status": "idle", "labels": labels}]);
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/actions/runners",
        200,
        runners(json!(["repo-own"])),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v1/orgs/acme/actions/runners",
        404,
        json!({}),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v1/user",
        200,
        json!({"login": "acme"}),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v1/user/actions/runners",
        200,
        runners(json!(["mine"])),
    )
    .await;
    reply(
        &server,
        "GET",
        "/api/v1/admin/actions/runners",
        403,
        json!({}),
    )
    .await;
    let found = gitea(&server).ci_runners(&repo()).await.unwrap();
    let labels: Vec<&str> = found
        .runners
        .iter()
        .flat_map(|r| r.labels.iter().map(String::as_str))
        .collect();
    assert_eq!(labels, ["repo-own", "mine"]);
    assert!(!found.complete);
}

#[tokio::test]
async fn readiness_checks_the_approval_policy_on_the_resolved_target() {
    let mut repo = gitea_admin_repo();
    repo["default_branch"] = json!("main");
    let mut rules = open_gitea_rule();
    rules[0]["rule_name"] = json!("develop");
    let server = gitea_server(repo, rules, json!([])).await;
    reply(
        &server,
        "GET",
        "/api/v1/repos/acme/app/branches/develop",
        200,
        json!({"commit": {"id": "d1"}}),
    )
    .await;
    Mock::given(method("GET"))
        .and(path(
            "/api/v1/repos/acme/app/contents/.gitoodo/approvals.yml",
        ))
        .and(wiremock::matchers::query_param("ref", "develop"))
        .respond_with(ResponseTemplate::new(200).set_body_json(enforcing_policy()))
        .mount(&server)
        .await;
    let profile = ReadinessProfile {
        base_branch: "develop".into(),
        ..profile()
    };
    let items = check(&gitea(&server), ForgeKind::Gitea, "acme/app", &profile)
        .await
        .unwrap();
    assert!(has(&items, ItemId::ApprovalsCheck));
}

async fn branches(server: &MockServer, existing: &[&str]) {
    for name in existing {
        reply(
            server,
            "GET",
            &format!("/api/v1/repos/acme/app/branches/{name}"),
            200,
            json!({"name": name, "commit": {"id": "abc123"}}),
        )
        .await;
    }
}

fn base(name: &str) -> ReadinessProfile {
    ReadinessProfile {
        base_branch: name.into(),
        ..profile()
    }
}

/// Only `main`, no setting: the forge's default is the target and fits. Nothing is written.
#[tokio::test]
async fn a_repo_with_only_main_has_its_target_branch() {
    let server = gitea_server(
        json!({"default_branch": "main", "permissions": {"admin": true}}),
        json!([]),
        json!([]),
    )
    .await;
    branches(&server, &["main"]).await;
    let items = check(&gitea(&server), ForgeKind::Gitea, "acme/app", &base(""))
        .await
        .unwrap();
    assert_eq!(item(&items, ItemId::TargetBranch).state, State::Fits);
    let writes = server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .filter(|r| r.method.as_str() != "GET")
        .count();
    assert_eq!(writes, 0);
}

/// `develop` is the configured target while `main` stays the default: both fit, and fixing
/// anything never touches the default branch.
#[tokio::test]
async fn develop_next_to_main_is_the_target_and_the_default_is_never_set() {
    let server = gitea_server(
        json!({"default_branch": "main", "default_delete_branch_after_merge": false,
            "allow_squash_merge": true, "permissions": {"admin": true}}),
        json!([]),
        json!([]),
    )
    .await;
    branches(&server, &["main", "develop"]).await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    let items = check(
        &gitea(&server),
        ForgeKind::Gitea,
        "acme/app",
        &base("develop"),
    )
    .await
    .unwrap();
    assert_eq!(item(&items, ItemId::TargetBranch).state, State::Fits);
    fix(
        &gitea(&server),
        ForgeKind::Gitea,
        "acme/app",
        ItemId::DeleteBranchAfterMerge,
        &base("develop"),
    )
    .await
    .unwrap();
    for request in server.received_requests().await.unwrap() {
        if request.method.as_str() == "PATCH" {
            let body: Value = serde_json::from_slice(&request.body).unwrap();
            assert!(body.get("default_branch").is_none(), "{body}");
        }
    }
}

/// A configured target that does not exist is named, not replaced by the default branch.
#[tokio::test]
async fn a_configured_target_branch_that_is_missing_is_reported() {
    let server = gitea_server(
        json!({"default_branch": "main", "permissions": {"admin": true}}),
        json!([]),
        json!([]),
    )
    .await;
    branches(&server, &["main"]).await;
    let items = check(
        &gitea(&server),
        ForgeKind::Gitea,
        "acme/app",
        &base("develop"),
    )
    .await
    .unwrap();
    let branch = item(&items, ItemId::TargetBranch);
    assert_eq!(branch.reason, Some(Reason::TargetBranchMissing));
    assert_eq!(branch.detail.as_deref(), Some("develop"));
    assert!(!branch.fixable);
}
