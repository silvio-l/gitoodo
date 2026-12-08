//! Merge step against a mocked Forgejo: auto-merge, SHA-pinned fallback, waiting, failing checks,
//! the CI grace period and glob protection rules.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::{ForgeError, RetryPolicy};
use gitoodo_core::model::{MergeMethod, Repo};
use gitoodo_core::orchestration::dispatch::merge::{
    CHECKS_MISSING_AFTER, HeadClock, MergeOutcome, Watched, close_superseded, merge_when_ready,
    merge_with_style, recover_pulls, resolve_style, watch_pull,
};
use gitoodo_core::work_key::WorkItem;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};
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
        html_url: "http://internal/acme/app".into(),
    }
}

fn adapter(server: &MockServer) -> GiteaAdapter {
    // Wiremock reuses server URLs. Give each adapter its own credential so a cached
    // forbidden branch-protection response cannot leak between scenarios.
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let token = format!("test-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    GiteaAdapter::new(&server.uri(), &token)
        .unwrap()
        .with_retry(FAST)
}

async fn ok(server: &MockServer, m: &str, p: &str, status: u16, body: Value) {
    Mock::given(method(m))
        .and(path(p))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server)
        .await;
}

/// Branch protection the token cannot read (no admin right).
const HIDDEN: (u16, &str) = (403, "{}");

/// A rule for `dev` that requires the `ci` check.
const REQUIRES_CI: (u16, &str) = (
    200,
    r#"[{"rule_name":"dev","enable_status_check":true,"status_check_contexts":["ci"]}]"#,
);

async fn repo_and_pull(server: &MockServer, ff_only: bool, status: &str) {
    repo_and_pull_on(server, ff_only, status, "b1", HIDDEN).await;
}

/// `base_head` is the current head of `dev`; the pull was cut from `b1`. `protection` is the
/// answer to the branch protection list (status, JSON body).
async fn repo_and_pull_on(
    server: &MockServer,
    ff_only: bool,
    status: &str,
    base_head: &str,
    protection: (u16, &str),
) {
    ok(
        server,
        "GET",
        "/api/v1/repos/acme/app/branches/dev",
        200,
        json!({"commit": {"id": base_head}}),
    )
    .await;
    ok(
        server,
        "GET",
        "/api/v1/repos/acme/app",
        200,
        json!({"allow_merge_commits": false, "allow_squash_merge": !ff_only,
               "allow_rebase": false, "allow_fast_forward_only_merge": ff_only}),
    )
    .await;
    ok(
        server,
        "GET",
        "/api/v1/repos/acme/app/pulls/6",
        200,
        json!({"head": {"sha": "abc"}, "base": {"ref": "dev"}, "merge_base": "b1"}),
    )
    .await;
    ok(
        server,
        "GET",
        "/api/v1/repos/acme/app/commits/abc/status",
        200,
        json!({"state": status, "total_count": 1, "statuses": [{"context": "ci", "status": status}]}),
    )
    .await;
    ok(
        server,
        "GET",
        "/api/v1/repos/acme/app/branch_protections",
        protection.0,
        serde_json::from_str(protection.1).unwrap(),
    )
    .await;
}

/// The forge's own auto-merge request: answer `status` for the given merge style, expected
/// `times` times.
async fn auto_merge(server: &MockServer, style: &str, status: u16, times: u64) {
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/pulls/6/merge"))
        .and(body_json(json!({
            "Do": style, "merge_when_checks_succeed": true, "delete_branch_after_merge": true
        })))
        .respond_with(ResponseTemplate::new(status).set_body_json(json!({"message": "no"})))
        .expect(times)
        .mount(server)
        .await;
}

async fn closes_issue(server: &MockServer, times: u64) {
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/issues/5"))
        .and(body_json(json!({"state": "closed"})))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
        .expect(times)
        .mount(server)
        .await;
}

