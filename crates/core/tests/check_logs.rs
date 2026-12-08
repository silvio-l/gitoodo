//! The ends of failed job logs (#1568): each adapter finds the job behind a failed check and
//! reads the end of its log through the forge API; the excerpt the worker gets is redacted and
//! fenced, and neither the token in the log nor the log's text reaches Gitoodo's own log.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::sync::atomic::AtomicU8;
use std::sync::{Arc, Mutex};

use gitoodo_core::failed_checks::{self, MAX_JOBS, Note, READ_BYTES};
use gitoodo_core::forge::ForgeAdapter;
use gitoodo_core::forge::gitea::GiteaAdapter;
use gitoodo_core::forge::github::GithubAdapter;
use gitoodo_core::forge::gitlab::GitLabAdapter;
use gitoodo_core::logging::{LineSink, LogLevel, subscriber};
use gitoodo_core::model::{FailedCheck, Repo};
use serde_json::json;
use wiremock::matchers::{header_exists, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// The forge token Gitoodo calls with.
const TOKEN: &str = "s3cr3t-forge-token-1568";
/// A token a job printed into its log.
// Built from two parts so secret scanners do not flag this fake test token.
const LEAKED: &str = concat!("ghp_", "0123456789abcdefABCDEF0123456789abcd");

fn repo(server: &MockServer, full_name: &str, forge_id: u64) -> Repo {
    Repo {
        full_name: full_name.into(),
        owner: full_name.rsplit_once('/').unwrap().0.into(),
        forge_id,
        html_url: format!("{}/{full_name}", server.uri()),
        size_kb: None,
    }
}

fn check(name: &str, url: String) -> FailedCheck {
    FailedCheck {
        name: name.into(),
        description: None,
        url: Some(url),
    }
}

async fn serve(server: &MockServer, at: &str, reply: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path(at))
        .respond_with(reply)
        .mount(server)
        .await;
}

fn text(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("content-type", "text/plain")
        .set_body_string(body)
}

fn logs_text(logs: &[gitoodo_core::forge::check_logs::JobLog]) -> Vec<(String, String)> {
    logs.iter()
        .map(|l| (l.name.clone(), String::from_utf8_lossy(&l.raw).into_owned()))
        .collect()
}

/// Forgejo/Gitea: the API job at the page's index is read when its name fits the check; a run
/// page the API does not know falls back to the page's log route; a foreign link is skipped.
#[tokio::test]
async fn gitea_reads_the_job_behind_each_failed_check() {
    let forge = MockServer::start().await;
    let base = forge.uri();
    serve(
        &forge,
        "/api/v1/repos/o/r/actions/runs/5/jobs",
        ResponseTemplate::new(200).set_body_json(json!({"jobs": [
            {"id": 12, "name": "test"}, {"id": 11, "name": "build"}
        ]})),
    )
    .await;
    serve(
        &forge,
        "/api/v1/repos/o/r/actions/jobs/12/logs",
        text("test failed\n"),
    )
    .await;
    serve(
        &forge,
        "/o/r/actions/runs/6/jobs/0/logs",
        text("lint failed\n"),
    )
    .await;
    let adapter = GiteaAdapter::new(&base, TOKEN).unwrap();
    let checks = [
        check(
            "ci / test (pull_request)",
            format!("{base}/o/r/actions/runs/5/jobs/1"),
        ),
        check(
            "ci / lint (pull_request)",
            format!("{base}/o/r/actions/runs/6/jobs/0"),
        ),
        check("external", "https://ci.example.org/b/1".into()),
    ];
    let logs = adapter
        .failed_job_logs(&repo(&forge, "o/r", 0), &checks, MAX_JOBS, READ_BYTES)
        .await
        .unwrap();
    assert_eq!(
        logs_text(&logs),
        [
            ("ci / test (pull_request)".into(), "test failed\n".into()),
            ("ci / lint (pull_request)".into(), "lint failed\n".into()),
        ]
    );
}

