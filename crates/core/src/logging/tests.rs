use super::*;
use std::sync::Mutex;

use serde_json::Value;

#[derive(Default)]
struct MemorySink(Mutex<Vec<String>>);

impl LineSink for MemorySink {
    fn send(&self, line: Vec<u8>) {
        self.0
            .lock()
            .unwrap()
            .push(String::from_utf8(line).unwrap());
    }
}

/// Runs `f` with a scoped subscriber and returns the raw lines.
fn capture(level: LogLevel, f: impl FnOnce()) -> Vec<String> {
    let sink = Arc::new(MemorySink::default());
    let level = Arc::new(AtomicU8::new(level as u8));
    tracing::subscriber::with_default(subscriber(sink.clone(), level), f);
    sink.0.lock().unwrap().clone()
}

fn parse(lines: &[String]) -> Vec<Value> {
    lines
        .iter()
        .map(|l| {
            assert!(l.ends_with('\n') && l.matches('\n').count() == 1, "{l:?}");
            serde_json::from_str(l).unwrap()
        })
        .collect()
}

#[test]
fn every_line_has_the_fixed_schema() {
    let lines = parse(&capture(LogLevel::Info, || {
        tracing::info!(
            event = "token_check",
            status = 401u16,
            ok = false,
            "rejected"
        );
        tracing::info!("no event field");
    }));
    assert_eq!(lines.len(), 2);
    let keys: Vec<&str> = lines[0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let mut expected = [
        "v",
        "ts",
        "seq",
        "level",
        "proc",
        "pid",
        "audit",
        "cid",
        "run_id",
        "issue",
        "span",
        "component",
        "ctx",
        "event",
        "msg",
    ];
    expected.sort_unstable();
    assert_eq!(keys, expected);
    // Raw key order is fixed too: version and time first.
    assert!(
        capture(LogLevel::Info, || tracing::info!(event = "x"))[0].starts_with("{\"v\":2,\"ts\":")
    );
    assert_eq!(lines[0]["v"], SCHEMA_VERSION);
    assert_eq!(lines[0]["proc"], "app");
    assert_eq!(lines[0]["pid"], std::process::id());
    assert_eq!(lines[0]["seq"], 1);
    assert_eq!(lines[1]["seq"], 2);
    assert_eq!(lines[0]["run_id"], Value::Null);
    assert_eq!(lines[0]["level"], "info");
    assert_eq!(lines[0]["component"], "logging");
    assert_eq!(lines[0]["event"], "token_check");
    assert_eq!(lines[0]["msg"], "rejected");
    assert_eq!(
        lines[0]["ctx"],
        serde_json::json!({"status": 401, "ok": false})
    );
    assert_eq!(lines[0]["cid"], Value::Null);
    assert_eq!(lines[0]["audit"], false);
    assert!(
        time::OffsetDateTime::parse(
            lines[0]["ts"].as_str().unwrap(),
            &time::format_description::well_known::Rfc3339
        )
        .is_ok()
    );
    assert_eq!(lines[1]["event"], "log");
}

/// Runs `f` with a service subscriber (`proc` = `dispatcher`) and returns the parsed lines.
fn capture_service(f: impl FnOnce()) -> Vec<Value> {
    let sink = Arc::new(MemorySink::default());
    let level = Arc::new(AtomicU8::new(LogLevel::Info as u8));
    tracing::subscriber::with_default(subscriber_for("dispatcher", false, sink.clone(), level), f);
    let lines = sink.0.lock().unwrap().clone();
    parse(&lines)
}

#[test]
fn service_lines_carry_process_and_lifted_fields() {
    let lines = capture_service(|| {
        tracing::info!(
            event = "dispatch.host_wait",
            issue = "acc-1/o/r#62",
            host = "ubu",
            reason = "host_offline",
            run_id = "r-1",
            span = "host_wait",
            waited_ms = 1200u64,
            "waiting for a host"
        );
    });
    let line = &lines[0];
    assert_eq!(line["proc"], "dispatcher");
    assert_eq!(line["event"], "dispatch.host_wait");
    assert_eq!(line["issue"], "acc-1/o/r#62");
    assert_eq!(line["run_id"], "r-1");
    assert_eq!(line["span"], "host_wait");
    assert_eq!(
        line["ctx"],
        serde_json::json!({"host": "ubu", "reason": "host_offline", "waited_ms": 1200})
    );
}

/// Raw git, forge and agent error texts reach a service event as `error` fields or messages;
/// none of the secrets in them may reach the line.
#[test]
fn service_events_never_carry_secrets() {
    let forgejo = "0123456789abcdef0123456789abcdef01234567";
    // Split, so secret scanners do not flag the fake token.
    let github = concat!("ghs", "_16C7e42F292c6912E7710c838347Ae178B4a");
    let push = format!(
        "remote: Permission denied\nfatal: unable to access 'https://x-access-token:{github}@github.com/o/r.git/': 403"
    );
    let forge =
        format!("401 Unauthorized: GET https://git.example.org/api/v1/user?token={forgejo}");
    let agent = concat!(
        "claude: invalid key sk",
        "-ant-oat01-AbCdEf0123456789_xyzXYZ-abcdefghijklmnop"
    );
    let lines = capture_service(|| {
        tracing::warn!(event = "dispatch.push_failed", issue = "a/o/r#1", error = %push, "push failed");
        tracing::warn!(event = "dispatch.merge_failed", "merge: {forge}");
        tracing::error!(event = "dispatch.worker_exit", error = agent);
        tracing::info!(event = "dispatch.token_check", "token check ok");
    });
    let text: String = lines.iter().map(Value::to_string).collect();
    for secret in [forgejo, github, "sk-ant-oat01"] {
        assert!(!text.contains(secret), "{text}");
    }
    assert_eq!(lines[3]["msg"], "token check ok");
    assert!(
        lines[0]["ctx"]["error"]
            .as_str()
            .unwrap()
            .contains("github.com/o/r.git")
    );
}

#[test]
fn component_field_overrides_the_module() {
    let lines = parse(&capture(LogLevel::Info, || {
        tracing::info!(event = "x", component = "keychain");
    }));
    assert_eq!(lines[0]["component"], "keychain");
}

#[test]
fn correlation_id_reaches_nested_events_only() {
    let lines = parse(&capture(LogLevel::Info, || {
        let span = correlation_span("sync");
        span.in_scope(|| {
            tracing::info!(event = "a");
            let inner = tracing::info_span!("inner");
            inner.in_scope(|| tracing::warn!(event = "b"));
        });
        tracing::info!(event = "c");
    }));
    let cid = lines[0]["cid"].as_str().unwrap();
    assert!(
        cid.starts_with("sync-") && cid.len() == "sync-".len() + 16,
        "{cid}"
    );
    assert_eq!(lines[1]["cid"], cid);
    assert_eq!(lines[2]["cid"], Value::Null);
}

#[test]
fn correlation_ids_differ_per_run() {
    assert_ne!(new_correlation_id("cmd"), new_correlation_id("cmd"));
    assert!(new_correlation_id("we\nird kind").starts_with("weirdkind-"));
}

#[test]
fn level_filter_and_audit_bypass() {
    let lines = parse(&capture(LogLevel::Error, || {
        tracing::warn!(event = "dropped");
        tracing::error!(event = "kept");
        tracing::info!(target: AUDIT_TARGET, event = "account_added");
        tracing::warn!(target: "hyper::proto", event = "dep_warn");
    }));
    let events: Vec<&str> = lines.iter().map(|l| l["event"].as_str().unwrap()).collect();
    assert_eq!(events, ["kept", "account_added"]);
    assert_eq!(lines[1]["audit"], true);
    assert_eq!(lines[1]["component"], "audit");
}

#[test]
fn dependencies_never_log_below_warn() {
    let lines = parse(&capture(LogLevel::Trace, || {
        tracing::info!(target: "hyper::proto", event = "dep_info");
        tracing::warn!(target: "hyper::proto", event = "dep_warn");
        tracing::debug!(event = "own_debug");
    }));
    let events: Vec<&str> = lines.iter().map(|l| l["event"].as_str().unwrap()).collect();
    assert_eq!(events, ["dep_warn", "own_debug"]);
}

#[test]
fn injection_cannot_forge_lines_or_fields() {
    let evil = "x\"}\n{\"level\":\"error\",\"event\":\"forged\"}\r\u{1b}[2J";
    let raw = capture(LogLevel::Info, || {
        tracing::info!(event = "input", host = evil, "{}", evil);
    });
    let lines = parse(&raw);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["event"], "input");
    let host = lines[0]["ctx"]["host"].as_str().unwrap();
    assert!(!host.contains('\n') && !host.contains('\r') && !host.contains('\u{1b}'));
    assert!(host.starts_with("x\"}\\n{"));
    assert!(!lines[0]["msg"].as_str().unwrap().contains('\n'));
}