#[tokio::test]
async fn green_checks_merge_pinned_to_the_head_and_close_the_issue() {
    let server = MockServer::start().await;
    repo_and_pull(&server, true, "success").await;
    // The rules are hidden: the forge's auto-merge might merge without waiting, so it is not used.
    auto_merge(&server, "fast-forward-only", 405, 0).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/pulls/6/merge"))
        .and(body_json(json!({
            "Do": "fast-forward-only", "head_commit_id": "abc", "delete_branch_after_merge": true
        })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    closes_issue(&server, 1).await;
    let got = merge_when_ready(
        &adapter(&server),
        &repo(),
        6,
        WorkItem::Issue(5),
        MergeMethod::Squash,
    )
    .await
    .unwrap();
    assert_eq!(
        got,
        MergeOutcome::Merged {
            method: MergeMethod::FastForward,
            sha: "abc".into()
        }
    );
}

/// A green gate beside jobs Forgejo Actions skipped (their `if:` left them out) merges: a skipped
/// job never reports again, so it must not keep the pull request waiting.
#[tokio::test]
async fn a_green_gate_beside_skipped_jobs_merges() {
    let server = MockServer::start().await;
    repo_and_pull(&server, true, "success").await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/commits/abc/status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "state": "success", "total_count": 3, "statuses": [
                {"context": "gate/nas", "status": "success"},
                {"context": "gate / nas (pull_request)", "status": "skipped"},
                {"context": "gate / status (pull_request)", "status": "skipped"}
            ]
        })))
        .with_priority(1)
        .mount(&server)
        .await;
    auto_merge(&server, "fast-forward-only", 405, 0).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/pulls/6/merge"))
        .and(body_json(json!({
            "Do": "fast-forward-only", "head_commit_id": "abc", "delete_branch_after_merge": true
        })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    closes_issue(&server, 1).await;
    let got = merge_when_ready(
        &adapter(&server),
        &repo(),
        6,
        WorkItem::Issue(5),
        MergeMethod::Squash,
    )
    .await
    .unwrap();
    assert!(matches!(got, MergeOutcome::Merged { .. }), "{got:?}");
}

/// Forgejo's answer to closing an issue that still has open dependencies of its own feature.
async fn refuses_close_for_dependencies(server: &MockServer) {
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/issues/5"))
        .and(body_json(json!({"state": "closed"})))
        .respond_with(ResponseTemplate::new(412).set_body_json(json!({
            "message": "cannot close this issue because it still has open dependencies"
        })))
        .expect(1)
        .mount(server)
        .await;
}

/// whispaste #664: the merge went through, only the close was refused for open dependencies.
/// That is a merge whose issue waits, never a failed merge that is tried again.
#[tokio::test]
async fn a_merge_whose_issue_the_forge_keeps_open_for_dependencies_waits() {
    let server = MockServer::start().await;
    repo_and_pull(&server, true, "success").await;
    auto_merge(&server, "fast-forward-only", 405, 0).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/pulls/6/merge"))
        .and(body_json(json!({
            "Do": "fast-forward-only", "head_commit_id": "abc", "delete_branch_after_merge": true
        })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    refuses_close_for_dependencies(&server).await;
    let got = merge_when_ready(
        &adapter(&server),
        &repo(),
        6,
        WorkItem::Issue(5),
        MergeMethod::Squash,
    )
    .await
    .unwrap();
    assert_eq!(
        got,
        MergeOutcome::MergedWaiting {
            method: MergeMethod::FastForward,
            sha: "abc".into()
        }
    );
}

#[tokio::test]
async fn pending_and_failed_checks_do_not_merge() {
    for (status, want) in [
        ("pending", MergeOutcome::Waiting),
        ("failure", MergeOutcome::ChecksFailed),
    ] {
        let server = MockServer::start().await;
        repo_and_pull(&server, false, status).await;
        auto_merge(&server, "squash", 405, 0).await;
        closes_issue(&server, 0).await;
        let got = merge_when_ready(
            &adapter(&server),
            &repo(),
            6,
            WorkItem::Issue(5),
            MergeMethod::Squash,
        )
        .await
        .unwrap();
        assert_eq!(got, want, "{status}");
    }
}

#[tokio::test]
async fn a_moved_head_is_a_rejection_and_closes_nothing() {
    let server = MockServer::start().await;
    repo_and_pull(&server, false, "success").await;
    auto_merge(&server, "squash", 405, 0).await;
    ok(
        &server,
        "POST",
        "/api/v1/repos/acme/app/pulls/6/merge",
        409,
        json!({"message": "head commit id mismatch"}),
    )
    .await;
    closes_issue(&server, 0).await;
    let err = merge_when_ready(
        &adapter(&server),
        &repo(),
        6,
        WorkItem::Issue(5),
        MergeMethod::Squash,
    )
    .await
    .unwrap_err();
    assert!(matches!(
        err,
        gitoodo_core::orchestration::dispatch::merge::MergeError::Forge(ForgeError::Rejected {
            status: 409,
            ..
        })
    ));
}

#[tokio::test]
async fn forge_auto_merge_is_preferred_and_leaves_the_issue_open() {
    let server = MockServer::start().await;
    repo_and_pull_on(&server, false, "pending", "b1", REQUIRES_CI).await;
    auto_merge(&server, "squash", 200, 1).await;
    closes_issue(&server, 0).await;
    let got = merge_when_ready(
        &adapter(&server),
        &repo(),
        6,
        WorkItem::Issue(5),
        MergeMethod::Squash,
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
async fn a_stale_branch_on_a_fast_forward_only_repo_is_behind_and_never_merged() {
    let server = MockServer::start().await;
    repo_and_pull_on(&server, true, "success", "b2", HIDDEN).await;
    closes_issue(&server, 0).await;
    let got = merge_when_ready(
        &adapter(&server),
        &repo(),
        6,
        WorkItem::Issue(5),
        MergeMethod::Squash,
    )
    .await
    .unwrap();
    assert_eq!(
        got,
        MergeOutcome::Behind {
            method: MergeMethod::FastForward
        }
    );
}

fn issue_json(n: u64, state: &str) -> Value {
    json!({
        "number": n, "title": format!("issue {n}"), "body": "", "state": state,
        "labels": [], "assignees": [], "user": {"login": "bot"}, "comments": 0,
        "updated_at": "2026-11-09T10:00:00Z",
        "html_url": format!("http://internal/acme/app/issues/{n}")
    })
}

async fn pull_json(server: &MockServer, state: &str, merged: bool) {
    ok(
        server,
        "GET",
        "/api/v1/repos/acme/app/pulls/6",
        200,
        json!({"state": state, "merged": merged}),
    )
    .await;
}

#[tokio::test]
async fn a_pull_merged_by_the_forge_closes_the_still_open_issue() {
    let server = MockServer::start().await;
    pull_json(&server, "closed", true).await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/issues/5",
        200,
        issue_json(5, "open"),
    )
    .await;
    closes_issue(&server, 1).await;
    let got = watch_pull(&adapter(&server), &repo(), 6, WorkItem::Issue(5))
        .await
        .unwrap();
    assert_eq!(got, Watched::Merged { closed_issue: true });
}

#[tokio::test]
async fn a_merged_pull_whose_issue_has_open_dependencies_waits() {
    let server = MockServer::start().await;
    pull_json(&server, "closed", true).await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/issues/5",
        200,
        issue_json(5, "open"),
    )
    .await;
    refuses_close_for_dependencies(&server).await;
    let got = watch_pull(&adapter(&server), &repo(), 6, WorkItem::Issue(5))
        .await
        .unwrap();
    assert_eq!(got, Watched::MergedWaiting);
}

#[tokio::test]
async fn a_merged_pull_whose_issue_the_forge_closed_gets_no_second_close() {
    let server = MockServer::start().await;
    pull_json(&server, "closed", true).await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/issues/5",
        200,
        issue_json(5, "closed"),
    )
    .await;
    closes_issue(&server, 0).await;
    let got = watch_pull(&adapter(&server), &repo(), 6, WorkItem::Issue(5))
        .await
        .unwrap();
    assert_eq!(
        got,
        Watched::Merged {
            closed_issue: false
        }
    );
}

#[tokio::test]
async fn an_open_pull_stays_watched_and_a_pull_closed_unmerged_needs_a_human() {
    let server = MockServer::start().await;
    pull_json(&server, "open", false).await;
    closes_issue(&server, 0).await;
    assert_eq!(
        watch_pull(&adapter(&server), &repo(), 6, WorkItem::Issue(5))
            .await
            .unwrap(),
        Watched::Open
    );
    let server = MockServer::start().await;
    pull_json(&server, "closed", false).await;
    closes_issue(&server, 0).await;
    assert_eq!(
        watch_pull(&adapter(&server), &repo(), 6, WorkItem::Issue(5))
            .await
            .unwrap(),
        Watched::Closed
    );
}

#[tokio::test]
async fn open_pulls_of_our_open_issues_are_recovered_after_a_restart() {
    let server = MockServer::start().await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/pulls",
        200,
        json!([
            {"number": 6, "title": "pr", "body": "Closes #5", "html_url": "http://internal/p/6",
             "mergeable": true, "head": {"sha": "h1", "ref": "gitoodo/5-issue-5"}},
            {"number": 7, "title": "pr", "body": "Closes #8", "html_url": "http://internal/p/7",
             "mergeable": true, "head": {"sha": "h2", "ref": "gitoodo/8-issue-8"}},
            {"number": 9, "title": "pr", "body": "Closes #4", "html_url": "http://internal/p/9",
             "mergeable": true, "head": {"sha": "h3", "ref": "gitoodo/4-issue-4"}},
            // A second dispatcher pull for issue 5 must not create a second recovery.
            {"number": 12, "title": "second", "body": "Closes #5", "html_url": "http://internal/p/12",
             "mergeable": true, "head": {"sha": "h1", "ref": "gitoodo/5-second"}},
            // A person's own pull request for issue 3: never the dispatcher's to update or merge.
            {"number": 10, "title": "pr", "body": "Closes #3", "html_url": "http://internal/p/10",
             "mergeable": false, "head": {"sha": "h4", "ref": "feat/3-search"}},
            // Issue 2 already waits for a person: a restart does not ask again.
            {"number": 11, "title": "pr", "body": "Closes #2", "html_url": "http://internal/p/11",
             "mergeable": false, "head": {"sha": "h5", "ref": "gitoodo/2-issue-2"}}
        ]),
    )
    .await;
    for sha in ["h1", "h2", "h3", "h4", "h5"] {
        ok(
            &server,
            "GET",
            &format!("/api/v1/repos/acme/app/commits/{sha}/status"),
            200,
            json!({"state": "success", "total_count": 1, "statuses": []}),
        )
        .await;
    }
    ok(&server, "GET", "/api/v1/repos/acme/app/issues/5", 200, {
        let mut ordinary = issue_json(5, "open");
        ordinary["labels"] = json!([{"name":"bug"}]);
        ordinary
    })
    .await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/issues/4",
        200,
        issue_json(4, "closed"),
    )
    .await;
    let mut waiting = issue_json(2, "open");
    waiting["labels"] = json!([{"name": "needs-human"}]);
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/issues/2",
        200,
        waiting,
    )
    .await;
    // Issue 8 has no worktree here (`ours` false), so it must not even be looked up; nor issue 3,
    // whose pull request is not on a dispatcher branch.
    let got = recover_pulls(&adapter(&server), &repo(), "gitoodo", &|n| n != 8)
        .await
        .unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].pull, got[0].work), (6, WorkItem::Issue(5)));
    assert_eq!(got[0].branch, "gitoodo/5-issue-5");
    let looked_up: Vec<String> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| r.url.path().to_owned())
        .filter(|p| p.contains("/issues/"))
        .collect();
    assert!(!looked_up.iter().any(|p| p.ends_with("/issues/3")));
}

