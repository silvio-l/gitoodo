//! Contract tests of the AI Assist agent interface (#338): context building, draft parsing, the
//! environment allowlist, detection and a full chat against a fake agent script. The real
//! `claude` binary is never started.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test helpers outside #[test] functions"
)]

use gitoodo_core::agent::{
    self, AgentConfig, AgentKind, AgentStatus, DRAFT_CLOSE, DRAFT_OPEN, QuestionContext,
    build_context, detect_in, env, parse_draft,
};
#[cfg(unix)]
use gitoodo_core::orchestrator_chat::ChatEvent;
use gitoodo_core::question::{Question, QuestionKind, QuestionOption};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;
#[cfg(unix)]
use std::{path::Path, sync::Mutex, time::Duration};

fn question() -> Question {
    Question {
        number: 2,
        kind: QuestionKind::Single,
        text: "Which database?".into(),
        recommended: vec!["b".into()],
        options: Some(vec![
            QuestionOption {
                key: "a".into(),
                label: "SQLite".into(),
                consequence: None,
            },
            QuestionOption {
                key: "b".into(),
                label: "Postgres".into(),
                consequence: Some("needs a server".into()),
            },
        ]),
    }
}

fn context(language: Option<&str>) -> QuestionContext {
    QuestionContext {
        repo: "acme/shop".into(),
        work: gitoodo_core::work_key::WorkItem::Issue(17),
        issue_title: "Pick storage".into(),
        question: question(),
        language: language.map(str::to_owned),
    }
}

#[test]
fn context_carries_question_options_and_the_draft_contract() {
    let text = build_context(&context(None), true);
    for needle in [
        "issue #17",
        "Pick storage",
        "acme/shop",
        "Question 2",
        "single choice",
        "Which database?",
        "- a) SQLite",
        "- b) Postgres - needs a server",
        "Recommended by the asking agent: b",
        "docs/question-format.md",
        "cannot send",
        DRAFT_OPEN,
        DRAFT_CLOSE,
    ] {
        assert!(text.contains(needle), "missing {needle:?} in:\n{text}");
    }
    assert!(!text.contains("Reply to the human in"));
    let mut pr_ctx = context(None);
    pr_ctx.work = gitoodo_core::work_key::WorkItem::Pull(17);
    let pr_text = build_context(&pr_ctx, false);
    assert!(pr_text.contains("pull request !17"), "{pr_text}");
    assert!(!pr_text.contains("issue #17"), "{pr_text}");
}

#[test]
fn context_summary_switch_and_language() {
    let on = build_context(&context(Some("German")), true);
    assert!(on.contains("short summary"));
    assert!(on.contains("Reply to the human in German."));
    let off = build_context(&context(None), false);
    assert!(off.contains("Leave the free text out."));
    assert!(!off.contains("short summary"));
}

#[test]
fn context_of_a_text_question_has_no_options() {
    let mut ctx = context(None);
    ctx.question.kind = QuestionKind::Text;
    ctx.question.options = None;
    ctx.question.recommended.clear();
    let text = build_context(&ctx, false);
    assert!(!text.contains("Options:"));
    assert!(!text.contains("Recommended"));
    assert!(text.contains("free text"));
}

#[test]
fn draft_is_parsed_from_the_marker_pair() {
    let text =
        format!("Sure.\n{DRAFT_OPEN}\n1b\n\nPostgres scales.\n{DRAFT_CLOSE}\nAnything else?");
    let draft = parse_draft(&text).unwrap();
    assert_eq!(draft.answer_line, "1b");
    assert_eq!(draft.free_text, "Postgres scales.");
}

#[test]
fn draft_last_complete_pair_wins_and_unclosed_is_ignored() {
    let text = format!(
        "{DRAFT_OPEN}\n1a\n{DRAFT_CLOSE}\nrevised\n{DRAFT_OPEN}\n1b\n{DRAFT_CLOSE}\n{DRAFT_OPEN}\n1c"
    );
    let draft = parse_draft(&text).unwrap();
    assert_eq!(draft.answer_line, "1b");
    assert_eq!(draft.free_text, "");
    assert!(parse_draft(&format!("{DRAFT_OPEN}\n1a")).is_none());
    assert!(parse_draft("no draft here").is_none());
    assert!(parse_draft(&format!("{DRAFT_OPEN}\n  \n{DRAFT_CLOSE}")).is_none());
}

fn vars(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
    pairs
        .iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)))
        .collect()
}

#[test]
fn env_allowlist_drops_every_credential() {
    let kept = env::filter(vars(&[
        ("PATH", "/bin"),
        ("HOME", "/home/u"),
        ("LANG", "de_DE.UTF-8"),
        ("LC_ALL", "C"),
        ("ANTHROPIC_API_KEY", "sk-1"),
        ("ANTHROPIC_AUTH_TOKEN", "t"),
        ("OPENAI_API_KEY", "sk-2"),
        ("GITHUB_TOKEN", "g"),
        ("FORGEJO_TOKEN", "f"),
        ("GITOODO_TOKEN", "x"),
        ("AWS_SECRET", "s"),
        ("SOME_RANDOM_VAR", "1"),
    ]));
    let names: Vec<&str> = kept.iter().filter_map(|(k, _)| k.to_str()).collect();
    assert_eq!(names, ["PATH", "HOME", "LANG", "LC_ALL"]);
}