#[test]
fn fields_are_capped_in_length_and_number() {
    let long = "a".repeat(10_000);
    let lines = parse(&capture(LogLevel::Info, || {
        tracing::info!(event = "big", value = %long);
    }));
    assert!(lines[0]["ctx"]["value"].as_str().unwrap().chars().count() < 1100);

    // tracing allows at most 32 fields per callsite, so the cap is reached exactly here.
    let lines = parse(&capture(LogLevel::Info, || {
        tracing::info!(
            event = "many",
            f01 = 1,
            f02 = 1,
            f03 = 1,
            f04 = 1,
            f05 = 1,
            f06 = 1,
            f07 = 1,
            f08 = 1,
            f09 = 1,
            f10 = 1,
            f11 = 1,
            f12 = 1,
            f13 = 1,
            f14 = 1,
            f15 = 1,
            f16 = 1,
            f17 = 1,
            f18 = 1,
            f19 = 1,
            f20 = 1,
            f21 = 1,
            f22 = 1,
            f23 = 1,
            f24 = 1,
            f25 = 1,
            f26 = 1,
            f27 = 1,
            f28 = 1,
            f29 = 1,
            f30 = 1,
            f31 = 1
        );
    }));
    assert_eq!(lines[0]["ctx"].as_object().unwrap().len(), 31);
    assert_eq!(lines[0]["ctx"].get("_dropped"), None);
}