#[test]
fn only_the_dispatchers_own_branch_of_an_issue_counts() {
    use gitoodo_core::orchestration::dispatch::merge::dispatcher_branch;
    assert!(dispatcher_branch("gitoodo/628-search", "gitoodo", 628));
    assert!(dispatcher_branch("gitoodo/628", "gitoodo/", 628));
    assert!(!dispatcher_branch("feat/628-search", "gitoodo", 628));
    assert!(!dispatcher_branch("gitoodo/6280-other", "gitoodo", 628));
    assert!(!dispatcher_branch("", "gitoodo", 628));
}

#[tokio::test]
async fn a_refused_auto_merge_falls_back_to_the_pinned_merge_once_required_checks_pass() {
    let server = MockServer::start().await;
    repo_and_pull_on(&server, false, "success", "b1", REQUIRES_CI).await;
    auto_merge(&server, "squash", 405, 1).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/pulls/6/merge"))
        .and(body_json(json!({
            "Do": "squash", "head_commit_id": "abc", "delete_branch_after_merge": true
        })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    closes_issue(&server, 1).await;
    let got = merge_when_ready(
        &adapter(&server),
        &repo(),
        6,
        WorkItem::Issue(5),
        MergeMethod::Squash,
    )
    .await
    .unwrap();
    assert!(matches!(got, MergeOutcome::Merged { .. }));
}

/// A Forgejo repo whose `dev` is covered only by the glob rule `{main,dev}` requiring `ci/*`: the
/// rule is expanded, so the forge's own auto-merge is used and a failing `ci/test` fails the gate.
#[tokio::test]
async fn a_glob_protection_rule_is_expanded() {
    for (status, want_auto) in [("pending", true), ("failure", false)] {
        let server = MockServer::start().await;
        repo_and_pull_on(
            &server,
            false,
            "success",
            "b1",
            (
                200,
                r#"[{"rule_name":"release/*","enable_status_check":true,"status_check_contexts":["x"]},
                    {"rule_name":"{main,dev}","enable_status_check":true,"status_check_contexts":["ci/*"]}]"#,
            ),
        )
        .await;
        // The head reports `ci/test` with `status` instead of the default `ci` (mounted first wins).
        Mock::given(method("GET"))
            .and(path("/api/v1/repos/acme/app/commits/abc/status"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "state": status, "total_count": 1,
                "statuses": [{"context": "ci/test", "status": status}]
            })))
            .with_priority(1)
            .mount(&server)
            .await;
        auto_merge(&server, "squash", 200, u64::from(want_auto)).await;
        closes_issue(&server, 0).await;
        let got = merge_when_ready(
            &adapter(&server),
            &repo(),
            6,
            WorkItem::Issue(5),
            MergeMethod::Squash,
        )
        .await
        .unwrap();
        let want = if want_auto {
            MergeOutcome::AutoMergeEnabled {
                method: MergeMethod::Squash,
            }
        } else {
            MergeOutcome::ChecksFailed
        };
        assert_eq!(got, want, "{status}");
    }
}

