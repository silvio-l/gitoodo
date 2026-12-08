//! Merge gate against mocked GitHub and GitLab: an unprotected branch does not merge red or
//! running CI, rulesets are read, a head without CI waits for the grace period, GitLab's 406 and
//! linear projects lead to a rebase.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use gitoodo_core::forge::github::GithubAdapter;
use gitoodo_core::forge::gitlab::GitLabAdapter;
use gitoodo_core::forge::{ForgeAdapter, RetryPolicy};
use gitoodo_core::model::{ChecksState, MergeMethod, Repo};
use gitoodo_core::orchestration::dispatch::merge::{
    HeadClock, MergeOutcome, merge_with_style, resolve_style,
};
use gitoodo_core::work_key::WorkItem;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use wiremock::matchers::{body_json, method, path, query_param};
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
        html_url: "http://internal/acme/app".into(),
    }
}

async fn get(server: &MockServer, p: &str, status: u16, body: Value) {
    Mock::given(method("GET"))
        .and(path(p))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server)
        .await;
}

async fn never(server: &MockServer, m: &str, p: &str) {
    Mock::given(method(m))
        .and(path(p))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(server)
        .await;
}

// ---------------------------------------------------------------- GitHub

fn github(server: &MockServer) -> GithubAdapter {
    GithubAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST)
}

/// A GitHub repo (squash, auto-merge allowed) whose pull 4 has head `abc` with `runs`; classic
/// protection answers `protection`, the rulesets of `dev` are `rules`.
async fn github_repo(server: &MockServer, runs: Value, protection: (u16, Value), rules: Value) {
    get(
        server,
        "/api/v3/repos/acme/app",
        200,
        json!({"allow_merge_commit": false, "allow_squash_merge": true,
               "allow_rebase_merge": false, "allow_auto_merge": true}),
    )
    .await;
    get(
        server,
        "/api/v3/repos/acme/app/pulls/4",
        200,
        json!({"node_id": "PR_1", "head": {"sha": "abc"}, "base": {"ref": "dev"}}),
    )
    .await;
    get(
        server,
        "/api/v3/repos/acme/app/commits/abc/status",
        200,
        json!({"state": "pending", "total_count": 0, "statuses": []}),
    )
    .await;
    get(
        server,
        "/api/v3/repos/acme/app/commits/abc/check-runs",
        200,
        json!({ "check_runs": runs }),
    )
    .await;
    get(
        server,
        "/api/v3/repos/acme/app/branches/dev/protection/required_status_checks",
        protection.0,
        protection.1,
    )
    .await;
    get(
        server,
        "/api/v3/repos/acme/app/rules/branches/dev",
        200,
        rules,
    )
    .await;
}

fn run(name: &str, status: &str, conclusion: Option<&str>) -> Value {
    json!({"name": name, "status": status, "conclusion": conclusion})
}

fn unprotected() -> (u16, Value) {
    (404, json!({"message": "Branch not protected"}))
}

#[tokio::test]
async fn github_unprotected_branch_does_not_merge_failing_or_running_checks() {
    for (runs, want) in [
        (
            json!([run("build", "completed", Some("failure"))]),
            MergeOutcome::ChecksFailed,
        ),
        (
            json!([run("build", "in_progress", None)]),
            MergeOutcome::Waiting,
        ),
        (
            json!([
                run("build", "completed", Some("success")),
                run("e2e", "queued", None)
            ]),
            MergeOutcome::Waiting,
        ),
    ] {
        let server = MockServer::start().await;
        github_repo(&server, runs, unprotected(), json!([])).await;
        // No auto-merge (GitHub would merge an unprotected pull at once) and no merge call.
        never(&server, "POST", "/api/v3/graphql").await;
        never(&server, "PUT", "/api/v3/repos/acme/app/pulls/4/merge").await;
        let forge = github(&server);
        let mut style = resolve_style(&forge, &repo(), MergeMethod::Squash, false)
            .await
            .unwrap();
        style.ci_grace = Duration::ZERO;
        let got = merge_with_style(
            &forge,
            &repo(),
            4,
            WorkItem::Issue(5),
            &style,
            &mut HeadClock::default(),
        )
        .await
        .unwrap();
        assert_eq!(got, want);
    }
}

