use super::*;

/// Shared vector with `src/mobile/crypto.test.ts`: the same inputs give the same proof,
/// device key and sealed message on the phone (`device_key` in `vectors/crypto.json`).
pub(crate) const VECTOR_SHARED: [u8; 32] = [7; 32];
pub(crate) const VECTOR_TOKEN: [u8; 16] = [9; 16];
pub(crate) const VECTOR_PHONE: [u8; 32] = [1; 32];
pub(crate) const VECTOR_HOST: [u8; 32] = [2; 32];

/// The vectors every backend is checked against (CryptoKit's in `src-mobile/ios/Tests`).
pub(crate) fn vectors() -> serde_json::Value {
    serde_json::from_str(include_str!("../../vectors/crypto.json")).unwrap()
}

fn bytes(value: &serde_json::Value) -> Vec<u8> {
    decode(value.as_str().unwrap()).unwrap()
}

fn array(value: &serde_json::Value) -> [u8; 32] {
    bytes(value).try_into().unwrap()
}

fn text(value: &serde_json::Value) -> &[u8] {
    value.as_str().unwrap().as_bytes()
}

/// RFC 7748's X25519, which `ring` computes only with a key of its own.
fn reference_x25519(private: [u8; 32], peer: [u8; 32]) -> [u8; 32] {
    let secret = x25519_dalek::StaticSecret::from(private);
    *secret
        .diffie_hellman(&x25519_dalek::PublicKey::from(peer))
        .as_bytes()
}

fn reference_public(private: [u8; 32]) -> [u8; 32] {
    *x25519_dalek::PublicKey::from(&x25519_dalek::StaticSecret::from(private)).as_bytes()
}

#[test]
fn vector_matches_the_phone_side() {
    assert_eq!(
        encode(&pairing_proof(&VECTOR_TOKEN, &VECTOR_PHONE).unwrap()),
        "lGzdXQ5BTsPR46wt6kWhIoRXtcVEjCcCwzGuki0tBTQ"
    );
    let key = device_key(&VECTOR_SHARED, &VECTOR_TOKEN, &VECTOR_PHONE, &VECTOR_HOST).unwrap();
    assert_eq!(
        key.to_text().as_str(),
        "Qv-lIkydLnpdk-H4o4Y1zzE3t62-3hWvvBMp0l48ZiI"
    );
    let sealed = seal_with(&key, [3; NONCE_LEN], b"aad", b"hello").unwrap();
    assert_eq!(sealed, "AwMDAwMDAwMDAwMD-2pDC0C7x-KJcrFY-fuio140-xT-");
    assert_eq!(open(&key, b"aad", &sealed).unwrap().as_slice(), b"hello");
    let v = vectors();
    assert_eq!(
        v["device_key"]["derived"],
        "Qv-lIkydLnpdk-H4o4Y1zzE3t62-3hWvvBMp0l48ZiI"
    );
    assert_eq!(
        v["device_key"]["proof"],
        "lGzdXQ5BTsPR46wt6kWhIoRXtcVEjCcCwzGuki0tBTQ"
    );
}

#[test]
fn x25519_vectors_hold_and_ring_agrees_with_them() {
    let v = vectors();
    for key in v["x25519"]["keys"].as_array().unwrap() {
        assert_eq!(
            reference_public(array(&key["private"])),
            array(&key["public"])
        );
    }
    for agreement in v["x25519"]["agreements"].as_array().unwrap() {
        let private = array(&agreement["private"]);
        let peer = array(&agreement["peer"]);
        assert_eq!(reference_x25519(private, peer), array(&agreement["shared"]));
        // The backend's own one-time key agrees with the vector's key on one secret.
        let ours = backend().unwrap().x25519().unwrap();
        let public = ours.public();
        assert_eq!(
            *ours.agree(&reference_public(private)).unwrap(),
            reference_x25519(private, public)
        );
    }
    for refused in v["x25519"]["refused"].as_array().unwrap() {
        let ours = backend().unwrap().x25519().unwrap();
        assert_eq!(
            ours.agree(&bytes(&refused["peer"])).err(),
            Some(CryptoError::Malformed),
            "{}",
            refused["name"]
        );
    }
}

#[test]
fn pairing_vector_holds_on_both_ends() {
    let v = vectors();
    let p = &v["pairing"];
    let (phone_private, phone_public) = (array(&p["phone_private"]), bytes(&p["phone_public"]));
    let (host_private, host_public) = (array(&p["host_private"]), bytes(&p["host_public"]));
    let token = bytes(&p["code"]);
    let shared = array(&p["shared"]);
    assert_eq!(
        reference_x25519(phone_private, array(&p["host_public"])),
        shared
    );
    assert_eq!(
        reference_x25519(host_private, array(&p["phone_public"])),
        shared
    );
    assert_eq!(
        pairing_proof(&token, &phone_public).unwrap(),
        array(&p["proof"])
    );
    let key = device_key(&shared, &token, &phone_public, &host_public).unwrap();
    assert_eq!(key.expose().as_slice(), bytes(&p["derived"]));
    // The phone's key comes first in `info`: swapped, the key differs.
    assert_ne!(
        device_key(&shared, &token, &host_public, &phone_public).unwrap(),
        key
    );
}