/// No protection rule and no check on the head: CI may not have started yet, so the gate waits
/// for the grace period; a repo that truly has no CI merges once it is over.
#[tokio::test]
async fn a_head_without_any_check_merges_only_after_the_grace_period() {
    let server = MockServer::start().await;
    repo_and_pull_on(&server, false, "success", "b1", (200, "[]")).await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/commits/abc/status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "state": "pending", "total_count": 0, "statuses": []
        })))
        .with_priority(1)
        .mount(&server)
        .await;
    auto_merge(&server, "squash", 200, 0).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/pulls/6/merge"))
        .and(body_json(json!({
            "Do": "squash", "head_commit_id": "abc", "delete_branch_after_merge": true
        })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    closes_issue(&server, 1).await;
    let forge = adapter(&server);
    let mut style = resolve_style(&forge, &repo(), MergeMethod::Squash, false)
        .await
        .unwrap();
    style.ci_grace = Duration::from_secs(120);
    let mut clock = HeadClock::default();
    // Just pushed: waits.
    let got = merge_with_style(&forge, &repo(), 6, WorkItem::Issue(5), &style, &mut clock)
        .await
        .unwrap();
    assert_eq!(got, MergeOutcome::Waiting);
    // The same head, seen long enough ago: no CI showed up, so it merges.
    let mut clock = HeadClock::seen("abc", Instant::now() - Duration::from_secs(121));
    let got = merge_with_style(&forge, &repo(), 6, WorkItem::Issue(5), &style, &mut clock)
        .await
        .unwrap();
    assert!(matches!(got, MergeOutcome::Merged { .. }));
}

/// Without protection, a failing or running check that nobody requires still blocks the merge.
#[tokio::test]
async fn unprotected_repo_with_red_or_running_ci_does_not_merge() {
    for (status, want) in [
        ("pending", MergeOutcome::Waiting),
        ("failure", MergeOutcome::ChecksFailed),
        ("error", MergeOutcome::ChecksFailed),
    ] {
        let server = MockServer::start().await;
        repo_and_pull_on(&server, false, status, "b1", (200, "[]")).await;
        auto_merge(&server, "squash", 200, 0).await;
        closes_issue(&server, 0).await;
        let forge = adapter(&server);
        let mut style = resolve_style(&forge, &repo(), MergeMethod::Squash, false)
            .await
            .unwrap();
        style.ci_grace = Duration::ZERO;
        let got = merge_with_style(
            &forge,
            &repo(),
            6,
            WorkItem::Issue(5),
            &style,
            &mut HeadClock::default(),
        )
        .await
        .unwrap();
        assert_eq!(got, want, "{status}");
    }
}

/// #1702: after #6 finished issue 5, the older pull requests for issue 5 are closed with a note;
/// the merged one, one for another issue and one that also carries a still open issue stay.
#[tokio::test]
async fn a_merge_closes_older_pulls_for_the_same_issue() {
    let server = MockServer::start().await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/pulls",
        200,
        json!([
            {"number": 6, "title": "new", "body": "Closes #5", "html_url": "http://internal/p/6",
             "mergeable": true, "head": {"sha": "h1", "ref": "gitoodo/5-new"}},
            {"number": 2, "title": "old", "body": "Closes #5", "html_url": "http://internal/p/2",
             "mergeable": false, "head": {"sha": "h2", "ref": "feat/5-old"}},
            {"number": 3, "title": "both", "body": "Closes #5\nCloses #9", "html_url": "http://internal/p/3",
             "mergeable": false, "head": {"sha": "h3", "ref": "feat/5-9"}},
            {"number": 4, "title": "other", "body": "Closes #7", "html_url": "http://internal/p/4",
             "mergeable": true, "head": {"sha": "h4", "ref": "feat/7"}}
        ]),
    )
    .await;
    for sha in ["h1", "h2", "h3", "h4"] {
        ok(
            &server,
            "GET",
            &format!("/api/v1/repos/acme/app/commits/{sha}/status"),
            200,
            json!({"state": "success", "total_count": 1, "statuses": []}),
        )
        .await;
    }
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/issues/9",
        200,
        issue_json(9, "open"),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/issues/2/comments"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "id": 1, "body": "x", "user": {"login": "bot"},
            "created_at": "2026-11-09T10:00:00Z", "updated_at": "2026-11-09T10:00:00Z"
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/issues/2"))
        .and(body_json(json!({"state": "closed"})))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/issues/5",
        200,
        issue_json(5, "closed"),
    )
    .await;
    // #1890: the note is in the language on the forge for issue 5, read from its title and body.
    let german = |text: &str| {
        if text.starts_with("issue 5\n") {
            gitoodo_core::forge_language::Locale::De
        } else {
            gitoodo_core::forge_language::Locale::En
        }
    };
    let closed = close_superseded(&adapter(&server), &repo(), 5, 6, &german)
        .await
        .unwrap();
    assert_eq!(closed, vec![2]);
    let note = server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .find(|r| r.method.as_str() == "POST")
        .map(|r| String::from_utf8_lossy(&r.body).into_owned())
        .unwrap();
    // German (#1890); the full text is checked in `note_texts.rs`.
    assert!(
        note.contains("**Überholt.** #5 ") && note.contains("#6"),
        "{note}"
    );
    let writes: Vec<String> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.method.as_str() != "GET")
        .map(|r| r.url.path().to_owned())
        .collect();
    assert!(writes.iter().all(|p| p.contains("/issues/2")), "{writes:?}");
}