/// A fake agent: announces itself, records its arguments and environment, and answers every
/// input line with a text event carrying a draft plus a result.
#[cfg(unix)]
fn fake_agent(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let fake = dir.join("claude");
    let init = r#"{"type":"system","subtype":"init","session_id":"s-1","model":"fake","tools":[]}"#;
    let text = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Draft:\n<!-- gitoodo:draft -->\n1b\n\nWhy.\n<!-- /gitoodo:draft -->"}]}}"#;
    let future = r#"{"type":"future_event","x":1}"#;
    let result = r#"{"type":"result","subtype":"success","is_error":false,"result":"ok","session_id":"s-1"}"#;
    let script = format!(
        "#!/bin/sh\nd=${{0%/*}}\nif [ \"$1\" = \"--version\" ]; then echo '9.9.9 (Fake)'; exit 0; fi\n\
         printf '%s\\n' \"$@\" > \"$d/args.txt\"\nenv > \"$d/env.txt\"\n\
         printf '%s\\n' '{init}'\nwhile read -r line; do\n  printf '%s\\n' '{future}' '{text}' '{result}'\ndone\n"
    );
    std::fs::write(&fake, script).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    fake
}

#[cfg(unix)]
async fn wait_for(events: &Arc<Mutex<Vec<ChatEvent>>>, want: impl Fn(&ChatEvent) -> bool) {
    for _ in 0..100 {
        if events.lock().unwrap().iter().any(&want) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("event did not arrive");
}

#[cfg(unix)]
#[tokio::test]
async fn chat_runs_against_the_fake_with_no_tools_and_a_clean_environment() {
    let dir = tempfile::tempdir().unwrap();
    let fake = fake_agent(dir.path());
    let mut config = AgentConfig::new(AgentKind::ClaudeCode, fake);
    config.env = env::filter(vars(&[
        ("PATH", "/usr/bin:/bin"),
        ("HOME", "/home/u"),
        ("ANTHROPIC_API_KEY", "sk-secret"),
        ("FORGEJO_TOKEN", "tok-secret"),
    ]));

    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let session = agent::start(&config, Arc::new(move |e| sink.lock().unwrap().push(e))).unwrap();
    session
        .send(&build_context(&context(None), true))
        .await
        .unwrap();
    wait_for(&events, |e| matches!(e, ChatEvent::TurnDone { .. })).await;
    session.stop().await;
    wait_for(&events, |e| matches!(e, ChatEvent::Ended { .. })).await;

    // The unknown event is kept out of the typed stream's text/turn flow, the draft is found.
    let texts: Vec<String> = events
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            ChatEvent::Text { text } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(texts.len(), 1);
    assert_eq!(parse_draft(&texts[0]).unwrap().answer_line, "1b");

    let args = std::fs::read_to_string(dir.path().join("args.txt")).unwrap();
    let args: Vec<&str> = args.lines().collect();
    let pos = args.iter().position(|a| *a == "--tools").unwrap();
    assert_eq!(args[pos + 1], "", "no built-in tools");
    assert!(args.contains(&"--input-format"));
    assert!(args.contains(&"--no-session-persistence"));
    assert!(!args.iter().any(|a| a.contains("api-key")));

    let env_dump = std::fs::read_to_string(dir.path().join("env.txt")).unwrap();
    assert!(env_dump.contains("HOME=/home/u"));
    assert!(!env_dump.contains("ANTHROPIC_API_KEY"));
    assert!(!env_dump.contains("sk-secret"));
    assert!(!env_dump.contains("tok-secret"));
}

#[tokio::test]
async fn missing_program_is_a_start_error() {
    let config = AgentConfig::new(
        AgentKind::ClaudeCode,
        PathBuf::from("/nonexistent/claude-for-gitoodo"),
    );
    assert!(agent::start(&config, Arc::new(|_| {})).is_err());
}

#[test]
fn detection_reports_not_installed_and_finds_the_first_hit() {
    let empty = tempfile::tempdir().unwrap();
    assert!(detect_in(AgentKind::ClaudeCode, &[empty.path().to_path_buf()]).is_none());
    let status = AgentStatus::NotInstalled;
    assert_eq!(
        serde_json::to_value(&status).unwrap()["state"],
        "not_installed"
    );

    #[cfg(unix)]
    {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let fake = fake_agent(second.path());
        let found = detect_in(
            AgentKind::ClaudeCode,
            &[first.path().to_path_buf(), second.path().to_path_buf()],
        );
        assert_eq!(found, Some(fake));
    }
}

#[cfg(unix)]
#[tokio::test]
async fn version_probe_uses_only_version_flag() {
    let dir = tempfile::tempdir().unwrap();
    let fake = fake_agent(dir.path());
    assert_eq!(
        agent::probe_version(&fake).await.as_deref(),
        // The note in parentheses names the agent the settings row already shows.
        Some("9.9.9")
    );
    assert!(
        !dir.path().join("args.txt").exists(),
        "the probe never starts a chat"
    );
}
