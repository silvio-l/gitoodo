use super::*;

fn token(value: &str) -> Token {
    Token {
        platform: "apns",
        env: "sandbox",
        value: value.into(),
    }
}

fn push_in(dir: &tempfile::TempDir) -> Push {
    let push = Push::default();
    push.set_path(dir.path().join("push.json"));
    push
}

#[test]
fn registers_once_notifications_the_capability_and_a_token_are_there() {
    let dir = tempfile::tempdir().unwrap();
    let push = push_in(&dir);
    push.paired(Some("http://127.0.0.1:8788/"));
    assert_eq!(push.step("d1", true), Step::Nothing, "no token yet");
    push.set_token(token("t1"));
    assert_eq!(
        push.step("d1", true),
        Step::Nothing,
        "the desktop has not listed push"
    );
    assert!(push.set_listed(true));
    assert!(!push.set_listed(true), "only the change counts");
    let want = Step::Register {
        relay: "http://127.0.0.1:8788".into(),
        token: token("t1"),
    };
    assert_eq!(push.step("d1", true), want);
    assert!(!push.active("d1"));
    push.registered("d1", &token("t1"), "http://127.0.0.1:8788");
    assert_eq!(push.step("d1", true), Step::Nothing);
    assert!(push.active("d1"));
    assert!(!push.active("d2"), "another desktop's device");
}

#[test]
fn a_new_token_or_another_relay_registers_again() {
    let dir = tempfile::tempdir().unwrap();
    let push = push_in(&dir);
    push.paired(None);
    push.set_listed(true);
    push.set_token(token("t1"));
    assert_eq!(
        push.step("d1", true),
        Step::Register {
            relay: DEFAULT_RELAY.into(),
            token: token("t1")
        },
        "a pairing from before the offer named a relay"
    );
    push.registered("d1", &token("t1"), DEFAULT_RELAY);
    assert!(push.set_token(token("t2")));
    assert!(!push.active("d1"), "the desktop has the old token");
    assert!(matches!(push.step("d1", true), Step::Register { .. }));
    push.registered("d1", &token("t2"), DEFAULT_RELAY);
    assert!(push.moved("https://relay.example.org"));
    assert!(
        !push.moved("http://relay.example.org"),
        "plain http only on the phone itself"
    );
    assert_eq!(
        push.step("d1", true),
        Step::Register {
            relay: "https://relay.example.org".into(),
            token: token("t2")
        }
    );
}

#[test]
fn switching_off_stops_once_and_forgetting_needs_no_stop() {
    let dir = tempfile::tempdir().unwrap();
    let push = push_in(&dir);
    push.paired(Some("https://relay.example.org"));
    push.set_listed(true);
    push.set_token(token("t1"));
    assert_eq!(
        push.step("d1", false),
        Step::Nothing,
        "nothing sent, nothing to stop"
    );
    push.registered("d1", &token("t1"), "https://relay.example.org");
    assert_eq!(push.step("d1", false), Step::Stop);
    push.stopped();
    assert_eq!(push.step("d1", false), Step::Nothing);
    push.registered("d1", &token("t1"), "https://relay.example.org");
    push.forget();
    assert_eq!(push.step("d1", false), Step::Nothing);
    assert!(!push.active("d1"));
}

#[test]
fn what_was_sent_outlives_a_restart_without_key_or_grant() {
    let dir = tempfile::tempdir().unwrap();
    let push = push_in(&dir);
    push.paired(Some("https://relay.example.org"));
    push.registered("d1", &token("t1"), "https://relay.example.org");
    let file = std::fs::read_to_string(dir.path().join("push.json")).unwrap();
    assert!(!file.contains("grant") && !file.contains("key"), "{file}");

    let again = push_in(&dir);
    again.set_token(token("t1"));
    again.set_listed(true);
    assert_eq!(again.step("d1", true), Step::Nothing);
    assert!(again.active("d1"));
}

#[test]
fn one_run_at_a_time() {
    let push = Push::default();
    assert!(push.begin());
    assert!(!push.begin());
    push.end();
    assert!(push.begin());
}

#[test]
fn reads_the_push_capability_from_a_sync_reply() {
    assert!(lists_push(
        &serde_json::json!({ "caps": ["item_actions", "push"] })
    ));
    assert!(!lists_push(
        &serde_json::json!({ "caps": ["item_actions"] })
    ));
    assert!(!lists_push(&serde_json::json!({})));
}