/// The description of whispaste PR #2129 (#1880): a worker found its issue delivered already and
/// opened a pull request with one empty commit to close it.
const EMPTY_PULL_BODY: &str = "Closes #56 after the maintainer's decision (question `scope-56`, answer 1a).\n\n- Stage D target confirmation is already on `dev`.\n\nThis PR contains no code change, only an empty commit that records the decision.\n\nCloses #56";

/// #1880, the whispaste PR #2129 shape: a green, mergeable pull request whose only commit is
/// empty (0 files, 0 additions). Forgejo's squash of it fails with 500, so it is never merged:
/// the pull request and its issue are closed, the issue with the description as the summary.
#[tokio::test]
async fn an_empty_pull_request_is_closed_with_its_issue_never_merged() {
    use gitoodo_core::forge_language::Locale;
    use gitoodo_core::orchestration::dispatch::merge::close_empty;
    use wiremock::matchers::body_string_contains;
    let server = MockServer::start().await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/pulls/6",
        200,
        json!({"head": {"sha": "8f2b9ca"}, "base": {"ref": "dev"}, "merge_base": "b1",
               "mergeable": true, "changed_files": 0, "additions": 0, "deletions": 0}),
    )
    .await;
    repo_and_pull(&server, false, "success").await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/pulls/6/merge"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({"message": "squash"})))
        .expect(0)
        .mount(&server)
        .await;
    let forge = adapter(&server);
    let style = resolve_style(&forge, &repo(), MergeMethod::Squash, false)
        .await
        .unwrap();
    let got = merge_with_style(
        &forge,
        &repo(),
        6,
        WorkItem::Issue(5),
        &style,
        &mut HeadClock::default(),
    )
    .await
    .unwrap();
    assert_eq!(got, MergeOutcome::Empty);

    let mut pull = issue_json(6, "open");
    pull["body"] = json!(EMPTY_PULL_BODY);
    ok(&server, "GET", "/api/v1/repos/acme/app/issues/6", 200, pull).await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/issues/5",
        200,
        issue_json(5, "open"),
    )
    .await;
    let comment = json!({"id": 1, "body": "x", "user": {"login": "bot"},
                         "created_at": "2026-11-23T10:00:00Z", "updated_at": "2026-11-23T10:00:00Z"});
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/issues/6/comments"))
        .and(body_string_contains("Nichts zu mergen"))
        .respond_with(ResponseTemplate::new(201).set_body_json(comment.clone()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/issues/5/comments"))
        .and(body_string_contains(
            "Der Worker hat für dieses Issue nichts",
        ))
        .and(body_string_contains("only an empty commit"))
        .and(body_string_contains("<!-- gitoodo:auto -->\"}"))
        .respond_with(ResponseTemplate::new(201).set_body_json(comment))
        .expect(1)
        .mount(&server)
        .await;
    for n in [5, 6] {
        Mock::given(method("PATCH"))
            .and(path(format!("/api/v1/repos/acme/app/issues/{n}")))
            .and(body_json(json!({"state": "closed"})))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
            .expect(1)
            .mount(&server)
            .await;
    }
    // #1889: both notes are written in the issue's forge language, read from its title and body.
    let locale = |text: &str| {
        if text.starts_with("issue 5") {
            Locale::De
        } else {
            Locale::En
        }
    };
    close_empty(&forge, &repo(), 6, WorkItem::Issue(5), &locale)
        .await
        .unwrap();
}

/// #1880: a pull request with changes, or one whose size the forge does not report, merges as
/// before.
#[tokio::test]
async fn a_pull_request_with_changes_or_without_a_size_merges() {
    for size in [
        json!({"changed_files": 2, "additions": 5, "deletions": 1}),
        json!({}),
    ] {
        let server = MockServer::start().await;
        let mut pull = json!({"head": {"sha": "abc"}, "base": {"ref": "dev"}, "merge_base": "b1"});
        for (k, v) in size.as_object().unwrap() {
            pull[k] = v.clone();
        }
        ok(&server, "GET", "/api/v1/repos/acme/app/pulls/6", 200, pull).await;
        repo_and_pull(&server, false, "success").await;
        Mock::given(method("POST"))
            .and(path("/api/v1/repos/acme/app/pulls/6/merge"))
            .and(body_json(json!({
                "Do": "squash", "head_commit_id": "abc", "delete_branch_after_merge": true
            })))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
        closes_issue(&server, 1).await;
        let forge = adapter(&server);
        let style = resolve_style(&forge, &repo(), MergeMethod::Squash, false)
            .await
            .unwrap();
        let mut clock = HeadClock::seen("abc", Instant::now() - Duration::from_secs(3600));
        let got = merge_with_style(&forge, &repo(), 6, WorkItem::Issue(5), &style, &mut clock)
            .await
            .unwrap();
        assert!(
            matches!(got, MergeOutcome::Merged { .. }),
            "{size}: {got:?}"
        );
    }
}

/// A rule for `dev` that requires `ci` and the NAS gate (#2064).
const REQUIRES_GATE: (u16, &str) = (
    200,
    r#"[{"rule_name":"dev","enable_status_check":true,"status_check_contexts":["ci","gate/nas"]}]"#,
);

/// The head reports `statuses` (context, status) and nothing merges or closes.
async fn head_reports(server: &MockServer, statuses: &[(&str, &str)]) {
    let list: Vec<Value> = statuses
        .iter()
        .map(|(context, status)| json!({"context": context, "status": status}))
        .collect();
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/commits/abc/status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "state": "success", "total_count": list.len(), "statuses": list
        })))
        .with_priority(1)
        .mount(server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/pulls/6/merge"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(server)
        .await;
    closes_issue(server, 0).await;
}

/// The merge outcome for a head first seen `age` ago (squash, no forge auto-merge).
async fn outcome_after(server: &MockServer, age: Duration) -> MergeOutcome {
    let forge = adapter(server);
    let mut style = resolve_style(&forge, &repo(), MergeMethod::Squash, false)
        .await
        .unwrap();
    style.auto_merge = false;
    let mut clock = HeadClock::seen("abc", Instant::now() - age);
    merge_with_style(&forge, &repo(), 6, WorkItem::Issue(5), &style, &mut clock)
        .await
        .unwrap()
}

