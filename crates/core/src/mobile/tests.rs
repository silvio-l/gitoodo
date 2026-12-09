use super::*;
use crate::secrets::MemoryStore;
use ring::agreement::{EphemeralPrivateKey, UnparsedPublicKey, X25519, agree_ephemeral};
use ring::rand::SystemRandom;

pub(super) const NOW_MS: i64 = 1_800_000_000_000;
pub(super) const NOW: i64 = NOW_MS / 1000;

pub(super) fn hub() -> (tempfile::TempDir, Arc<MemoryStore>, MobileHub) {
    let dir = tempfile::tempdir().unwrap();
    let secrets = Arc::new(MemoryStore::new());
    let hub = MobileHub::load(dir.path().to_path_buf(), secrets.clone()).unwrap();
    (dir, secrets, hub)
}

/// What the phone does with a scanned offer (the same steps as `src/mobile/crypto.ts`).
pub(super) struct Phone {
    pub(super) key: Key,
    pub(super) request: PairRequest,
}

pub(super) fn phone_for(offer: &PairingOffer, ts: i64, token: Option<&[u8]>) -> Phone {
    let host_public = crypto::decode(&offer.k).unwrap();
    let real_token = crypto::decode(&offer.t).unwrap();
    let token = token.unwrap_or(&real_token);
    let private = EphemeralPrivateKey::generate(&X25519, &SystemRandom::new()).unwrap();
    let public = private.compute_public_key().unwrap().as_ref().to_vec();
    let key = agree_ephemeral(
        private,
        &UnparsedPublicKey::new(&X25519, &host_public),
        |shared| crypto::device_key(shared, token, &public, &host_public),
    )
    .unwrap()
    .unwrap();
    let hello = serde_json::json!({ "name": "iPhone\u{7}  Safari", "ts": ts }).to_string();
    let request = PairRequest {
        v: VERSION,
        m: None,
        p: crypto::encode(&public),
        h: crypto::encode(&crypto::pairing_proof(token, &public).unwrap()),
        c: crypto::seal(&key, AAD_PAIR, hello.as_bytes()).unwrap(),
    };
    Phone { key, request }
}

pub(super) fn call(
    key: &Key,
    device: &str,
    id: &str,
    ts: i64,
    op: &serde_json::Value,
) -> CallRequest {
    let mut body = op.clone();
    body["id"] = id.into();
    body["ts"] = ts.into();
    CallRequest {
        v: VERSION,
        m: None,
        d: device.to_owned(),
        c: crypto::seal(key, &aad_call(device), body.to_string().as_bytes()).unwrap(),
    }
}

pub(super) fn paired() -> (tempfile::TempDir, Arc<MemoryStore>, MobileHub, Key, String) {
    let (dir, secrets, hub) = hub();
    let offer = hub.start_pairing(NOW).unwrap();
    let phone = phone_for(&offer, NOW_MS, None);
    let (welcome, device) = hub.pair(&phone.request, NOW_MS, "Mac").unwrap();
    let opened: serde_json::Value =
        serde_json::from_slice(&crypto::open(&phone.key, AAD_PAIRED, &welcome).unwrap()).unwrap();
    assert_eq!(opened["device"], device.id.as_str());
    assert_eq!(opened["host"], "Mac");
    let id = device.id;
    (dir, secrets, hub, phone.key, id)
}

#[test]
fn offer_fragment_is_base64url_json() {
    let (_dir, _secrets, hub) = hub();
    let offer = hub.start_pairing(NOW).unwrap();
    let fragment = offer.fragment();
    let payload = fragment.strip_prefix("pair=").unwrap();
    let decoded: PairingOffer = serde_json::from_slice(&crypto::decode(payload).unwrap()).unwrap();
    assert_eq!(decoded, offer);
    assert_eq!(decoded.x, NOW + PAIRING_SECS);
    assert_eq!(crypto::decode(&decoded.k).unwrap().len(), 32);
    assert_eq!(crypto::decode(&decoded.t).unwrap().len(), crypto::TOKEN_LEN);
    assert_eq!(decoded.r.as_deref(), Some(push::DEFAULT_RELAY));
    // The longer offer still fits the settings' QR code.
    let url = page_url("192.168.100.200".parse().unwrap(), 47_823, Some(&offer));
    assert!(qr::svg(&url).is_some());
}

#[test]
fn pairing_stores_the_key_in_the_keychain_and_the_device_in_the_file() {
    let (dir, secrets, hub, key, id) = paired();
    let stored = secrets.get(&key_account(&id)).unwrap().unwrap();
    assert_eq!(Key::from_text(stored.expose()).unwrap(), key);
    let devices = hub.devices();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].name, "iPhone  Safari");
    let file = std::fs::read_to_string(dir.path().join("mobile.json")).unwrap();
    assert!(
        !file.contains(key.to_text().as_str()),
        "the key never reaches the file"
    );
    // The pairing is used up.
    assert_eq!(hub.pairing_expires(NOW), None);
    assert!(hub.wanted(NOW), "a paired phone keeps the access on");
}

