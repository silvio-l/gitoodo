use super::*;

/// The recorded fixtures (`compat/v<N>.json`), one per served version; the core checks the
/// desktop against them, `src/mobile/compat.test.ts` the page.
const FIXTURES: [(u8, &str); 3] = [
    (1, include_str!("../../compat/v1.json")),
    (2, include_str!("../../compat/v2.json")),
    (3, include_str!("../../compat/v3.json")),
];

#[test]
fn both_ends_meet_inside_the_window_and_name_the_side_to_update_outside() {
    for version in MIN_PEER..=VERSION {
        assert_eq!(negotiate(version, None), Ok(version));
    }
    assert_eq!(negotiate(MIN_PEER - 1, None), Err(Mismatch::PeerTooOld));
    assert_eq!(negotiate(VERSION + 1, None), Err(Mismatch::PeerTooNew));
    assert_eq!(
        negotiate(VERSION + 1, Some(VERSION + 1)),
        Err(Mismatch::PeerTooNew)
    );
    // A newer end that still speaks this one's version is answered in it.
    assert_eq!(negotiate(VERSION + 2, Some(MIN_PEER)), Ok(VERSION));
    assert_eq!(negotiate(VERSION + 2, Some(VERSION)), Ok(VERSION));
}

// The window keeps at least the two versions before this one (`docs/mobile.md`).
const _: () = assert!(VERSION - MIN_PEER >= 2);

#[test]
fn capabilities_follow_the_version_they_arrived_in() {
    assert!(implied(1).is_empty());
    assert_eq!(implied(2), [Capability::ItemActions]);
    assert_eq!(
        implied(VERSION),
        [Capability::ItemActions, Capability::Orchestrator]
    );
    // A desktop that lists nothing predates push, even one that speaks the newest version.
    assert!(!implied(u8::MAX).contains(&Capability::Push));
    // So does the status page (#2115): only a desktop that lists it answers `status`.
    assert!(!implied(u8::MAX).contains(&Capability::Status));
    // And the releases and the overview (#2060).
    assert!(!implied(u8::MAX).contains(&Capability::Releases));
    // Every capability arrived in a served version, and every op it adds is one a phone may call.
    for (cap, since) in Capability::ALL {
        assert!(since <= VERSION);
        assert!(cap.ops().iter().all(|op| OPS.contains(op)), "{cap:?}");
    }
    let mut every: Vec<&str> = BASE_OPS.to_vec();
    every.extend(Capability::ALL.iter().flat_map(|(cap, _)| cap.ops()));
    every.sort_unstable();
    let mut ops = OPS.to_vec();
    ops.sort_unstable();
    assert_eq!(every, ops);
}

/// A newer desktop's additions never break this build: unknown fields are ignored, an unknown
/// capability is [`Capability::Unknown`] and left out.
#[test]
fn a_newer_desktops_sync_reply_is_read_tolerantly() {
    let reply: SyncReply = serde_json::from_value(serde_json::json!({
        "version": "v9",
        "items": [],
        "protocol": { "version": VERSION + 2, "min": MIN_PEER, "build": "x" },
        "caps": ["item_actions", "teleport", "orchestrator"],
        "weather": "fine"
    }))
    .unwrap();
    assert_eq!(
        reply.caps.as_deref(),
        Some(
            [
                Capability::ItemActions,
                Capability::Unknown,
                Capability::Orchestrator
            ]
            .as_slice()
        )
    );
    assert_eq!(
        reply.capabilities(VERSION),
        [Capability::ItemActions, Capability::Orchestrator]
    );
    assert!(reply.newer_peer());
    // A desktop before the window lists nothing: its version's capabilities count.
    let old: SyncReply = serde_json::from_value(serde_json::json!({ "version": "v1" })).unwrap();
    assert_eq!(old.capabilities(2), [Capability::ItemActions]);
    assert!(!old.newer_peer());
}

#[test]
fn an_old_desktops_sync_reply_is_completed() {
    let mut reply = serde_json::json!({ "version": "v1", "items": [] });
    complete_sync(&mut reply, 2);
    assert_eq!(
        reply["protocol"],
        serde_json::json!({ "version": 2, "min": 2 })
    );
    assert_eq!(reply["caps"], serde_json::json!(["item_actions"]));
    // What a desktop since the window sent stays.
    let mut current = serde_json::json!({
        "version": "v1", "protocol": { "version": 9, "min": 1 }, "caps": ["teleport"]
    });
    complete_sync(&mut current, 2);
    assert_eq!(current["caps"], serde_json::json!(["teleport"]));
    assert_eq!(current["protocol"]["version"], 9);
    let mut odd = serde_json::json!([1]);
    complete_sync(&mut odd, 2);
    assert_eq!(odd, serde_json::json!([1]));
}

#[test]
fn every_recorded_reply_reads_as_this_build_expects() {
    for (version, text) in FIXTURES {
        let fixture: serde_json::Value = serde_json::from_str(text).unwrap();
        assert_eq!(fixture["version"], version);
        for call in fixture["calls"].as_array().unwrap() {
            let op = call["op"].as_str().unwrap();
            // A served version only calls what its capabilities offer.
            let offered = BASE_OPS.contains(&op)
                || implied(version).iter().any(|cap| cap.ops().contains(&op));
            assert!(offered, "v{version} {op}");
        }
        for name in ["sync", "sync_unchanged"] {
            let mut data = fixture["replies"][name].clone();
            complete_sync(&mut data, version);
            let reply: SyncReply = serde_json::from_value(data).unwrap();
            assert_eq!(reply.capabilities(version), implied(version), "v{version}");
            assert!(!reply.newer_peer());
        }
    }
}