/// #2064: a required check that never reported for the head while nothing else runs stops the
/// wait once the head is older than the limit, naming the check; before that, or while any check
/// still runs, or while the required check itself is pending, the gate waits as before. A branch
/// behind its base says so, so the dispatcher updates it (a new push runs CI again).
#[tokio::test]
async fn a_required_check_that_never_reports_stops_the_wait_after_the_limit() {
    let past = CHECKS_MISSING_AFTER + Duration::from_secs(60);
    let missing = MergeOutcome::ChecksMissing {
        names: vec!["gate/nas".into()],
        behind: false,
    };
    // Only `ci` reported (green); `gate/nas` never did.
    for (base_head, age, want) in [
        ("b1", past, missing.clone()),
        ("b1", Duration::from_secs(60), MergeOutcome::Waiting),
        (
            "b2",
            past,
            MergeOutcome::ChecksMissing {
                names: vec!["gate/nas".into()],
                behind: true,
            },
        ),
    ] {
        let server = MockServer::start().await;
        repo_and_pull_on(&server, false, "success", base_head, REQUIRES_GATE).await;
        head_reports(&server, &[("ci", "success")]).await;
        assert_eq!(
            outcome_after(&server, age).await,
            want,
            "{base_head} {age:?}"
        );
    }
    // A check is still running beside the missing one: it may still report.
    let server = MockServer::start().await;
    repo_and_pull_on(&server, false, "success", "b1", REQUIRES_GATE).await;
    head_reports(
        &server,
        &[("ci", "success"), ("gate / nas (pull_request)", "pending")],
    )
    .await;
    assert_eq!(outcome_after(&server, past).await, MergeOutcome::Waiting);
    // The required check reported and runs: that is waiting, not missing.
    let server = MockServer::start().await;
    repo_and_pull_on(&server, false, "success", "b1", REQUIRES_GATE).await;
    head_reports(&server, &[("ci", "success"), ("gate/nas", "pending")]).await;
    assert_eq!(outcome_after(&server, past).await, MergeOutcome::Waiting);
}

/// #2134: Gitoodo's own review check does not gate the merge unless the forge requires it (the
/// dispatcher decides on it itself); with "must pass" only the head the review passed merges, and
/// never through the forge's auto-merge.
#[tokio::test]
async fn the_own_review_check_gates_only_through_the_dispatcher() {
    let server = MockServer::start().await;
    repo_and_pull_on(&server, false, "success", "b1", (200, "[]")).await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/commits/abc/status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "state": "failure", "total_count": 2, "statuses": [
                {"context": "ci", "status": "success"},
                {"context": "gitoodo/review", "status": "failure"}
            ]
        })))
        .with_priority(1)
        .mount(&server)
        .await;
    auto_merge(&server, "squash", 200, 0).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/pulls/6/merge"))
        .and(body_json(json!({
            "Do": "squash", "head_commit_id": "abc", "delete_branch_after_merge": true
        })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    closes_issue(&server, 1).await;
    let forge = adapter(&server);
    let mut style = resolve_style(&forge, &repo(), MergeMethod::Squash, false)
        .await
        .unwrap();
    style.ci_grace = Duration::ZERO;
    // Without the exclusion the red review check counts as red CI.
    let got = merge_with_style(
        &forge,
        &repo(),
        6,
        WorkItem::Issue(5),
        &style,
        &mut HeadClock::default(),
    )
    .await
    .unwrap();
    assert_eq!(got, MergeOutcome::ChecksFailed);
    style.own_checks = vec!["gitoodo/review".to_owned()];
    // Must pass, but another head passed: wait.
    style.reviewed_head = Some("older".to_owned());
    let got = merge_with_style(
        &forge,
        &repo(),
        6,
        WorkItem::Issue(5),
        &style,
        &mut HeadClock::default(),
    )
    .await
    .unwrap();
    assert_eq!(got, MergeOutcome::Waiting);
    // The reviewed head merges, by the dispatcher itself.
    style.reviewed_head = Some("abc".to_owned());
    let got = merge_with_style(
        &forge,
        &repo(),
        6,
        WorkItem::Issue(5),
        &style,
        &mut HeadClock::default(),
    )
    .await
    .unwrap();
    assert!(matches!(got, MergeOutcome::Merged { .. }), "{got:?}");
}

/// #2135: When an enforced approval policy pins `approved_head`, any other head waits and the
/// forge's auto-merge is skipped so a later push cannot merge unapproved.
#[tokio::test]
async fn approved_head_pins_merge_and_skips_auto_merge() {
    let server = MockServer::start().await;
    repo_and_pull_on(&server, false, "success", "b1", (200, "[]")).await;
    auto_merge(&server, "squash", 200, 0).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/pulls/6/merge"))
        .and(body_json(json!({
            "Do": "squash", "head_commit_id": "abc", "delete_branch_after_merge": true
        })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    closes_issue(&server, 1).await;
    let forge = adapter(&server);
    let mut style = resolve_style(&forge, &repo(), MergeMethod::Squash, false)
        .await
        .unwrap();
    style.ci_grace = Duration::ZERO;
    style.own_checks = vec!["gitoodo/approvals".to_owned()];
    style.approved_head = Some("older".to_owned());
    let got = merge_with_style(
        &forge,
        &repo(),
        6,
        WorkItem::Issue(5),
        &style,
        &mut HeadClock::default(),
    )
    .await
    .unwrap();
    assert_eq!(got, MergeOutcome::Waiting);
    style.approved_head = Some("abc".to_owned());
    let got = merge_with_style(
        &forge,
        &repo(),
        6,
        WorkItem::Issue(5),
        &style,
        &mut HeadClock::default(),
    )
    .await
    .unwrap();
    assert!(matches!(got, MergeOutcome::Merged { .. }), "{got:?}");
}

#[tokio::test]
async fn rejected_auto_merge_refreshes_options_while_checks_are_pending() {
    use gitoodo_core::orchestration::dispatch::merge::resolve_style_cached;
    let server = MockServer::start().await;
    repo_and_pull_on(&server, false, "pending", "b1", REQUIRES_CI).await;
    auto_merge(&server, "squash", 405, 1).await;
    let forge = adapter(&server);
    let mut repo = repo();
    repo.html_url = format!("{}/acme/app", server.uri());
    let style = resolve_style_cached("a", &forge, &repo, MergeMethod::Squash, false)
        .await
        .unwrap();
    let result = merge_with_style(
        &forge,
        &repo,
        6,
        WorkItem::Issue(5),
        &style,
        &mut HeadClock::default(),
    )
    .await
    .unwrap();
    assert_eq!(result, MergeOutcome::Waiting);
    resolve_style_cached("a", &forge, &repo, MergeMethod::Squash, false)
        .await
        .unwrap();
    let requests = server.received_requests().await.unwrap();
    assert_eq!(
        requests
            .iter()
            .filter(|r| r.url.path() == "/api/v1/repos/acme/app")
            .count(),
        2
    );
}

#[tokio::test]
async fn pull_work_item_merges_and_watches_without_closing_an_issue() {
    let server = MockServer::start().await;
    repo_and_pull_on(&server, false, "success", "b1", (200, "[]")).await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/pulls/6/merge"))
        .and(body_json(json!({
            "Do": "squash", "head_commit_id": "abc", "delete_branch_after_merge": true
        })))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    // Must not call PATCH on any issue: this work item is a pull request (!6), not an issue.
    closes_issue(&server, 0).await;
    let forge = adapter(&server);
    let mut style = resolve_style(&forge, &repo(), MergeMethod::Squash, false)
        .await
        .unwrap();
    style.ci_grace = Duration::ZERO;
    let got = merge_with_style(
        &forge,
        &repo(),
        6,
        WorkItem::Pull(6),
        &style,
        &mut HeadClock::default(),
    )
    .await
    .unwrap();
    assert!(matches!(got, MergeOutcome::Merged { .. }), "{got:?}");

    let watch_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/pulls/6"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "number": 6,
            "state": "closed",
            "merged": true
        })))
        .mount(&watch_server)
        .await;
    let watched = watch_pull(&adapter(&watch_server), &repo(), 6, WorkItem::Pull(6))
        .await
        .unwrap();
    assert_eq!(
        watched,
        Watched::Merged {
            closed_issue: false
        }
    );

    // An empty pull-request work item closes only the pull request, never an issue with the same number.
    let empty_server = MockServer::start().await;
    // Forgejo serves pull-request reads and closes through its shared issues endpoint.
    Mock::given(method("GET"))
        .and(path("/api/v1/repos/acme/app/issues/6"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "number": 6,
            "pull_request": {},
            "title": "PR 6",
            "body": "",
            "state": "open",
            "labels": [],
            "assignees": [],
            "user": {"login": "u"},
            "updated_at": "2026-01-01T00:00:00Z",
            "html_url": "https://example/pulls/6"
        })))
        .expect(1)
        .mount(&empty_server)
        .await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/issues/6"))
        .and(body_json(json!({"state": "closed"})))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
        .expect(1)
        .mount(&empty_server)
        .await;
    closes_issue(&empty_server, 0).await;
    gitoodo_core::orchestration::dispatch::merge::close_empty(
        &adapter(&empty_server),
        &repo(),
        6,
        WorkItem::Pull(6),
        &|_| gitoodo_core::forge_language::Locale::En,
    )
    .await
    .unwrap();
}