#[test]
fn wrong_token_leaves_the_pairing_open() {
    let (_dir, _secrets, hub) = hub();
    let offer = hub.start_pairing(NOW).unwrap();
    let intruder = phone_for(&offer, NOW_MS, Some(&[0; 16]));
    assert_eq!(
        hub.pair(&intruder.request, NOW_MS, "Mac").unwrap_err(),
        MobileError::Unpaired
    );
    assert!(hub.pairing_expires(NOW).is_some());
    let phone = phone_for(&offer, NOW_MS, None);
    assert!(hub.pair(&phone.request, NOW_MS, "Mac").is_ok());
    // A second phone with the same QR code finds no pairing.
    let late = phone_for(&offer, NOW_MS, None);
    assert_eq!(
        hub.pair(&late.request, NOW_MS, "Mac").unwrap_err(),
        MobileError::NoPairing
    );
}

#[test]
fn expired_or_cancelled_pairing_refuses() {
    let (_dir, _secrets, hub) = hub();
    let offer = hub.start_pairing(NOW).unwrap();
    let phone = phone_for(&offer, NOW_MS, None);
    let late = (NOW + PAIRING_SECS) * 1000;
    assert_eq!(
        hub.pair(&phone.request, late, "Mac").unwrap_err(),
        MobileError::NoPairing
    );
    assert!(
        !hub.wanted(NOW + PAIRING_SECS),
        "no phone, no pairing: the port closes"
    );
    let offer = hub.start_pairing(NOW).unwrap();
    hub.cancel_pairing();
    let phone = phone_for(&offer, NOW_MS, None);
    assert_eq!(
        hub.pair(&phone.request, NOW_MS, "Mac").unwrap_err(),
        MobileError::NoPairing
    );
}

#[test]
fn calls_open_once_inside_the_clock_window() {
    let (_dir, _secrets, hub, key, id) = paired();
    let op = serde_json::json!({ "op": "questions" });
    let request = call(&key, &id, "r1", NOW_MS + 1000, &op);
    let (session, opened) = hub.open_call(&request, NOW_MS).unwrap();
    assert_eq!(opened.op, Op::Questions);
    assert_eq!(session.device.id, id);
    assert_eq!(
        hub.open_call(&request, NOW_MS).unwrap_err(),
        MobileError::Replay
    );
    let skewed = call(&key, &id, "r2", NOW_MS + CLOCK_WINDOW_MS + 1, &op);
    assert_eq!(
        hub.open_call(&skewed, NOW_MS).unwrap_err(),
        MobileError::Clock
    );
    let reply = Reply {
        re: "r1".into(),
        ok: true,
        data: Some(serde_json::json!([])),
        error: None,
    };
    let sealed = MobileHub::seal_reply(&session, &reply).unwrap();
    let plain = crypto::open(&key, &aad_reply(&id), &sealed).unwrap();
    assert_eq!(
        String::from_utf8(plain.to_vec()).unwrap(),
        r#"{"re":"r1","ok":true,"data":[]}"#
    );
}

#[test]
fn foreign_keys_and_devices_are_unpaired() {
    let (_dir, _secrets, hub, key, id) = paired();
    let op = serde_json::json!({ "op": "questions" });
    let foreign = call(&Key::from_bytes([1; 32]), &id, "r1", NOW_MS, &op);
    assert_eq!(
        hub.open_call(&foreign, NOW_MS).unwrap_err(),
        MobileError::Unpaired
    );
    let unknown = call(&key, "nobody", "r1", NOW_MS, &op);
    assert_eq!(
        hub.open_call(&unknown, NOW_MS).unwrap_err(),
        MobileError::Unpaired
    );
    // A message sealed for another device does not open under this device's id.
    let mut moved = call(&key, &id, "r1", NOW_MS, &op);
    moved.d = "other".into();
    assert_eq!(
        hub.open_call(&moved, NOW_MS).unwrap_err(),
        MobileError::Unpaired
    );
}

#[test]
fn sync_parses_with_and_without_a_version() {
    let (_dir, _secrets, hub, key, id) = paired();
    let bare = serde_json::json!({ "op": "sync", "args": {} });
    let (_, opened) = hub
        .open_call(&call(&key, &id, "r1", NOW_MS, &bare), NOW_MS)
        .unwrap();
    assert_eq!(opened.op, Op::Sync(SyncArgs::default()));
    let since = serde_json::json!({ "op": "sync", "args": { "since": "0123abcd" } });
    let (_, opened) = hub
        .open_call(&call(&key, &id, "r2", NOW_MS, &since), NOW_MS)
        .unwrap();
    assert_eq!(
        opened.op,
        Op::Sync(SyncArgs {
            since: Some("0123abcd".into())
        })
    );
}