#[derive(Debug, thiserror::Error)]
#[error("request to https://example.org failed with header Authorization: token {0}")]
struct LeakyError(String);

#[test]
fn known_token_never_reaches_the_file() {
    const SECRET: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";
    let token = crate::secrets::Token::new(SECRET);
    let dir = tempfile::tempdir().unwrap();
    let sink = FileSink::start(dir.path(), LOG_FILE_NAME, 1 << 20, 2);
    let level = Arc::new(AtomicU8::new(LogLevel::Trace as u8));
    tracing::subscriber::with_default(subscriber(Arc::new(sink.clone()), level), || {
        let _cmd = correlation_span("add_account").entered();
        tracing::debug!(
            event = "forge_request",
            method = "GET",
            host = "codeberg.org"
        );
        tracing::info!(
            event = "token_check",
            token = token.expose(),
            status = 200u16
        );
        tracing::warn!(event = "token_check", authorization = %format!("token {SECRET}"));
        tracing::error!(event = "add_account_failed", account = %format!("acc with {SECRET}"));
        let err = LeakyError(SECRET.to_owned());
        tracing::error!(
            event = "integration_error",
            error = &err as &dyn std::error::Error
        );
        tracing::error!(event = "integration_error", detail = ?err, "failed: {err}");
        tracing::debug!(event = "response", body = %format!("{{\"token\":\"{SECRET}\"}}"));
        tracing::info!(target: AUDIT_TARGET, event = "account_added", note = SECRET);
    });
    sink.flush(Duration::from_secs(5));
    let text = std::fs::read_to_string(dir.path().join(LOG_FILE_NAME)).unwrap();
    assert_eq!(text.lines().count(), 8, "{text}");
    assert!(!text.contains(SECRET), "{text}");
    assert!(!text.contains(&SECRET[..20]), "{text}");
    assert!(text.contains("[redacted]"));
    assert!(text.contains("codeberg.org"));
}

#[test]
fn host_of_strips_everything_but_host_and_port() {
    assert_eq!(
        host_of("https://user:pw@codeberg.org/a/b?token=x"),
        "codeberg.org"
    );
    assert_eq!(host_of("http://192.168.1.20:3000/"), "192.168.1.20:3000");
    assert_eq!(host_of("git.example.com/path"), "git.example.com");
    assert_eq!(host_of("::: nonsense"), "invalid");
}

#[test]
fn audit_events_are_marked_at_every_level() {
    for level in [
        LogLevel::Error,
        LogLevel::Warn,
        LogLevel::Info,
        LogLevel::Debug,
    ] {
        let lines = parse(&capture(level, || {
            tracing::info!(target: AUDIT_TARGET, event = "account_added", account_id = "a1");
            tracing::info!(event = "settings_changed");
        }));
        let audit: Vec<_> = lines.iter().filter(|l| l["audit"] == true).collect();
        assert_eq!(audit.len(), 1, "{level:?}");
        assert_eq!(audit[0]["event"], "account_added");
        if level < LogLevel::Info {
            assert_eq!(lines.len(), 1);
        }
    }
}

