//! The compatibility window against what each served phone version recorded
//! (`crates/mobile-protocol/compat/v<N>.json`, `docs/mobile.md`, "Compatibility"): the desktop
//! accepts every call of every version in `MIN_PEER..=VERSION`, and its replies still carry every
//! field that version reads. `src/mobile/compat.test.ts` reads the same files from the phone's
//! side.

use super::orchestrator::tests::{NOW as ORCHESTRATOR_NOW, sources};
use super::tests::{NOW_MS, call, paired};
use super::*;
use crate::sync::questions::QuestionEntry;

/// The recorded fixtures, one per served version.
const FIXTURES: [(u8, &str); 3] = [
    (1, include_str!("../../../mobile-protocol/compat/v1.json")),
    (2, include_str!("../../../mobile-protocol/compat/v2.json")),
    (3, include_str!("../../../mobile-protocol/compat/v3.json")),
];

fn fixtures() -> Vec<(u8, serde_json::Value)> {
    FIXTURES
        .iter()
        .map(|(version, text)| (*version, serde_json::from_str(text).unwrap()))
        .collect()
}

/// An item as the app lists it for the phone (`phone_list` in `src-tauri/src/mobile.rs`).
fn current_item() -> serde_json::Value {
    let blocks = crate::question::parse_questions(
        "<!-- gitoodo:questions v2 id=\"q1\" kind=\"worker\" -->\n\
         @alice **Alice** (`1b`)\n\
         1. Which database?\n   a) Postgres – more to run\n   b) SQLite – one file\n   \
         Recommendation: b\n\
         2. Ship it? (yes/no)\n\
         <!-- /gitoodo:questions -->",
    );
    let at = time::OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
    let entry = QuestionEntry {
        repo: "o/r".into(),
        number: 7,
        title: "Pick a database".into(),
        author: "alice".into(),
        url: "https://forge.example/o/r/issues/7".into(),
        last_commenter: "bot".into(),
        waiting_since: at,
        blocks,
        kind: crate::model::IssueKind::Issue,
        body: "Body".into(),
        comments: vec![crate::model::Comment {
            id: 11,
            author: "bot".into(),
            body: "A comment".into(),
            created_at: at,
            html_url: "https://forge.example/o/r/issues/7#issuecomment-11".into(),
        }],
        checklist: vec![crate::human_task::ChecklistItem {
            index: 0,
            text: "Docs".into(),
            checked: false,
        }],
        history: Default::default(),
    };
    let mut value = serde_json::to_value(entry).unwrap();
    value["account"] = "acc".into();
    value["place"] = "question".into();
    value
}

/// The replies the core builds, by the fixture's names, in the shape of `version`. The other
/// replies (`answer`, `comment`, the item actions, `autopilot`) are small literals of the app
/// (`src-tauri/src/mobile.rs`); the phone's side checks those.
fn current_replies(version: u8) -> Vec<(&'static str, serde_json::Value)> {
    let items = serde_json::json!([current_item()]);
    let full = SyncReply {
        orchestrator: Some("9f1c2b3a4d5e6f70".into()),
        ..sync_reply(items.clone(), None)
    };
    let unchanged = SyncReply {
        orchestrator: Some("9f1c2b3a4d5e6f70".into()),
        ..sync_reply(items.clone(), Some(&full.version))
    };
    let sources = sources();
    let replies = [
        ("sync", serde_json::to_value(full).unwrap()),
        ("sync_unchanged", serde_json::to_value(unchanged).unwrap()),
        ("questions", items),
        ("repos", serde_json::to_value(sources.view()).unwrap()),
        (
            "sessions",
            serde_json::to_value(sources.sessions("acc", "o/r", ORCHESTRATOR_NOW).unwrap())
                .unwrap(),
        ),
    ];
    replies
        .into_iter()
        .map(|(op, data)| {
            let name = op.strip_suffix("_unchanged").unwrap_or(op);
            (op, shape_reply(name, version, data))
        })
        .collect()
}

/// Whether `current` still carries everything of `recorded`: every field (a recorded `null` is
/// optional) with a value of the same JSON type, and for a list every recorded element in some
/// current one. Values themselves may differ; a new enum value is the phone's to tolerate.
fn covers(recorded: &serde_json::Value, current: &serde_json::Value, path: &str) -> Vec<String> {
    use serde_json::Value;
    match (recorded, current) {
        (Value::Null, _) => Vec::new(),
        (Value::Object(old), Value::Object(new)) => old
            .iter()
            .flat_map(|(key, value)| {
                let at = format!("{path}.{key}");
                match new.get(key) {
                    Some(now) => covers(value, now, &at),
                    None if value.is_null() => Vec::new(),
                    None => vec![format!("{at} is missing")],
                }
            })
            .collect(),
        (Value::Array(old), Value::Array(new)) => old
            .iter()
            .enumerate()
            .filter(|(_, value)| {
                !new.is_empty() && new.iter().all(|now| !covers(value, now, path).is_empty())
            })
            .map(|(i, _)| format!("{path}[{i}] matches no current element"))
            .collect(),
        (Value::String(_), Value::String(_))
        | (Value::Number(_), Value::Number(_))
        | (Value::Bool(_), Value::Bool(_)) => Vec::new(),
        _ => vec![format!("{path} changed its type")],
    }
}

#[test]
fn every_served_version_has_its_recorded_fixture() {
    let versions: Vec<u8> = fixtures().iter().map(|(v, _)| *v).collect();
    let served: Vec<u8> = (MIN_PEER..=VERSION).collect();
    // A new version records its fixture; a retired one takes its fixture out.
    assert_eq!(versions, served);
    for (version, fixture) in fixtures() {
        assert_eq!(fixture["version"], version);
    }
}

#[test]
fn every_recorded_call_of_a_served_version_still_opens() {
    let (_dir, _secrets, hub, key, id) = paired();
    for (version, fixture) in fixtures() {
        for (n, recorded) in fixture["calls"].as_array().unwrap().iter().enumerate() {
            let mut request = call(&key, &id, &format!("{version}-{n}"), NOW_MS, recorded);
            request.v = version;
            let (session, opened) = hub
                .open_call(&request, NOW_MS)
                .unwrap_or_else(|err| panic!("v{version} {recorded}: {err}"));
            assert_eq!(session.version, version);
            assert_ne!(opened.op, Op::Unsupported, "v{version} {recorded}");
        }
    }
}

#[test]
fn every_reply_still_carries_what_a_served_version_reads() {
    for (version, fixture) in fixtures() {
        let recorded = fixture["replies"].as_object().unwrap();
        for (op, current) in current_replies(version) {
            let Some(old) = recorded.get(op) else {
                continue;
            };
            let missing = covers(old, &current, &format!("v{version} {op}"));
            assert!(missing.is_empty(), "{missing:#?}");
        }
    }
}

#[test]
fn the_shape_check_notices_a_removed_or_retyped_field() {
    let recorded = serde_json::json!({ "a": 1, "b": [{ "c": "x" }], "d": null });
    assert!(
        covers(
            &recorded,
            &serde_json::json!({ "a": 2, "b": [{ "c": "y", "e": 1 }] }),
            ""
        )
        .is_empty()
    );
    assert_eq!(
        covers(&recorded, &serde_json::json!({ "b": [] }), "").len(),
        1
    );
    assert_eq!(
        covers(
            &recorded,
            &serde_json::json!({ "a": "1", "b": [{ "c": 1 }] }),
            ""
        )
        .len(),
        2
    );
}