#[test]
fn the_list_version_follows_every_change_of_the_list() {
    let one = serde_json::json!([{ "repo": "o/r", "number": 1 }]);
    let same = serde_json::json!([{ "repo": "o/r", "number": 1 }]);
    let fewer = serde_json::json!([]);
    assert_eq!(list_version(&one), list_version(&same));
    assert_ne!(list_version(&one), list_version(&fewer));
    assert_eq!(list_version(&one).len(), 16);
    let unchanged = sync_reply(one.clone(), Some(&list_version(&one)));
    assert_eq!(unchanged.items, None);
    let changed = sync_reply(fewer.clone(), Some(&list_version(&one)));
    assert_eq!(changed.items, Some(fewer));
    assert_eq!(sync_reply(one.clone(), None).items, Some(one));
}

#[test]
fn answer_args_parse_like_the_desktop_card() {
    let (_dir, _secrets, hub, key, id) = paired();
    let op = serde_json::json!({
        "op": "answer",
        "args": {
            "account": "gh", "repo": "o/r", "number": 7, "kind": "issue", "block": "b1",
            "answers": [{ "kind": "choice", "number": 1, "keys": ["a"] }, { "kind": "yesno", "number": 2, "yes": true }],
            "note": "ok"
        }
    });
    let (_, opened) = hub
        .open_call(&call(&key, &id, "r1", NOW_MS, &op), NOW_MS)
        .unwrap();
    let Op::Answer(args) = opened.op else {
        panic!("answer expected");
    };
    assert_eq!(args.number, 7);
    assert_eq!(args.kind, IssueKind::Issue);
    assert_eq!(args.answers.len(), 2);
    assert_eq!(args.note.as_deref(), Some("ok"));
}

#[test]
fn removing_a_device_drops_key_and_access() {
    let (dir, secrets, hub, key, id) = paired();
    hub.remove_device(&id).unwrap();
    assert!(secrets.get(&key_account(&id)).unwrap().is_none());
    let op = serde_json::json!({ "op": "questions" });
    assert_eq!(
        hub.open_call(&call(&key, &id, "r1", NOW_MS, &op), NOW_MS)
            .unwrap_err(),
        MobileError::Unpaired
    );
    assert!(!hub.wanted(NOW));
    let reloaded = MobileHub::load(dir.path().to_path_buf(), secrets).unwrap();
    assert!(reloaded.devices().is_empty());
}

#[test]
fn a_reloaded_hub_reads_the_key_from_the_keychain() {
    let (dir, secrets, hub, key, id) = paired();
    drop(hub);
    let reloaded = MobileHub::load(dir.path().to_path_buf(), secrets).unwrap();
    let op = serde_json::json!({ "op": "questions" });
    assert!(
        reloaded
            .open_call(&call(&key, &id, "r1", NOW_MS, &op), NOW_MS)
            .is_ok()
    );
}

#[test]
fn the_device_limit_holds() {
    let (_dir, _secrets, hub) = hub();
    for _ in 0..MAX_DEVICES {
        let offer = hub.start_pairing(NOW).unwrap();
        let phone = phone_for(&offer, NOW_MS, None);
        hub.pair(&phone.request, NOW_MS, "Mac").unwrap();
    }
    assert_eq!(hub.start_pairing(NOW).unwrap_err(), MobileError::Full);
}

#[test]
fn names_are_cleaned() {
    assert_eq!(clean_name("  \u{0} "), "Phone");
    assert_eq!(clean_name(&"x".repeat(100)).len(), MAX_NAME);
}

#[test]
fn home_networks_come_first() {
    let mut found: Vec<std::net::Ipv4Addr> = ["172.17.0.1", "10.0.0.4", "192.168.1.20", "10.0.0.4"]
        .iter()
        .map(|a| a.parse().unwrap())
        .collect();
    sort_addresses(&mut found);
    let shown: Vec<String> = found.iter().map(ToString::to_string).collect();
    assert_eq!(shown, ["192.168.1.20", "10.0.0.4", "172.17.0.1"]);
    let offer = PairingOffer {
        v: VERSION,
        m: None,
        k: "k".into(),
        t: "t".into(),
        x: 1,
        r: None,
        relay_origin: None,
        cid: None,
    };
    assert_eq!(
        page_url(found[0], 47_823, None),
        "http://192.168.1.20:47823/"
    );
    assert!(
        page_url(found[0], 47_823, Some(&offer)).starts_with("http://192.168.1.20:47823/#pair=")
    );
}