#[test]
fn level_resolution() {
    assert_eq!(resolve_level(None, None, false), LogLevel::Info);
    assert_eq!(resolve_level(None, None, true), LogLevel::Debug);
    assert_eq!(
        resolve_level(None, Some(LogLevel::Warn), true),
        LogLevel::Warn
    );
    assert_eq!(
        resolve_level(Some("TRACE"), Some(LogLevel::Warn), false),
        LogLevel::Trace
    );
    assert_eq!(
        resolve_level(Some("bogus"), Some(LogLevel::Error), false),
        LogLevel::Error
    );
    assert_eq!("warning".parse(), Ok(LogLevel::Warn));
}

#[test]
fn level_setting_round_trips_as_lowercase() {
    assert_eq!(
        serde_json::to_string(&LogLevel::Debug).unwrap(),
        "\"debug\""
    );
    assert_eq!(
        serde_json::from_str::<LogLevel>("\"error\"").unwrap(),
        LogLevel::Error
    );
}

mod frontend_reports {
    use super::*;
    use crate::logging::frontend::{
        Admission, FrontendReport, MAX_MESSAGE_CHARS, MAX_STACK_LINES, RATE_LIMIT, RATE_WINDOW,
        RateLimit, write_admitted,
    };
    use std::time::Instant;

    /// Shared with `tests/frontend-report.test.ts`: both sides agree on these payloads.
    const CONTRACT: &str = include_str!("../../../../tests/frontend-report.contract.json");

    fn contract(group: &str) -> serde_json::Map<String, Value> {
        let all: Value = serde_json::from_str(CONTRACT).unwrap();
        all[group].as_object().unwrap().clone()
    }

    fn report(name: &str) -> FrontendReport {
        serde_json::from_value(contract("valid")[name].clone()).unwrap()
    }

    const ADMIT: Admission = Admission {
        write: true,
        dropped_before: 0,
    };

    fn logged(report: &FrontendReport) -> Vec<Value> {
        parse(&capture(LogLevel::Info, || {
            assert!(write_admitted(report, ADMIT));
        }))
    }

    #[test]
    fn every_valid_contract_payload_is_accepted() {
        for (name, payload) in contract("valid") {
            let parsed: Result<FrontendReport, _> = serde_json::from_value(payload);
            assert!(parsed.is_ok(), "{name}: {parsed:?}");
        }
    }

    #[test]
    fn invalid_contract_payloads_are_rejected() {
        for (name, payload) in contract("invalid") {
            let parsed: Result<FrontendReport, _> = serde_json::from_value(payload);
            assert!(parsed.is_err(), "{name} must be rejected");
        }
    }

    #[test]
    fn uncaught_error_is_logged_as_frontend_error() {
        let lines = logged(&report("error"));
        assert_eq!(lines.len(), 1);
        let line = &lines[0];
        assert_eq!(line["level"], "error");
        assert_eq!(line["component"], "frontend");
        assert_eq!(line["event"], "frontend_error");
        assert_eq!(line["msg"], "TypeError: card is undefined");
        assert_eq!(line["ctx"]["kind"], "error");
        assert_eq!(line["ctx"]["source"], "tauri://localhost/assets/index.js");
        assert_eq!(line["ctx"]["line"], 12);
        assert_eq!(line["ctx"]["column"], 5);
        assert!(line["ctx"]["stack"].as_str().unwrap().contains("at render"));
    }

    #[test]
    fn rejection_is_logged_with_its_kind() {
        let lines = logged(&report("rejection"));
        assert_eq!(lines[0]["event"], "frontend_error");
        assert_eq!(lines[0]["ctx"]["kind"], "rejection");
    }

    #[test]
    fn failed_invoke_is_a_warning_with_command_and_kind() {
        let lines = logged(&report("invoke"));
        assert_eq!(lines[0]["level"], "warn");
        assert_eq!(lines[0]["event"], "invoke_failed");
        assert_eq!(lines[0]["component"], "frontend");
        assert_eq!(lines[0]["ctx"]["command"], "check_token");
        assert_eq!(lines[0]["ctx"]["error_kind"], "token_invalid");
    }

    #[test]
    fn untrusted_text_is_capped_redacted_and_reduced() {
        let mut hostile = report("invoke");
        hostile.message = format!("Bearer abcdefghijklmnop {}", "x".repeat(5000));
        hostile.command = Some("check_token\n{\"level\":\"info\"}".into());
        hostile.error_kind = Some("ÄÖÜ".into());
        let lines = logged(&hostile);
        let msg = lines[0]["msg"].as_str().unwrap();
        assert!(!msg.contains("abcdefghijklmnop"), "{msg}");
        assert!(msg.chars().count() <= MAX_MESSAGE_CHARS);
        assert_eq!(lines[0]["ctx"]["command"], "check_tokenlevelinfo");
        assert!(lines[0]["ctx"].get("error_kind").is_none());

        let mut source = report("error");
        source.source = Some("tauri://localhost/a.js?token=abc#frag".into());
        source.stack = Some("line\n".repeat(100));
        let lines = logged(&source);
        assert_eq!(lines[0]["ctx"]["source"], "tauri://localhost/a.js");
        assert_eq!(
            lines[0]["ctx"]["stack"]
                .as_str()
                .unwrap()
                .matches("line")
                .count(),
            MAX_STACK_LINES
        );
    }

