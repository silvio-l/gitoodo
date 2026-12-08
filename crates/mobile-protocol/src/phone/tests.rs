use super::*;
use crate::crypto::HostSecret;
use crate::crypto::tests::{VECTOR_HOST, VECTOR_PHONE, VECTOR_SHARED, VECTOR_TOKEN};

const NOW_MS: i64 = 1_800_000_000_000;

fn offer(host: &HostSecret, expiry_secs: i64) -> PairingOffer {
    PairingOffer {
        v: VERSION,
        m: Some(MIN_PEER),
        k: crypto::encode(host.public()),
        t: crypto::encode(host.token()),
        x: expiry_secs,
        r: None,
        relay_origin: None,
        cid: None,
    }
}

fn link_text(address: &str, offer: &PairingOffer) -> String {
    format!("http://{address}/#{}", offer.fragment())
}

/// The vector of `crypto.rs` as a paired phone (`src/mobile/crypto.test.ts` checks the same).
fn vector_paired() -> Paired {
    Paired {
        base: "http://192.168.1.20:47823".into(),
        device: "dev".into(),
        host: "Mac".into(),
        grant: None,
        key: crypto::device_key(&VECTOR_SHARED, &VECTOR_TOKEN, &VECTOR_PHONE, &VECTOR_HOST)
            .unwrap(),
    }
}

#[test]
fn reads_the_code_the_desktop_shows() {
    let host = HostSecret::generate().unwrap();
    let offer = offer(&host, NOW_MS / 1000 + 600);
    let link = read_link(&format!("  {}\n", link_text("192.168.1.20:47823", &offer))).unwrap();
    assert_eq!(link.base, "http://192.168.1.20:47823");
    assert_eq!(link.offer, offer);
    // Without the slash before the fragment, and on this device (the simulator's desktop).
    let plain = format!("http://127.0.0.1:1234#{}", offer.fragment());
    assert_eq!(read_link(&plain).unwrap().base, "http://127.0.0.1:1234");
}

#[test]
fn refuses_what_is_no_pairing_code_of_the_local_network() {
    let host = HostSecret::generate().unwrap();
    let offer = offer(&host, NOW_MS / 1000 + 600);
    let code = |text: &str| read_link(text).unwrap_err().category;
    for text in [
        String::new(),
        "hello".to_owned(),
        format!("https://192.168.1.20:47823/#{}", offer.fragment()),
        // A host on the internet, a name, no port, port 0.
        link_text("8.8.8.8:47823", &offer),
        link_text("example.com:47823", &offer),
        link_text("192.168.1.20", &offer),
        link_text("192.168.1.20:0", &offer),
        "http://192.168.1.20:47823/".to_owned(),
        "http://192.168.1.20:47823/#pair=***".to_owned(),
        format!("http://192.168.1.20:47823/#pair={}", crypto::encode(b"{}")),
    ] {
        assert_eq!(code(&text), "code", "{text}");
    }
    let short_key = PairingOffer {
        k: crypto::encode(&[1; 8]),
        ..offer.clone()
    };
    assert_eq!(code(&link_text("10.0.0.2:80", &short_key)), "code");
    // A desktop that serves only newer phones, one older than this app talks to.
    let newer_only = PairingOffer {
        v: VERSION + 1,
        m: Some(VERSION + 1),
        ..offer.clone()
    };
    assert_eq!(code(&link_text("10.0.0.2:80", &newer_only)), "outdated");
    let too_old = PairingOffer {
        v: MIN_PEER - 1,
        m: None,
        ..offer
    };
    assert_eq!(
        code(&link_text("10.0.0.2:80", &too_old)),
        "desktop_outdated"
    );
}

/// The code of a desktop of another version inside the window pairs, in the version both speak.
#[test]
fn pairs_with_a_desktop_of_another_version_inside_the_window() {
    let host = HostSecret::generate().unwrap();
    let base = offer(&host, NOW_MS / 1000 + 600);
    // A newer desktop that still serves this app, and one before the window, which sends no
    // range and takes only its own version.
    for (desktop, min, spoken) in [
        (VERSION + 1, Some(MIN_PEER), VERSION),
        (2, None, 2),
        (VERSION, None, VERSION),
    ] {
        let offer = PairingOffer {
            v: desktop,
            m: min,
            ..base.clone()
        };
        let link = read_link(&link_text("192.168.1.20:47823", &offer)).unwrap();
        let start = start_pairing(&link.offer, "x", NOW_MS).unwrap();
        assert_eq!(start.body["v"], spoken, "desktop {desktop}");
        assert_eq!(start.body["m"], MIN_PEER);
    }
    // The QR code of a desktop before the window carries no `m` and still reads.
    let json = serde_json::json!({ "v": 2, "k": base.k, "t": base.t, "x": base.x, "new": 1 });
    let text = format!(
        "http://10.0.0.2:80/#pair={}",
        crypto::encode(json.to_string().as_bytes())
    );
    assert_eq!(read_link(&text).unwrap().offer.m, None);
}