#[test]
fn item_actions_parse_like_the_desktop_commands() {
    let (_dir, _secrets, hub, key, id) = paired();
    let open = |n: &str, op: serde_json::Value| {
        hub.open_call(&call(&key, &id, n, NOW_MS, &op), NOW_MS)
            .unwrap()
            .1
            .op
    };
    let close = open(
        "c1",
        serde_json::json!({ "op": "close", "args": {
            "account": "a", "repo": "o/r", "number": 3, "kind": "pull"
        } }),
    );
    assert_eq!(
        close,
        Op::Close(CloseArgs {
            account: "a".into(),
            repo: "o/r".into(),
            number: 3,
            kind: IssueKind::Pull,
            reason: None,
        })
    );
    let Op::Finish(finish) = open(
        "f1",
        serde_json::json!({ "op": "finish", "args": {
            "account": "a", "repo": "o/r", "number": 3, "kind": "issue",
            "finish": { "done": { "close": false } }, "lead": "Done."
        } }),
    ) else {
        panic!("finish expected");
    };
    assert_eq!(
        finish.finish,
        crate::human_task::Finish::Done { close: false }
    );
    assert_eq!((finish.note, finish.label), (None, None));
    let Op::Tick(tick) = open(
        "t1",
        serde_json::json!({ "op": "tick", "args": {
            "account": "a", "repo": "o/r", "number": 3, "kind": "issue",
            "index": 2, "text": "Check", "checked": false
        } }),
    ) else {
        panic!("tick expected");
    };
    assert_eq!((tick.index, tick.checked), (2, false));
    let snooze = open(
        "s1",
        serde_json::json!({ "op": "snooze", "args": {
            "account": "a", "repo": "o/r", "number": 3, "until": NOW + 60
        } }),
    );
    assert!(matches!(snooze, Op::Snooze(SnoozeArgs { until, .. }) if until == NOW + 60));
    let wake = open(
        "u1",
        serde_json::json!({ "op": "unsnooze", "args": { "account": "a", "repo": "o/r", "number": 3 } }),
    );
    assert!(matches!(wake, Op::Unsnooze(UnsnoozeArgs { number: 3, .. })));
    // A "Remember?" decision (#2236): the entry and the decision, an edited text with it.
    let remember = open(
        "m1",
        serde_json::json!({ "op": "remember", "args": { "id": 4, "decision": "remember", "text": "Short." } }),
    );
    assert_eq!(
        remember,
        Op::Remember(RememberArgs {
            id: 4,
            decision: crate::memory::inbox::Decision::Remember {
                text: Some("Short.".into())
            },
        })
    );
    let remove = open(
        "m2",
        serde_json::json!({ "op": "remember", "args": { "id": 5, "decision": "remove" } }),
    );
    assert!(matches!(
        remove,
        Op::Remember(RememberArgs {
            id: 5,
            decision: crate::memory::inbox::Decision::Remove
        })
    ));
    // The card of a merge held back (#3032): the pull request and the action.
    let held = open(
        "m3",
        serde_json::json!({ "op": "merge_block", "args": { "account": "a", "repo": "o/r", "pull": 7, "action": "waive" } }),
    );
    assert_eq!(
        held,
        Op::MergeBlock(MergeBlockArgs {
            account: "a".into(),
            repo: "o/r".into(),
            pull: 7,
            action: MergeBlockAction::Waive,
        })
    );
    // An action without its item is malformed, not a guess.
    let bare = serde_json::json!({ "op": "close", "args": { "account": "a" } });
    assert_eq!(
        hub.open_call(&call(&key, &id, "x1", NOW_MS, &bare), NOW_MS)
            .unwrap_err(),
        MobileError::Malformed
    );
}

#[test]
fn every_version_in_the_window_is_served_and_the_others_name_the_side_to_update() {
    let (_dir, _secrets, hub, key, id) = paired();
    let op = serde_json::json!({ "op": "questions" });
    for version in MIN_PEER..=VERSION {
        let mut request = call(&key, &id, &format!("v{version}"), NOW_MS, &op);
        request.v = version;
        let (session, _) = hub.open_call(&request, NOW_MS).unwrap();
        assert_eq!(session.version, version);
    }
    let mut request = call(&key, &id, "old", NOW_MS, &op);
    request.v = MIN_PEER - 1;
    assert_eq!(
        hub.open_call(&request, NOW_MS).unwrap_err(),
        MobileError::Outdated
    );
    request.v = VERSION + 1;
    assert_eq!(
        hub.open_call(&request, NOW_MS).unwrap_err(),
        MobileError::DesktopOutdated
    );
    // A newer phone that still speaks this desktop's version is answered in it.
    let mut request = call(&key, &id, "newer", NOW_MS, &op);
    request.v = VERSION + 1;
    request.m = Some(VERSION);
    assert_eq!(hub.open_call(&request, NOW_MS).unwrap().0.version, VERSION);
    assert_eq!(MobileError::Outdated.category(), "outdated");
    assert_eq!(MobileError::DesktopOutdated.category(), "desktop_outdated");
}