#[tokio::test]
async fn github_unprotected_branch_merges_green_checks_pinned_to_the_head() {
    let server = MockServer::start().await;
    github_repo(
        &server,
        json!([
            run("build", "completed", Some("success")),
            run("docs", "completed", Some("skipped"))
        ]),
        unprotected(),
        json!([]),
    )
    .await;
    never(&server, "POST", "/api/v3/graphql").await;
    Mock::given(method("PUT"))
        .and(path("/api/v3/repos/acme/app/pulls/4/merge"))
        .and(body_json(json!({"merge_method": "squash", "sha": "abc"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"merged": true})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path("/api/v3/repos/acme/app/issues/5"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    let forge = github(&server);
    let style = resolve_style(&forge, &repo(), MergeMethod::Squash, false)
        .await
        .unwrap();
    let got = merge_with_style(
        &forge,
        &repo(),
        4,
        WorkItem::Issue(5),
        &style,
        &mut HeadClock::default(),
    )
    .await
    .unwrap();
    assert!(matches!(got, MergeOutcome::Merged { .. }));
}

#[tokio::test]
async fn github_ruleset_required_checks_are_honored() {
    let server = MockServer::start().await;
    github_repo(
        &server,
        json!([run("lint", "completed", Some("success"))]),
        unprotected(),
        json!([
            {"type": "pull_request", "parameters": {"required_approving_review_count": 0}},
            {"type": "required_status_checks", "parameters": {
                "strict_required_status_checks_policy": false,
                "required_status_checks": [{"context": "build", "integration_id": null}]
            }}
        ]),
    )
    .await;
    let forge = github(&server);
    let required = forge.required_checks(&repo(), 4).await.unwrap();
    assert!(required.required_known);
    let states: Vec<_> = required
        .checks
        .iter()
        .map(|c| (c.name.as_str(), c.state))
        .collect();
    // `build` is required by the ruleset and not reported yet: pending, not "no checks".
    assert_eq!(states, [("build", ChecksState::Pending)]);
    // The forge enforces a check, so its own auto-merge waits for it.
    Mock::given(method("POST"))
        .and(path("/api/v3/graphql"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": {}})))
        .expect(1)
        .mount(&server)
        .await;
    never(&server, "PUT", "/api/v3/repos/acme/app/pulls/4/merge").await;
    let style = resolve_style(&forge, &repo(), MergeMethod::Squash, false)
        .await
        .unwrap();
    let got = merge_with_style(
        &forge,
        &repo(),
        4,
        WorkItem::Issue(5),
        &style,
        &mut HeadClock::default(),
    )
    .await
    .unwrap();
    assert_eq!(
        got,
        MergeOutcome::AutoMergeEnabled {
            method: MergeMethod::Squash
        }
    );
}

#[tokio::test]
async fn github_ruleset_checks_count_when_classic_protection_is_hidden() {
    let server = MockServer::start().await;
    github_repo(
        &server,
        json!([run("lint", "completed", Some("success"))]),
        (403, json!({"message": "Resource not accessible"})),
        json!([{"type": "required_status_checks", "parameters": {
            "required_status_checks": [{"context": "build"}]
        }}]),
    )
    .await;
    let got = github(&server).required_checks(&repo(), 4).await.unwrap();
    assert!(!got.required_known);
    let names: Vec<_> = got.checks.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["lint", "build"]);
    assert_eq!(got.state(), ChecksState::Pending);
}

#[tokio::test]
async fn github_repo_without_any_ci_merges_after_the_grace_period() {
    let server = MockServer::start().await;
    github_repo(&server, json!([]), unprotected(), json!([])).await;
    Mock::given(method("PUT"))
        .and(path("/api/v3/repos/acme/app/pulls/4/merge"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"merged": true})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path("/api/v3/repos/acme/app/issues/5"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    let forge = github(&server);
    let style = resolve_style(&forge, &repo(), MergeMethod::Squash, false)
        .await
        .unwrap();
    // The default grace period: a fresh head waits ...
    let mut clock = HeadClock::default();
    let got = merge_with_style(&forge, &repo(), 4, WorkItem::Issue(5), &style, &mut clock)
        .await
        .unwrap();
    assert_eq!(got, MergeOutcome::Waiting);
    // ... and merges once the head has been without any check for longer than that.
    let mut clock = HeadClock::seen("abc", Instant::now() - style.ci_grace);
    let got = merge_with_style(&forge, &repo(), 4, WorkItem::Issue(5), &style, &mut clock)
        .await
        .unwrap();
    assert!(matches!(got, MergeOutcome::Merged { .. }));
}

// ---------------------------------------------------------------- GitLab

fn gitlab(server: &MockServer) -> GitLabAdapter {
    GitLabAdapter::new(&server.uri(), "tok")
        .unwrap()
        .with_retry(FAST)
}

const MR: &str = "/api/v4/projects/7/merge_requests/4";

fn mr(extra: &Value) -> Value {
    let mut v =
        json!({"iid": 4, "title": "t", "description": "", "web_url": "http://x", "sha": "abc"});
    for (k, val) in extra.as_object().unwrap() {
        v[k] = val.clone();
    }
    v
}

async fn gitlab_project(server: &MockServer, merge_method: &str, must_pass: bool) {
    get(
        server,
        "/api/v4/projects/7",
        200,
        json!({"squash_option": "default_off", "merge_method": merge_method,
               "only_allow_merge_if_pipeline_succeeds": must_pass}),
    )
    .await;
}

/// The single-MR payload for every call without a more specific mock.
async fn gitlab_mr(server: &MockServer, extra: Value) {
    Mock::given(method("GET"))
        .and(path(MR))
        .respond_with(ResponseTemplate::new(200).set_body_json(mr(&extra)))
        .with_priority(5)
        .mount(server)
        .await;
}

#[tokio::test]
async fn gitlab_linear_projects_offer_their_method_and_need_the_base() {
    let server = MockServer::start().await;
    gitlab_project(&server, "ff", false).await;
    let options = gitlab(&server).merge_options(&repo()).await.unwrap();
    assert_eq!(
        options.methods,
        [MergeMethod::FastForward, MergeMethod::Squash]
    );
    assert!(options.linear);
    let server = MockServer::start().await;
    gitlab_project(&server, "rebase_merge", false).await;
    let options = gitlab(&server).merge_options(&repo()).await.unwrap();
    assert_eq!(options.methods, [MergeMethod::Merge, MergeMethod::Squash]);
    assert!(options.linear);
    let server = MockServer::start().await;
    gitlab_project(&server, "merge", false).await;
    assert!(!gitlab(&server).merge_options(&repo()).await.unwrap().linear);
}

#[tokio::test]
async fn gitlab_406_on_a_stale_branch_is_behind_and_rebased_by_the_forge() {
    let server = MockServer::start().await;
    gitlab_project(&server, "ff", false).await;
    gitlab_mr(
        &server,
        json!({"head_pipeline": {"status": "success", "sha": "abc"}}),
    )
    .await;
    // Up to date when the gate looks first; behind once the merge was refused.
    Mock::given(method("GET"))
        .and(path(MR))
        .and(query_param("include_diverged_commits_count", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(mr(&json!({
            "detailed_merge_status": "mergeable", "diverged_commits_count": 0
        }))))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(MR))
        .and(query_param("include_diverged_commits_count", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(mr(&json!({
            "detailed_merge_status": "need_rebase", "diverged_commits_count": 2
        }))))
        .with_priority(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(MR))
        .and(query_param("include_rebase_in_progress", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(mr(&json!({
            "rebase_in_progress": false, "has_conflicts": false
        }))))
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{MR}/merge")))
        .and(body_json(
            json!({"squash": false, "should_remove_source_branch": true, "sha": "abc"}),
        ))
        .respond_with(
            ResponseTemplate::new(406)
                .set_body_json(json!({"message": "406 Branch cannot be merged"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{MR}/rebase")))
        .respond_with(ResponseTemplate::new(202).set_body_json(json!({"rebase_in_progress": true})))
        .expect(1)
        .mount(&server)
        .await;
    let forge = gitlab(&server);
    let style = resolve_style(&forge, &repo(), MergeMethod::FastForward, true)
        .await
        .unwrap();
    assert!(style.linear);
    let got = merge_with_style(
        &forge,
        &repo(),
        4,
        WorkItem::Issue(5),
        &style,
        &mut HeadClock::default(),
    )
    .await
    .unwrap();
    // The forge rebases; the new head is awaited like a push.
    assert_eq!(got, MergeOutcome::Waiting);
}

#[tokio::test]
async fn gitlab_branch_that_cannot_be_rebased_by_the_forge_is_behind() {
    let server = MockServer::start().await;
    gitlab_project(&server, "rebase_merge", false).await;
    gitlab_mr(
        &server,
        json!({"detailed_merge_status": "need_rebase", "diverged_commits_count": 1,
               "has_conflicts": true, "rebase_in_progress": false}),
    )
    .await;
    never(&server, "PUT", &format!("{MR}/rebase")).await;
    never(&server, "PUT", &format!("{MR}/merge")).await;
    let forge = gitlab(&server);
    let style = resolve_style(&forge, &repo(), MergeMethod::Squash, true)
        .await
        .unwrap();
    let got = merge_with_style(
        &forge,
        &repo(),
        4,
        WorkItem::Issue(5),
        &style,
        &mut HeadClock::default(),
    )
    .await
    .unwrap();
    assert_eq!(
        got,
        MergeOutcome::Behind {
            method: MergeMethod::Squash
        }
    );
}

#[tokio::test]
async fn gitlab_pipeline_states_gate_the_merge() {
    for (extra, must_pass, want_checks, want_state) in [
        // A running pipeline is pending, required or not.
        (
            json!({"head_pipeline": {"status": "running", "sha": "abc"}}),
            false,
            0,
            ChecksState::Pending,
        ),
        // A pipeline of an older head does not count for the new one.
        (
            json!({"head_pipeline": {"status": "success", "sha": "old"}}),
            false,
            0,
            ChecksState::Pending,
        ),
        // "Pipelines must succeed" and no pipeline yet: required and pending.
        (json!({}), true, 1, ChecksState::Pending),
        // No pipeline and nothing required: no check at all (the grace period decides).
        (json!({}), false, 0, ChecksState::None),
    ] {
        let server = MockServer::start().await;
        gitlab_project(&server, "merge", must_pass).await;
        gitlab_mr(&server, extra.clone()).await;
        let got = gitlab(&server).required_checks(&repo(), 4).await.unwrap();
        assert!(got.required_known);
        assert_eq!(got.checks.len(), want_checks, "{extra}");
        let state = got
            .checks
            .iter()
            .chain(&got.reported)
            .map(|c| c.state)
            .fold(ChecksState::None, gitoodo_core::forge::pulls::worst);
        assert_eq!(state, want_state, "{extra}");
    }
}

#[tokio::test]
async fn gitlab_running_pipeline_without_required_setting_waits() {
    let server = MockServer::start().await;
    gitlab_project(&server, "merge", false).await;
    gitlab_mr(
        &server,
        json!({"head_pipeline": {"status": "running", "sha": "abc"}}),
    )
    .await;
    never(&server, "PUT", &format!("{MR}/merge")).await;
    let forge = gitlab(&server);
    let mut style = resolve_style(&forge, &repo(), MergeMethod::Squash, false)
        .await
        .unwrap();
    style.ci_grace = Duration::ZERO;
    let got = merge_with_style(
        &forge,
        &repo(),
        4,
        WorkItem::Issue(5),
        &style,
        &mut HeadClock::default(),
    )
    .await
    .unwrap();
    assert_eq!(got, MergeOutcome::Waiting);
}