/// #2377: a handed-over person's PR with `MergeBy::Person` (`prepare_only = true`) runs every
/// check and conflict gate, never enables auto-merge, and returns `MergeOutcome::Ready` without
/// calling `merge_pull`.
#[tokio::test]
async fn prepare_only_returns_ready_without_merging_or_enabling_auto_merge() {
    let server = MockServer::start().await;
    repo_and_pull(&server, false, "success").await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/pulls",
        200,
        json!([{
            "number": 6,
            "title": "Person PR",
            "state": "open",
            "mergeable": true,
            "head": {"ref": "alice/feature", "sha": "abc"},
            "base": {"ref": "dev", "sha": "b1"},
            "html_url": "https://example/pulls/6"
        }]),
    )
    .await;
    // Neither merge nor auto-merge may be called.
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/pulls/6/merge"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;
    let forge = adapter(&server);
    let mut style = resolve_style(&forge, &repo(), MergeMethod::Squash, false)
        .await
        .unwrap();
    style.ci_grace = Duration::ZERO;
    style.auto_merge = true;
    style.prepare_only = true;

    let got = merge_with_style(
        &forge,
        &repo(),
        6,
        WorkItem::Pull(6),
        &style,
        &mut HeadClock::default(),
    )
    .await
    .unwrap();
    assert_eq!(got, MergeOutcome::Ready);
}