#[test]
fn an_unknown_op_opens_as_unsupported_and_unknown_fields_are_ignored() {
    let (_dir, _secrets, hub, key, id) = paired();
    let open = |n: &str, op: serde_json::Value| {
        hub.open_call(&call(&key, &id, n, NOW_MS, &op), NOW_MS)
            .map(|(_, call)| call.op)
    };
    assert_eq!(
        open(
            "u1",
            serde_json::json!({ "op": "teleport", "args": [1, 2] })
        ),
        Ok(Op::Unsupported)
    );
    assert_eq!(
        open("u2", serde_json::json!({ "op": "teleport" })),
        Ok(Op::Unsupported)
    );
    assert_eq!(
        open(
            "u3",
            serde_json::json!({ "op": "snooze", "args": {
                "account": "a", "repo": "o/r", "number": 3, "until": 9, "label": "soon"
            }, "trace": true })
        ),
        Ok(Op::Snooze(SnoozeArgs {
            account: "a".into(),
            repo: "o/r".into(),
            number: 3,
            until: 9,
        }))
    );
    // `status` (#2115) names the phone's language, and reads English without it.
    assert_eq!(
        open(
            "u4",
            serde_json::json!({ "op": "status", "args": { "lang": "de", "since": "x" } })
        ),
        Ok(Op::Status(Some(StatusArgs {
            lang: Some("de".into())
        })))
    );
    assert_eq!(
        open("u5", serde_json::json!({ "op": "status" })),
        Ok(Op::Status(None))
    );
    // `releases` takes nothing, `overview` the phone's language like `status` (#2060).
    assert_eq!(
        open("u6", serde_json::json!({ "op": "releases" })),
        Ok(Op::Releases)
    );
    assert_eq!(
        open(
            "u7",
            serde_json::json!({ "op": "overview", "args": { "lang": "ar" } })
        ),
        Ok(Op::Overview(Some(StatusArgs {
            lang: Some("ar".into())
        })))
    );
    // Every op a phone may send is one the desktop knows.
    for name in OPS {
        let parsed = open(name, serde_json::json!({ "op": name }));
        assert_ne!(parsed, Ok(Op::Unsupported), "{name}");
    }
}

#[test]
fn the_feedback_op_opens_with_its_arguments_and_drops_unknown_ones() {
    let (_dir, _secrets, hub, key, id) = paired();
    let op = serde_json::json!({ "op": "feedback", "args": {
        "id": "0f8e6c2a-1b3d", "category": "idea", "text": "Hi", "app_version": "1.0.0",
        "system": "ios", "client": "app", "token": "secret"
    }});
    let opened = hub
        .open_call(&call(&key, &id, "f1", NOW_MS, &op), NOW_MS)
        .map(|(_, call)| call.op);
    assert_eq!(
        opened,
        Ok(Op::Feedback(feedback::FeedbackArgs {
            id: "0f8e6c2a-1b3d".into(),
            category: Some("idea".into()),
            text: "Hi".into(),
            email: None,
            app_version: Some("1.0.0".into()),
            system: feedback::PhoneSystem::Ios,
            client: feedback::PhoneClient::App,
        }))
    );
}

#[test]
fn an_older_phone_gets_its_shape_of_the_sync_reply() {
    let reply = serde_json::to_value(SyncReply {
        orchestrator: Some("o1".into()),
        ..sync_reply(serde_json::json!([]), None)
    })
    .unwrap();
    assert!(
        shape_reply("sync", 2, reply.clone())
            .get("orchestrator")
            .is_none()
    );
    assert_eq!(shape_reply("sync", 3, reply.clone())["orchestrator"], "o1");
    assert_eq!(shape_reply("questions", 1, reply.clone()), reply);
    assert_eq!(
        reply["protocol"],
        serde_json::json!({ "version": VERSION, "min": MIN_PEER })
    );
    assert_eq!(
        reply["caps"],
        serde_json::json!([
            "item_actions",
            "orchestrator",
            "push",
            "snoozed",
            "status",
            "releases",
            "history",
            "memory",
            "merge_blocks"
        ])
    );
}