/// GitHub: the job id comes from the details link; the API redirects to signed storage, which
/// gets no token.
#[tokio::test]
async fn github_reads_the_job_log_from_storage_without_the_token() {
    let (forge, storage) = (MockServer::start().await, MockServer::start().await);
    let base = forge.uri();
    serve(
        &forge,
        "/api/v3/repos/o/r/actions/jobs/42/logs",
        ResponseTemplate::new(302)
            .insert_header("location", format!("{}/blob?sig=x", storage.uri()).as_str()),
    )
    .await;
    serve(&storage, "/blob", text("e2e timed out\n")).await;
    let adapter = GithubAdapter::new(&base, TOKEN).unwrap();
    let checks = [
        check("e2e", format!("{base}/o/r/actions/runs/1/job/42")),
        check("docs", format!("{base}/o/r/runs/3")),
    ];
    let logs = adapter
        .failed_job_logs(&repo(&forge, "o/r", 0), &checks, MAX_JOBS, READ_BYTES)
        .await
        .unwrap();
    assert_eq!(logs_text(&logs), [("e2e".into(), "e2e timed out\n".into())]);
    for request in storage.received_requests().await.unwrap() {
        assert!(
            !request.headers.contains_key("authorization"),
            "storage got the token"
        );
    }
}

/// GitLab: the failed pipeline gives the traces of its failed jobs, not of those allowed to fail.
#[tokio::test]
async fn gitlab_reads_the_traces_of_the_failed_jobs() {
    let forge = MockServer::start().await;
    let base = forge.uri();
    Mock::given(method("GET"))
        .and(path("/api/v4/projects/9/pipelines/7/jobs"))
        .and(query_param("scope[]", "failed"))
        .and(header_exists("private-token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"id": 1, "name": "lint", "allow_failure": true},
            {"id": 2, "name": "test", "allow_failure": false}
        ])))
        .mount(&forge)
        .await;
    serve(
        &forge,
        "/api/v4/projects/9/jobs/2/trace",
        text("1 test failed\n"),
    )
    .await;
    let adapter = GitLabAdapter::new(&base, TOKEN).unwrap();
    let checks = [check("pipeline", format!("{base}/g/r/-/pipelines/7"))];
    let logs = adapter
        .failed_job_logs(&repo(&forge, "g/r", 9), &checks, MAX_JOBS, READ_BYTES)
        .await
        .unwrap();
    assert_eq!(
        logs_text(&logs),
        [("test".into(), "1 test failed\n".into())]
    );
}

/// Gitoodo's own log lines, as the file sink would get them.
#[derive(Default)]
struct Lines(Mutex<Vec<u8>>);

impl LineSink for Lines {
    fn send(&self, line: Vec<u8>) {
        self.0.lock().unwrap().extend_from_slice(&line);
    }
}

/// Contract (#1568): a token a job printed is redacted before the worker sees the excerpt, and
/// neither it nor the log's text reaches Gitoodo's log, even at trace level.
#[tokio::test]
async fn a_token_in_a_job_log_reaches_neither_the_worker_nor_the_log() {
    let sink = Arc::new(Lines::default());
    let level = Arc::new(AtomicU8::new(LogLevel::Trace as u8));
    let _guard = tracing::subscriber::set_default(subscriber(sink.clone(), level));

    let forge = MockServer::start().await;
    let base = forge.uri();
    serve(
        &forge,
        "/api/v3/repos/o/r/actions/jobs/42/logs",
        text(&format!(
            "2026-11-23T08:01:02.0000000Z \x1b[31mremote: push with {LEAKED}\x1b[0m\n\
             GITHUB_TOKEN={LEAKED}\nunique-failure-marker\n"
        )),
    )
    .await;
    serve(
        &forge,
        "/api/v3/repos/o/r/actions/jobs/43/logs",
        ResponseTemplate::new(404),
    )
    .await;
    let adapter = GithubAdapter::new(&base, TOKEN).unwrap();
    let checks = [
        check("test", format!("{base}/o/r/actions/runs/1/job/42")),
        check("gone", format!("{base}/o/r/actions/runs/1/job/43")),
    ];
    let raw = adapter
        .failed_job_logs(&repo(&forge, "o/r", 0), &checks, MAX_JOBS, READ_BYTES)
        .await
        .unwrap();
    let note = Note {
        pull: 3,
        checks: checks.to_vec(),
        at: 1,
        logs: failed_checks::excerpts(&raw),
    };
    let context = failed_checks::for_worker(&note).to_string();
    let brief = failed_checks::brief_section(&note);
    assert!(context.contains("unique-failure-marker"), "{context}");
    assert!(context.contains("GITHUB_TOKEN=[redacted]"), "{context}");
    for shown in [&context, &brief] {
        assert!(!shown.contains(LEAKED) && !shown.contains(TOKEN), "{shown}");
    }
    let logged = String::from_utf8(sink.0.lock().unwrap().clone()).unwrap();
    assert!(
        logged.contains("check log unread"),
        "the 404 is logged: {logged}"
    );
    for secret in [LEAKED, TOKEN, "unique-failure-marker"] {
        assert!(!logged.contains(secret), "{secret} logged: {logged}");
    }
}