    #[test]
    fn rate_limit_drops_and_then_summarises() {
        let mut limit = RateLimit::default();
        let start = Instant::now();
        for _ in 0..RATE_LIMIT {
            assert!(limit.admit(start).write);
        }
        assert!(!limit.admit(start).write);
        assert!(!limit.admit(start).write);
        assert_eq!(
            limit.admit(start + RATE_WINDOW),
            Admission {
                write: true,
                dropped_before: 2
            }
        );

        let lines = parse(&capture(LogLevel::Info, || {
            let dropped = Admission {
                write: false,
                dropped_before: 3,
            };
            assert!(!write_admitted(&report("invoke"), dropped));
        }));
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["event"], "frontend_reports_dropped");
        assert_eq!(lines[0]["ctx"]["count"], 3);
    }
}

/// #749: a service panic leaves one stderr line without the secret it carried.
#[test]
fn a_service_panic_line_is_redacted() {
    let line = service_panic_line(
        "dispatcher",
        Some("crates/cli/src/dispatcher.rs:10:5"),
        "push failed: https://x-access-token:ghp_0123456789abcdefghijABCDEFGHIJ0123@github.com/o/r\nnext",
    );
    assert!(line.starts_with("gitoodo-dispatcher: panic at crates/cli/src/dispatcher.rs:10:5: "));
    assert!(!line.contains("ghp_0123456789"), "{line}");
    assert!(!line.contains('\n'), "{line}");
}

/// #2424: numeric LLM token counters pass unredacted while credential keys and non-numeric
/// values on token counter keys stay redacted.
#[test]
fn numeric_token_counters_are_logged_while_credentials_stay_redacted() {
    let github = concat!("ghp", "_A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8");
    let raw_hex = "0123456789abcdef0123456789abcdef01234567";
    let lines = capture_service(|| {
        tracing::info!(
            event = "triage.call",
            input_tokens = 12_345u64,
            output_tokens = 456u64,
            cached_tokens = 8_000u64,
            cache_read_tokens = 8_000u64,
            cache_write_tokens = 250u64,
            total_tokens = 12_801i64,
            reasoning_tokens = 120.5f64,
            cost_usd = 0.0125f64,
            "triage call"
        );
        tracing::info!(
            event = "credential_fields",
            token = github,
            access_token = raw_hex,
            refresh_token = raw_hex,
            auth_token = raw_hex,
            private_token = raw_hex,
            api_token = raw_hex,
            csrf_token = raw_hex,
            access_tokens = 3u64,
            numeric_token = 123_456u64,
        );
        tracing::info!(
            event = "string_on_counter_field",
            input_tokens = github,
            output_tokens = raw_hex,
            note = github,
        );
    });

    let triage = &lines[0]["ctx"];
    assert_eq!(triage["input_tokens"], 12_345);
    assert_eq!(triage["output_tokens"], 456);
    assert_eq!(triage["cached_tokens"], 8_000);
    assert_eq!(triage["cache_read_tokens"], 8_000);
    assert_eq!(triage["cache_write_tokens"], 250);
    assert_eq!(triage["total_tokens"], 12_801);
    assert_eq!(triage["reasoning_tokens"], 120.5);
    assert_eq!(triage["cost_usd"], 0.0125);

    let creds = &lines[1]["ctx"];
    for key in [
        "token",
        "access_token",
        "refresh_token",
        "auth_token",
        "private_token",
        "api_token",
        "csrf_token",
        "access_tokens",
        "numeric_token",
    ] {
        assert_eq!(creds[key], "[redacted]", "{key} must stay redacted");
    }

    let strings = &lines[2]["ctx"];
    assert_eq!(strings["input_tokens"], "[redacted]");
    assert_eq!(strings["output_tokens"], "[redacted]");
    assert_eq!(strings["note"], "[redacted]");

    let all: String = lines.iter().map(Value::to_string).collect();
    assert!(!all.contains(github), "{all}");
    assert!(!all.contains(raw_hex), "{all}");
}