#[test]
fn the_detail_pages_history_op_names_the_item_and_optionally_the_oldest_comment_shown() {
    let (_dir, _secrets, hub, key, id) = paired();
    let open = |n: &str, op: serde_json::Value| {
        hub.open_call(&call(&key, &id, n, NOW_MS, &op), NOW_MS)
            .map(|(_, call)| call.op)
    };
    assert_eq!(
        open(
            "i1",
            serde_json::json!({ "op": "item", "args": { "account": "a", "repo": "o/r", "number": 7 } })
        ),
        Ok(Op::Item(ItemArgs {
            account: "a".into(),
            repo: "o/r".into(),
            number: 7,
            before: None,
        }))
    );
    assert_eq!(
        open(
            "i2",
            serde_json::json!({ "op": "item", "args": {
                "account": "a", "repo": "o/r", "number": 7, "before": 41, "kind": "issue"
            } })
        ),
        Ok(Op::Item(ItemArgs {
            account: "a".into(),
            repo: "o/r".into(),
            number: 7,
            before: Some(41),
        }))
    );
    assert_eq!(
        open(
            "i3",
            serde_json::json!({ "op": "item", "args": { "account": "a", "repo": "o/r" } })
        ),
        Err(MobileError::Malformed)
    );
    // Only a desktop that lists it offers the history; one before it is never assumed to.
    assert!(
        sync_reply(serde_json::json!([]), None)
            .caps
            .is_some_and(|caps| caps.contains(&Capability::History))
    );
    assert!(!gitoodo_mobile_protocol::compat::implied(VERSION).contains(&Capability::History));
}

#[test]
fn orchestrator_ops_parse_like_the_desktop_commands() {
    let (_dir, _secrets, hub, key, id) = paired();
    let open = |n: &str, op: serde_json::Value| {
        hub.open_call(&call(&key, &id, n, NOW_MS, &op), NOW_MS)
            .map(|(_, call)| call.op)
    };
    assert_eq!(
        open("r1", serde_json::json!({ "op": "repos" })),
        Ok(Op::Repos)
    );
    assert_eq!(
        open(
            "s1",
            serde_json::json!({ "op": "sessions", "args": { "account": "a", "repo": "o/r" } })
        ),
        Ok(Op::Sessions(RepoArgs {
            account: "a".into(),
            repo: "o/r".into(),
        }))
    );
    assert_eq!(
        open(
            "a1",
            serde_json::json!({ "op": "autopilot", "args": {
                "account": "a", "repo": "o/r", "on": false
            } })
        ),
        Ok(Op::Autopilot(AutopilotArgs {
            account: "a".into(),
            repo: "o/r".into(),
            on: false,
        }))
    );
    // A switch without its position is malformed, never a guess.
    assert_eq!(
        open(
            "a2",
            serde_json::json!({ "op": "autopilot", "args": { "account": "a", "repo": "o/r" } })
        ),
        Err(MobileError::Malformed)
    );
    assert_eq!(
        open(
            "s2",
            serde_json::json!({ "op": "sessions", "args": { "account": "a" } })
        ),
        Err(MobileError::Malformed)
    );
}

#[test]
fn the_sync_reply_leaves_out_the_orchestrator_version_until_it_is_set() {
    let reply = sync_reply(serde_json::json!([]), None);
    let wire = serde_json::to_value(&reply).unwrap();
    assert!(wire.get("orchestrator").is_none());
    let wire = serde_json::to_value(SyncReply {
        orchestrator: Some("abc".into()),
        ..reply
    })
    .unwrap();
    assert_eq!(wire["orchestrator"], "abc");
}

fn registration(token: &str) -> push::PushRegistration {
    push::PushRegistration {
        platform: crate::store::mobile::PushPlatform::Apns,
        env: crate::store::mobile::PushEnv::Production,
        token: token.into(),
        grant: "grant".into(),
    }
}

fn notice() -> push::PushNotice {
    push::PushNotice {
        kind: push::PushKind::Approval,
        account: "acc".into(),
        item: Some(push::PushItem {
            repo: "o/r".into(),
            number: 3,
            title: "Review".into(),
        }),
        count: 1,
        waiting: None,
    }
}

#[test]
fn a_phone_app_can_send_its_push_address_with_the_pairing() {
    let (_dir, _secrets, hub) = hub();
    let offer = hub.start_pairing(NOW).unwrap();
    let mut phone = phone_for(&offer, NOW_MS, None);
    let hello = serde_json::json!({ "name": "App", "ts": NOW_MS,
        "push": { "platform": "apns", "env": "sandbox", "token": "ab", "grant": "g" } });
    phone.request.c = crypto::seal(&phone.key, AAD_PAIR, hello.to_string().as_bytes()).unwrap();
    let (_, device) = hub.pair(&phone.request, NOW_MS, "Mac").unwrap();
    let target = device.push.unwrap();
    assert_eq!(target.env, crate::store::mobile::PushEnv::Sandbox);
    assert_eq!(target.token, "ab");
}