/// #2377: `prepare_only = true` still surfaces failed checks and merge conflicts so the worker-PR
/// pipeline fixes them even when the person chose to merge themselves.
#[tokio::test]
async fn prepare_only_still_surfaces_conflicts_and_failed_checks() {
    let failed_server = MockServer::start().await;
    repo_and_pull(&failed_server, false, "failure").await;
    let forge = adapter(&failed_server);
    let mut style = resolve_style(&forge, &repo(), MergeMethod::Squash, false)
        .await
        .unwrap();
    style.ci_grace = Duration::ZERO;
    style.prepare_only = true;
    let got = merge_with_style(
        &forge,
        &repo(),
        6,
        WorkItem::Pull(6),
        &style,
        &mut HeadClock::default(),
    )
    .await
    .unwrap();
    assert_eq!(got, MergeOutcome::ChecksFailed);

    let conflict_server = MockServer::start().await;
    repo_and_pull(&conflict_server, false, "success").await;
    ok(
        &conflict_server,
        "GET",
        "/api/v1/repos/acme/app/pulls",
        200,
        json!([{
            "number": 6,
            "title": "Person PR",
            "state": "open",
            "mergeable": false,
            "head": {"ref": "alice/feature", "sha": "abc"},
            "base": {"ref": "dev", "sha": "b1"},
            "html_url": "https://example/pulls/6"
        }]),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/pulls/6/merge"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&conflict_server)
        .await;
    let forge = adapter(&conflict_server);
    let mut style = resolve_style(&forge, &repo(), MergeMethod::Squash, false)
        .await
        .unwrap();
    style.ci_grace = Duration::ZERO;
    style.prepare_only = true;
    let got = merge_with_style(
        &forge,
        &repo(),
        6,
        WorkItem::Pull(6),
        &style,
        &mut HeadClock::default(),
    )
    .await
    .unwrap();
    assert!(matches!(got, MergeOutcome::Behind { .. }), "{got:?}");
}

#[tokio::test]
async fn close_errors_other_than_a_dependency_refusal_reach_the_caller() {
    let server = MockServer::start().await;
    pull_json(&server, "closed", true).await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/issues/5",
        200,
        issue_json(5, "open"),
    )
    .await;
    ok(
        &server,
        "PATCH",
        "/api/v1/repos/acme/app/issues/5",
        401,
        json!({}),
    )
    .await;
    assert!(matches!(
        watch_pull(&adapter(&server), &repo(), 6, WorkItem::Issue(5)).await,
        Err(ForgeError::Unauthorized)
    ));

    let server = MockServer::start().await;
    repo_and_pull(&server, true, "success").await;
    ok(
        &server,
        "POST",
        "/api/v1/repos/acme/app/pulls/6/merge",
        200,
        json!({}),
    )
    .await;
    ok(
        &server,
        "PATCH",
        "/api/v1/repos/acme/app/issues/5",
        401,
        json!({}),
    )
    .await;
    assert!(matches!(
        merge_when_ready(
            &adapter(&server),
            &repo(),
            6,
            WorkItem::Issue(5),
            MergeMethod::Squash
        )
        .await,
        Err(
            gitoodo_core::orchestration::dispatch::merge::MergeError::Forge(
                ForgeError::Unauthorized
            )
        )
    ));
}

#[tokio::test]
async fn a_missing_own_check_still_blocks_when_the_forge_requires_it() {
    let server = MockServer::start().await;
    repo_and_pull_on(&server, false, "success", "b1", REQUIRES_GATE).await;
    head_reports(&server, &[("ci", "success")]).await;
    let forge = adapter(&server);
    let mut style = resolve_style(&forge, &repo(), MergeMethod::Squash, false)
        .await
        .unwrap();
    style.own_checks = vec!["gate/nas".into()];
    style.prepare_only = true;
    let mut clock = HeadClock::seen("abc", Instant::now() - CHECKS_MISSING_AFTER);
    let got = merge_with_style(&forge, &repo(), 6, WorkItem::Issue(5), &style, &mut clock)
        .await
        .unwrap();
    assert_eq!(
        got,
        MergeOutcome::ChecksMissing {
            names: vec!["gate/nas".into()],
            behind: false
        }
    );
}

/// #2594 (hellerio#212, whispaste#1795): Gitoodo's pull request whose issue was closed without
/// it is closed with a note an hour later. A person's pull request for the same issue, one whose
/// issue was closed only just now, one whose issue is open and one whose issue cannot be read
/// all stay open.
#[tokio::test]
async fn a_pull_request_whose_issue_was_closed_without_it_is_closed() {
    use gitoodo_core::orchestration::dispatch::merge::close_orphaned;
    let server = MockServer::start().await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/pulls",
        200,
        json!([
            {"number": 2, "title": "a", "body": "Closes #5", "html_url": "http://internal/p/2",
             "mergeable": true, "head": {"sha": "h2", "ref": "gitoodo/5-reset"}},
            {"number": 3, "title": "b", "body": "Closes #7", "html_url": "http://internal/p/3",
             "mergeable": true, "head": {"sha": "h3", "ref": "gitoodo/7-new"}},
            {"number": 4, "title": "c", "body": "Closes #8", "html_url": "http://internal/p/4",
             "mergeable": true, "head": {"sha": "h4", "ref": "gitoodo/8-open"}},
            {"number": 10, "title": "d", "body": "Closes #5", "html_url": "http://internal/p/10",
             "mergeable": true, "head": {"sha": "h10", "ref": "feat/5-person"}},
            {"number": 11, "title": "e", "body": "Closes #9", "html_url": "http://internal/p/11",
             "mergeable": true, "head": {"sha": "h11", "ref": "gitoodo/9-gone"}}
        ]),
    )
    .await;
    for sha in ["h2", "h3", "h4", "h10", "h11"] {
        ok(
            &server,
            "GET",
            &format!("/api/v1/repos/acme/app/commits/{sha}/status"),
            200,
            json!({"state": "success", "total_count": 1, "statuses": []}),
        )
        .await;
    }
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/issues/5",
        200,
        issue_json(5, "closed"),
    )
    .await;
    let mut just_now = issue_json(7, "closed");
    just_now["updated_at"] = json!("2026-11-09T11:30:00Z");
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/issues/7",
        200,
        just_now,
    )
    .await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/issues/8",
        200,
        issue_json(8, "open"),
    )
    .await;
    ok(
        &server,
        "GET",
        "/api/v1/repos/acme/app/issues/9",
        404,
        json!({}),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/api/v1/repos/acme/app/issues/2/comments"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({
            "id": 1, "body": "x", "user": {"login": "bot"},
            "created_at": "2026-11-09T12:00:00Z", "updated_at": "2026-11-09T12:00:00Z"
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path("/api/v1/repos/acme/app/issues/2"))
        .and(body_json(json!({"state": "closed"})))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    let german = |_: &str| gitoodo_core::forge_language::Locale::De;
    let now = time::macros::datetime!(2026-11-09 12:00 UTC);
    let closed = close_orphaned(&adapter(&server), &repo(), "gitoodo", now, &german)
        .await
        .unwrap();
    assert_eq!(closed, vec![2]);
    let writes: Vec<String> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.method.as_str() != "GET")
        .map(|r| r.url.path().to_owned())
        .collect();
    assert!(writes.iter().all(|p| p.contains("/issues/2")), "{writes:?}");
    let note = server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .find(|r| r.method.as_str() == "POST")
        .map(|r| String::from_utf8_lossy(&r.body).into_owned())
        .unwrap();
    assert!(note.contains("**Issue geschlossen.** #5 "), "{note}");
}