#[test]
fn a_version_refusal_steps_down_only_for_a_desktop_before_the_window() {
    let bare = Refusal::new("outdated");
    assert_eq!(step_down(&bare, VERSION), Some(VERSION - 1));
    assert_eq!(step_down(&bare, MIN_PEER), None);
    // A desktop since the window names its range: its refusal stands.
    let ranged = refusal_of(Some(&serde_json::json!({
        "error": "outdated", "protocol": { "version": 9, "min": 7 }
    })));
    assert_eq!(
        ranged.data,
        Some(serde_json::json!({ "protocol": { "version": 9, "min": 7 } }))
    );
    assert_eq!(step_down(&ranged, VERSION), None);
    assert_eq!(final_refusal(ranged.clone()), ranged);
    assert_eq!(step_down(&Refusal::new("clock"), VERSION), None);
    // Out of versions to step down to: the desktop is the older one.
    assert_eq!(final_refusal(bare).category, "desktop_outdated");
    assert_eq!(
        refusal_of(Some(
            &serde_json::json!({ "error": "outdated", "protocol": "x" })
        ))
        .data,
        None
    );
}

#[test]
fn pairing_agrees_with_the_desktop_on_one_key() {
    let host = HostSecret::generate().unwrap();
    let offer = offer(&host, NOW_MS / 1000 + 600);
    let start = start_pairing(&offer, "iPhone · App", NOW_MS).unwrap();
    let body = start.body.clone();
    assert_eq!(body["v"], VERSION);
    let public = crypto::decode(body["p"].as_str().unwrap()).unwrap();
    let proof = crypto::decode(body["h"].as_str().unwrap()).unwrap();
    assert!(host.verify_proof(&public, &proof));
    let key = host.agree(&public).unwrap();
    let hello: serde_json::Value =
        serde_json::from_slice(&crypto::open(&key, AAD_PAIR, body["c"].as_str().unwrap()).unwrap())
            .unwrap();
    assert_eq!(
        hello,
        serde_json::json!({ "name": "iPhone · App", "ts": NOW_MS })
    );

    let welcome = crypto::seal(&key, AAD_PAIRED, br#"{"device":"d1","host":"Mac"}"#).unwrap();
    let paired = finish_pairing(
        start,
        "http://192.168.1.20:47823",
        &serde_json::json!({ "c": welcome }),
    )
    .unwrap();
    assert_eq!(paired.device, "d1");
    assert_eq!(paired.host, "Mac");
    assert_eq!(paired.base, "http://192.168.1.20:47823");
    assert_eq!(paired.key, key);
}

#[test]
fn pairing_refuses_an_expired_offer_and_a_foreign_welcome() {
    let host = HostSecret::generate().unwrap();
    let expired = offer(&host, NOW_MS / 1000);
    assert_eq!(
        start_pairing(&expired, "x", NOW_MS).unwrap_err().category,
        "expired"
    );
    let start = start_pairing(&offer(&host, NOW_MS / 1000 + 1), "x", NOW_MS).unwrap();
    let foreign = crypto::seal(&Key::from_bytes([8; 32]), AAD_PAIRED, b"{}").unwrap();
    let refused = finish_pairing(
        start,
        "http://10.0.0.2:80",
        &serde_json::json!({ "c": foreign }),
    );
    assert_eq!(refused.unwrap_err().category, "malformed");
}

#[test]
fn a_call_is_sealed_for_the_device_and_its_reply_must_name_it() {
    let paired = vector_paired();
    let args = serde_json::json!({ "since": null });
    let body = seal_call(&paired, "call-1", NOW_MS, "sync", &args).unwrap();
    assert_eq!(body["v"], VERSION);
    assert_eq!(body["d"], "dev");
    let opened: serde_json::Value = serde_json::from_slice(
        &crypto::open(&paired.key, &aad_call("dev"), body["c"].as_str().unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(
        opened,
        serde_json::json!({ "id": "call-1", "ts": NOW_MS, "op": "sync", "args": args })
    );
    let questions = seal_call(&paired, "c", NOW_MS, "questions", &serde_json::Value::Null).unwrap();
    let opened: serde_json::Value = serde_json::from_slice(
        &crypto::open(
            &paired.key,
            &aad_call("dev"),
            questions["c"].as_str().unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(opened.get("args").is_none());
    assert_eq!(
        seal_call(&paired, "c", NOW_MS, "settings", &args)
            .unwrap_err()
            .category,
        "malformed"
    );

    let reply = |plain: &str| serde_json::json!({ "c": crypto::seal(&paired.key, &aad_reply("dev"), plain.as_bytes()).unwrap() });
    let ok = reply(r#"{"re":"call-1","ok":true,"data":{"version":"v1"}}"#);
    assert_eq!(
        open_reply(&paired, "call-1", &ok).unwrap(),
        serde_json::json!({ "version": "v1" })
    );
    assert_eq!(
        open_reply(&paired, "call-2", &ok).unwrap_err().category,
        "malformed"
    );
    let already = reply(
        r#"{"re":"call-1","ok":false,"error":"already_answered","data":{"by":{"via":"computer"}}}"#,
    );
    assert_eq!(
        open_reply(&paired, "call-1", &already).unwrap_err(),
        Refusal {
            category: "already_answered".into(),
            data: Some(serde_json::json!({ "by": { "via": "computer" } })),
        }
    );
    let foreign = Paired {
        key: Key::from_bytes([8; 32]),
        ..paired.clone()
    };
    assert_eq!(
        open_reply(&foreign, "call-1", &ok).unwrap_err().category,
        "unpaired"
    );
    assert_eq!(
        open_reply(&paired, "call-1", &serde_json::json!({}))
            .unwrap_err()
            .category,
        "malformed"
    );
}

/// Shared with `src/mobile/crypto.test.ts`: the vector's key opens the same reply on both sides.
#[test]
fn reply_vector_matches_the_phone_page() {
    let paired = vector_paired();
    let sealed = crypto::seal_with(
        &paired.key,
        [3; 12],
        &aad_reply("dev"),
        br#"{"re":"r","ok":true,"data":1}"#,
    )
    .unwrap();
    assert_eq!(sealed, REPLY_VECTOR);
    let reply = serde_json::json!({ "c": REPLY_VECTOR });
    assert_eq!(
        open_reply(&paired, "r", &reply).unwrap(),
        serde_json::json!(1)
    );
}

const REPLY_VECTOR: &str =
    "AwMDAwMDAwMDAwMD6C1dAg2HsP4CZsfqUncyXycSaS0KkyczRa8FP9G9uZHYMygIBRM5jfdRp-85";

#[test]
fn the_stored_form_keeps_everything_and_debug_hides_the_key() {
    let paired = vector_paired();
    let secret = paired.to_secret();
    assert!(secret.contains("Qv-lIkydLnpdk-H4o4Y1zzE3t62-3hWvvBMp0l48ZiI"));
    assert_eq!(Paired::from_secret(&secret).unwrap(), paired);
    assert!(!format!("{paired:?}").contains("Qv-l"));
    assert!(Paired::from_secret("{}").is_err());
    let granted = Paired {
        grant: Some(crate::relay::Grant {
            relay_origin: "https://relay.example".into(),
            cid: "cid".into(),
            salt: "salt".into(),
            expires: 9,
        }),
        ..paired.clone()
    };
    assert_eq!(Paired::from_secret(&granted.to_secret()).unwrap(), granted);
}

/// What an app before remote access stored still reads, without a grant.
#[test]
fn a_pairing_stored_before_remote_access_still_reads() {
    let old = format!(
        r#"{{"base":"http://desk.local:47823","device":"dev","host":"Mac","key":"{}"}}"#,
        crypto::encode(&[7; 32])
    );
    let paired = Paired::from_secret(&old).unwrap();
    assert_eq!(paired.grant, None);
    assert_eq!(paired.device, "dev");
}

#[test]
fn an_http_refusal_names_its_category() {
    let body = serde_json::json!({ "error": "clock" });
    assert_eq!(refusal_of(Some(&body)).category, "clock");
    assert_eq!(refusal_of(None).category, "network");
    assert_eq!(
        refusal_of(Some(&serde_json::json!("x"))).category,
        "network"
    );
}

/// The push half of the app gets the device id and key, nothing else, and opens what the desktop
/// sealed for this device only.
#[test]
fn opens_a_push_sealed_for_this_device_only() {
    let paired = vector_paired();
    let secret: serde_json::Value = serde_json::from_str(&paired.push_secret()).unwrap();
    assert_eq!(secret["device"], "dev");
    assert_eq!(
        secret["key"].as_str().unwrap(),
        paired.key.to_text().as_str()
    );
    assert_eq!(
        secret.as_object().unwrap().len(),
        2,
        "no address, no desktop name"
    );

    let content = serde_json::json!({ "v": 1, "kind": "question", "account": "a", "count": 1 });
    let sealed = crypto::seal(
        &paired.key,
        &crate::aad_push("dev"),
        content.to_string().as_bytes(),
    )
    .unwrap();
    assert_eq!(paired.open_push(&sealed).unwrap(), content);
    let other = crypto::seal(
        &paired.key,
        &crate::aad_push("another"),
        content.to_string().as_bytes(),
    )
    .unwrap();
    assert_eq!(paired.open_push(&other).unwrap_err().category, "malformed");
}