#[test]
fn push_jobs_follow_the_switches_and_seal_for_each_phone() {
    let (dir, secrets, hub, key, id) = paired();
    assert!(hub.push_jobs(&notice(), NOW).is_empty(), "no address yet");
    hub.set_push(&id, Some(registration("tok"))).unwrap();

    let jobs = hub.push_jobs(&notice(), NOW);
    assert_eq!(jobs.len(), 1);
    let content = push::open_content(&key, &id, jobs[0].sealed.as_deref().unwrap()).unwrap();
    assert_eq!(content.repo.as_deref(), Some("o/r"));
    assert_eq!(content.kind, push::PushKind::Approval);

    hub.set_push_options(&id, true, false).unwrap();
    let jobs = hub.push_jobs(&notice(), NOW);
    assert!(jobs[0].sealed.is_none(), "content-free");

    hub.set_push_options(&id, false, true).unwrap();
    assert!(hub.push_jobs(&notice(), NOW).is_empty(), "switched off");

    // The switches and the address are in mobile.json after a restart.
    let reloaded = MobileHub::load(dir.path().to_path_buf(), secrets).unwrap();
    let device = &reloaded.devices()[0];
    assert!(!device.push_enabled && device.push_preview);
    assert_eq!(device.push.as_ref().unwrap().token, "tok");
    assert!(hub.set_push_options("nobody", true, true).is_err());
}

#[test]
fn a_gone_token_is_forgotten_unless_the_phone_sent_a_new_one() {
    let (_dir, _secrets, hub, _key, id) = paired();
    hub.set_push(&id, Some(registration("new"))).unwrap();
    hub.forget_push(&id, "old");
    assert!(hub.devices()[0].push.is_some());
    hub.forget_push(&id, "new");
    assert!(hub.devices()[0].push.is_none());
}

#[test]
fn the_relay_address_is_checked_and_the_default_is_not_stored() {
    let (_dir, _secrets, hub) = hub();
    assert_eq!(hub.push_relay(), None);
    hub.set_push_relay(Some(" https://push.example.org/ "))
        .unwrap();
    assert_eq!(
        hub.push_relay().as_deref(),
        Some("https://push.example.org")
    );
    assert!(hub.set_push_relay(Some("http://push.example.org")).is_err());
    assert_eq!(
        hub.push_relay().as_deref(),
        Some("https://push.example.org")
    );
    hub.set_push_relay(Some(push::DEFAULT_RELAY)).unwrap();
    assert_eq!(hub.push_relay(), None);
    hub.set_push_relay(Some("https://x.example")).unwrap();
    assert_eq!(
        hub.start_pairing(NOW).unwrap().r.as_deref(),
        Some("https://x.example")
    );
    hub.set_push_relay(Some("")).unwrap();
    assert_eq!(hub.relay(), push::DEFAULT_RELAY);
    assert_eq!(hub.push_relay(), None);
}

#[test]
fn existing_pairing_enrolls_renews_and_revokes() {
    let (dir, secrets, hub, key, device) = paired();
    assert!(hub.relay_grant(&device, NOW).is_err());
    hub.set_remote_origin(Some("https://relay.example"))
        .unwrap();
    let grant = hub.relay_grant(&device, NOW).unwrap();
    let bearer = grant.bearer(&key).unwrap();
    let reg = hub.relay_registration(NOW).unwrap().unwrap();
    assert_eq!(grant.cid, reg.cid);
    let registered = &reg.grants[0];
    assert!(registered.accepts(&device, &bearer, NOW));
    assert!(!registered.accepts(&device, &bearer, grant.expires));
    let mut foreign = grant.clone();
    foreign.cid = crypto::encode(&[5; 32]);
    assert!(!registered.accepts(&device, &foreign.bearer(&key).unwrap(), NOW));
    let req = call(
        &key,
        &device,
        "once",
        NOW_MS,
        &serde_json::json!({"op":"relay"}),
    );
    let frame = gitoodo_mobile_protocol::relay::CallFrame {
        request: "1".into(),
        call: req,
    };
    let json = serde_json::to_string(&frame).unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&json).unwrap(),
        serde_json::json!({"request":"1","call":{"v":VERSION,"d":device,"c":frame.call.c}})
    );
    assert!(!json.contains("once"));
    let forwarded: gitoodo_mobile_protocol::relay::CallFrame = serde_json::from_str(&json).unwrap();
    assert_eq!(
        hub.open_call(&forwarded.call, NOW_MS).unwrap().1.op,
        Op::Relay
    );
    drop(hub);
    let hub = MobileHub::load(dir.path().into(), secrets).unwrap();
    assert!(matches!(
        hub.open_call(&forwarded.call, NOW_MS),
        Err(MobileError::Replay)
    ));
    assert_eq!(hub.relay_grant(&device, NOW + 1).unwrap(), grant);
    let renewed = hub.relay_grant(&device, grant.expires - 1).unwrap();
    assert_ne!(renewed.salt, grant.salt);
    assert!(
        !hub.relay_registration(NOW).unwrap().unwrap().grants[0].accepts(&device, &bearer, NOW)
    );
    hub.remove_device(&device).unwrap();
    assert!(
        hub.relay_registration(NOW)
            .unwrap()
            .unwrap()
            .grants
            .is_empty()
    );
    assert!(hub.relay_grant(&device, NOW).is_err());
    assert!(matches!(
        hub.open_call(&forwarded.call, NOW_MS),
        Err(MobileError::Unpaired)
    ));
}