#[test]
fn hash_vectors_hold() {
    let v = vectors();
    let backend = backend().unwrap();
    for case in v["hkdf"].as_array().unwrap() {
        let okm = bytes(&case["okm"]);
        let mut out = vec![0; okm.len()];
        backend
            .hkdf_sha256(
                &bytes(&case["ikm"]),
                &bytes(&case["salt"]),
                &bytes(&case["info"]),
                &mut out,
            )
            .unwrap();
        assert_eq!(out, okm, "{}", case["name"]);
    }
    // HKDF-SHA256 gives at most 255 blocks.
    let mut too_long = vec![0; 255 * 32 + 1];
    assert_eq!(
        backend.hkdf_sha256(b"ikm", b"salt", b"info", &mut too_long),
        Err(CryptoError::Malformed)
    );
    for case in v["sha256"].as_array().unwrap() {
        assert_eq!(
            sha256(&bytes(&case["data"])).unwrap().to_vec(),
            bytes(&case["digest"])
        );
    }
    for case in v["hmac"].as_array().unwrap() {
        assert_eq!(
            hmac_sha256(&bytes(&case["material"]), &bytes(&case["message"]))
                .unwrap()
                .to_vec(),
            bytes(&case["mac"])
        );
    }
}

#[test]
fn message_vectors_hold_in_both_directions() {
    let v = vectors();
    let m = &v["messages"];
    let key = Key::from_text(m["derived"].as_str().unwrap()).unwrap();
    assert_eq!(m["derived"], v["pairing"]["derived"]);
    for case in m["sealed"].as_array().unwrap() {
        let nonce: [u8; NONCE_LEN] = bytes(&case["nonce"]).try_into().unwrap();
        let (aad, plain) = (text(&case["aad"]), text(&case["plain"]));
        assert_eq!(
            seal_with(&key, nonce, aad, plain).unwrap(),
            case["sealed"].as_str().unwrap(),
            "{}",
            case["name"]
        );
        assert_eq!(
            open(&key, aad, case["sealed"].as_str().unwrap())
                .unwrap()
                .as_slice(),
            plain
        );
    }
    for case in m["tampered"].as_array().unwrap() {
        let key = case["derived"]
            .as_str()
            .map_or_else(|| key.clone(), |k| Key::from_text(k).unwrap());
        let expected = match case["error"].as_str().unwrap() {
            "rejected" => CryptoError::Rejected,
            "malformed" => CryptoError::Malformed,
            other => panic!("unknown error {other}"),
        };
        assert_eq!(
            open(&key, text(&case["aad"]), case["sealed"].as_str().unwrap()),
            Err(expected),
            "{}",
            case["name"]
        );
    }
}

#[test]
fn seal_and_open_round_trip_and_reject_tampering() {
    let key = Key::from_bytes([5; 32]);
    let sealed = seal(&key, b"a", b"secret answer").unwrap();
    assert_eq!(
        open(&key, b"a", &sealed).unwrap().as_slice(),
        b"secret answer"
    );
    assert_eq!(open(&key, b"b", &sealed), Err(CryptoError::Rejected));
    assert_eq!(
        open(&Key::from_bytes([6; 32]), b"a", &sealed),
        Err(CryptoError::Rejected)
    );
    let mut bytes = decode(&sealed).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    assert_eq!(
        open(&key, b"a", &encode(&bytes)),
        Err(CryptoError::Rejected)
    );
    assert_eq!(open(&key, b"a", "AAAA"), Err(CryptoError::Malformed));
    assert_eq!(open(&key, b"a", "not base64!"), Err(CryptoError::Malformed));
    // Two seals of the same message differ by their random nonce.
    assert_ne!(
        seal(&key, b"a", b"x").unwrap(),
        seal(&key, b"a", b"x").unwrap()
    );
}

#[test]
fn pairing_agrees_on_one_key_and_checks_the_proof() {
    let host = HostSecret::generate().unwrap();
    let phone = x25519().unwrap();
    let phone_public = phone.public();
    let token = *host.token();
    let host_public = *host.public();
    assert!(host.verify_proof(
        &phone_public,
        &pairing_proof(&token, &phone_public).unwrap()
    ));
    assert!(!host.verify_proof(
        &phone_public,
        &pairing_proof(&[0; 16], &phone_public).unwrap()
    ));
    assert!(!host.verify_proof(&[0; 32], &pairing_proof(&token, &phone_public).unwrap()));
    assert!(!host.verify_proof(&phone_public, &[]));
    let shared = phone.agree(&host_public).unwrap();
    let phone_key = device_key(shared.as_ref(), &token, &phone_public, &host_public).unwrap();
    assert_eq!(host.agree(&phone_public).unwrap(), phone_key);
}

#[test]
fn key_text_round_trips_and_debug_hides_it() {
    let key = Key::from_bytes([4; 32]);
    assert_eq!(Key::from_text(&key.to_text()).unwrap(), key);
    assert_eq!(format!("{key:?}"), "Key(***)");
    assert_eq!(Key::from_text("AAAA"), Err(CryptoError::Malformed));
}