#[test]
fn remote_access_is_on_by_default_once_a_phone_is_paired() {
    let (_dir, _secrets, hub) = hub();
    hub.apply_remote(NOW, false).unwrap();
    assert_eq!(hub.remote_settings().active, None);
    // About to pair: the code carries the relay hints, the pairing gets its grant.
    hub.apply_remote(NOW, true).unwrap();
    let offer = hub.start_pairing(NOW).unwrap();
    assert_eq!(offer.relay_origin.as_deref(), Some(DEFAULT_REMOTE_RELAY));
    assert!(offer.cid.is_some());
    // The longer offer still fits the settings' QR code.
    assert!(
        qr::svg(&page_url(
            std::net::Ipv4Addr::new(192, 168, 178, 20),
            DEFAULT_PORT,
            Some(&offer)
        ))
        .is_some()
    );
    let phone = phone_for(&offer, NOW_MS, None);
    let (_, device) = hub.pair(&phone.request, NOW_MS, "Mac").unwrap();
    let registration = hub.relay_registration(NOW).unwrap().unwrap();
    assert_eq!(registration.origin, DEFAULT_REMOTE_RELAY);
    assert_eq!(registration.grants.len(), 1);
    assert_eq!(
        hub.remote_settings(),
        RemoteSettings {
            enabled: true,
            relay: None,
            active: Some(DEFAULT_REMOTE_RELAY.to_owned())
        }
    );
    // The last phone gone: local network only, nothing registered.
    hub.remove_device(&device.id).unwrap();
    hub.apply_remote(NOW, false).unwrap();
    assert!(hub.relay_registration(NOW).unwrap().is_none());
}

#[test]
fn the_switch_and_the_address_apply_at_once() {
    let (_dir, _secrets, hub, key, device) = paired();
    let changes = hub.subscribe();
    hub.set_remote(true, None, NOW).unwrap();
    assert!(changes.has_changed().unwrap());
    let grant = hub.relay_grant(&device, NOW).unwrap();
    assert_eq!(grant.relay_origin, DEFAULT_REMOTE_RELAY);
    // Off: local network only; the relay op is refused, the phone keeps using the Wi-Fi.
    hub.set_remote(false, None, NOW).unwrap();
    assert!(hub.relay_registration(NOW).unwrap().is_none());
    assert!(hub.relay_grant(&device, NOW).is_err());
    assert!(!hub.remote_settings().enabled);
    assert!(hub.start_pairing(NOW).unwrap().cid.is_none());
    hub.cancel_pairing();
    // On again at the same relay: the same computer id and the phone's grant still hold.
    hub.set_remote(true, Some(DEFAULT_REMOTE_RELAY), NOW)
        .unwrap();
    assert_eq!(hub.remote_settings().relay, None);
    assert_eq!(hub.relay_grant(&device, NOW + 1).unwrap(), grant);
    // Another relay: another registration, the old grant is gone.
    hub.set_remote(true, Some(" https://relay.example.org/ "), NOW)
        .unwrap();
    let settings = hub.remote_settings();
    assert_eq!(settings.relay.as_deref(), Some("https://relay.example.org"));
    assert_eq!(
        settings.active.as_deref(),
        Some("https://relay.example.org")
    );
    let other = hub.relay_grant(&device, NOW).unwrap();
    assert_ne!(other.cid, grant.cid);
    assert!(
        hub.relay_registration(NOW).unwrap().unwrap().grants[0].accepts(
            &device,
            &other.bearer(&key).unwrap(),
            NOW
        )
    );
    // An invalid address changes nothing.
    assert!(matches!(
        hub.set_remote(true, Some("http://relay.example.org"), NOW),
        Err(MobileError::Malformed)
    ));
    assert_eq!(hub.remote_settings(), settings);
}

#[test]
fn remote_addresses_are_https_origins_or_this_machine() {
    assert_eq!(
        remote_address("https://relay.example/").unwrap(),
        "https://relay.example"
    );
    assert_eq!(
        remote_address("https://relay.example:8443").unwrap(),
        "https://relay.example:8443"
    );
    for local in [
        "http://127.0.0.1:8091",
        "http://localhost:8091",
        "http://[::1]:8091",
    ] {
        assert_eq!(remote_address(local).unwrap(), local);
    }
    for bad in [
        "http://relay.example",
        "https://relay.example/v1",
        "https://user@relay.example",
        "https://relay.example/?a=1",
        "ftp://relay.example",
        "relay.example",
    ] {
        assert!(remote_address(bad).is_err(), "{bad}");
    }
}
