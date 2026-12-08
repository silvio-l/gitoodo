//! End to end (#1897): a phone app registers at a local relay, the desktop's code
//! (`gitoodo_core::mobile::push::deliver`) sends through it, and the mocked push services get a
//! push whose content only the phone's device key opens.

#![expect(clippy::unwrap_used, reason = "test helper, a panic is the failure")]

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use gitoodo_core::mobile::crypto::Key;
use gitoodo_core::mobile::push::{self, PushItem, PushKind, PushNotice};
use gitoodo_core::mobile::{MobileHub, key_account};
use gitoodo_core::secrets::{MemoryStore, SecretStore as _, Token};
use gitoodo_core::store::mobile::{
    MobileRegistry, PairedDevice, PushEnv, PushPlatform, PushTarget, save_mobile,
};
use gitoodo_push_relay::apns::ApnsConfig;
use gitoodo_push_relay::config::{self, Config};
use gitoodo_push_relay::fcm::{FcmConfig, ServiceAccount};
use gitoodo_push_relay::limit::Quotas;
use gitoodo_push_relay::{Relay, http};
use ring::signature::{self, ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair as _};
use std::sync::Arc;
use wiremock::matchers::{method, path, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

const APNS_TOKEN: &str = "0a1b2c3d4e5f";
const FCM_TOKEN: &str = "fcm-token:42";

/// A P-256 push key and its public half, as Apple hands out a `.p8`.
fn push_key() -> (String, Vec<u8>) {
    let rng = ring::rand::SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
    let pair =
        EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref(), &rng).unwrap();
    let pem = gitoodo_push_relay::jwt::pkcs8_pem(pkcs8.as_ref());
    (pem, pair.public_key().as_ref().to_vec())
}

/// Starts a relay on a free local port in front of `services`; returns its address.
/// A throwaway RSA key for the FCM service account, made at run time (no key in the tree).
fn rsa_pem() -> String {
    use aws_lc_rs::encoding::AsDer;
    let key = aws_lc_rs::rsa::KeyPair::generate(aws_lc_rs::rsa::KeySize::Rsa2048).unwrap();
    gitoodo_push_relay::jwt::pkcs8_pem(key.as_der().unwrap().as_ref())
}

async fn start_relay(services: &MockServer, key_pem: String) -> String {
    let relay = Relay::new(Config {
        listen: config::DEFAULT_LISTEN.parse().unwrap(),
        secret: b"e2e-secret-e2e-secret-e2e-secret".to_vec(),
        trust_proxy: false,
        apns: Some(ApnsConfig {
            key_pem,
            key_id: "KEYID".into(),
            team_id: "TEAMID".into(),
            topic: "app.example".into(),
            production_url: format!("{}/apns", services.uri()),
            sandbox_url: format!("{}/apns-sandbox", services.uri()),
        }),
        fcm: Some(FcmConfig {
            account: ServiceAccount {
                project_id: "proj".into(),
                client_email: "relay@proj.example".into(),
                private_key: rsa_pem(),
                token_uri: format!("{}/token", services.uri()),
            },
            api_url: format!("{}/fcm", services.uri()),
        }),
        quotas: Quotas::default(),
    })
    .unwrap();
    let listener = http::listen("127.0.0.1:0".parse().unwrap()).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (stop, stop_rx) = tokio::sync::watch::channel(false);
    tokio::spawn(async move {
        http::serve(listener, Arc::new(relay), stop_rx).await;
    });
    // The relay runs for the rest of the test process.
    std::mem::forget(stop);
    format!("http://{addr}")
}

/// What a phone app does: registers its token and gets the relay's grant.
async fn register(relay: &str, platform: &str, env: &str, token: &str) -> String {
    let reply: serde_json::Value = reqwest::Client::new()
        .post(format!("{relay}/v1/register"))
        .json(&serde_json::json!({ "v": 1, "platform": platform, "env": env, "token": token }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    reply["grant"].as_str().unwrap().to_owned()
}

fn device(id: &str, target: PushTarget, preview: bool) -> PairedDevice {
    PairedDevice {
        id: id.into(),
        name: id.into(),
        paired_at: 1,
        last_seen: 1,
        push: Some(target),
        push_enabled: true,
        push_preview: preview,
    }
}

#[tokio::test]
async fn desktop_pushes_through_a_local_relay_to_both_services() {
    let services = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(format!("/apns-sandbox/3/device/{APNS_TOKEN}")))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&services)
        .await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "access_token": "AT" })),
        )
        .mount(&services)
        .await;
    Mock::given(method("POST"))
        .and(path_regex("^/fcm/v1/projects/proj/messages:send$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
        .expect(1)
        .mount(&services)
        .await;
    let (key_pem, push_public) = push_key();
    let relay = start_relay(&services, key_pem).await;

    // Two phones: an iPhone with previews, an Android phone with content-free pushes, and a
    // third whose grant came from another relay.
    let iphone = PushTarget {
        platform: PushPlatform::Apns,
        env: PushEnv::Sandbox,
        token: APNS_TOKEN.into(),
        grant: register(&relay, "apns", "sandbox", APNS_TOKEN).await,
    };
    let android = PushTarget {
        platform: PushPlatform::Fcm,
        env: PushEnv::Production,
        token: FCM_TOKEN.into(),
        grant: register(&relay, "fcm", "production", FCM_TOKEN).await,
    };
    let stranger = PushTarget {
        grant: "c29tZS1vdGhlci1yZWxheQ".into(),
        ..iphone.clone()
    };
    let dir = tempfile::tempdir().unwrap();
    save_mobile(
        dir.path(),
        &MobileRegistry {
            port: None,
            devices: vec![
                device("iphone", iphone, true),
                device("android", android, false),
                device("stranger", stranger, true),
            ],
            push_relay: Some(relay.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    let secrets = Arc::new(MemoryStore::new());
    let device_key = Key::from_bytes([9; 32]);
    for id in ["iphone", "android", "stranger"] {
        secrets
            .set(&key_account(id), &Token::new(device_key.to_text().as_str()))
            .unwrap();
    }
    let hub = MobileHub::load(dir.path().to_path_buf(), secrets).unwrap();
    assert_eq!(hub.relay(), relay);

    let notice = PushNotice {
        kind: PushKind::Question,
        account: "acc-1".into(),
        item: Some(PushItem {
            repo: "owner/secret-repo".into(),
            number: 12,
            title: "Which database should we use?".into(),
        }),
        count: 1,
        waiting: None,
    };
    assert_eq!(push::deliver(&hub, &notice, 1_800_000_000).await, 2);

    // The relay refused the foreign grant: the desktop forgot that target.
    let devices = hub.devices();
    let by_id = |id: &str| devices.iter().find(|d| d.id == id).unwrap();
    assert!(by_id("stranger").push.is_none());
    assert!(by_id("iphone").push.is_some() && by_id("android").push.is_some());

    let requests = services.received_requests().await.unwrap();
    for request in &requests {
        let body = String::from_utf8_lossy(&request.body);
        assert!(
            !body.contains("secret-repo") && !body.contains("database") && !body.contains("acc-1"),
            "the push services see no content: {body}"
        );
    }

    // APNs: signed with the push key, and the phone opens the content with its device key.
    let apns = requests
        .iter()
        .find(|r| r.url.path().starts_with("/apns-sandbox/"))
        .unwrap();
    let bearer = apns.headers["authorization"].to_str().unwrap();
    let jwt = bearer.strip_prefix("bearer ").unwrap();
    let (input, sig) = jwt.rsplit_once('.').unwrap();
    signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, &push_public)
        .verify(input.as_bytes(), &URL_SAFE_NO_PAD.decode(sig).unwrap())
        .unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&apns.body).unwrap();
    let sealed = payload["gitoodo"]["c"].as_str().unwrap();
    let content = push::open_content(&device_key, "iphone", sealed).unwrap();
    assert_eq!(content.repo.as_deref(), Some("owner/secret-repo"));
    assert_eq!(content.number, Some(12));
    assert_eq!(
        content.title.as_deref(),
        Some("Which database should we use?")
    );
    assert_eq!(content.ts, 1_800_000_000);

    // FCM: the content-free push carries the kind only.
    let fcm = requests
        .iter()
        .find(|r| r.url.path().starts_with("/fcm/"))
        .unwrap();
    let message: serde_json::Value = serde_json::from_slice(&fcm.body).unwrap();
    assert_eq!(message["message"]["token"], FCM_TOKEN);
    assert_eq!(
        message["message"]["data"],
        serde_json::json!({ "gitoodo": "1", "k": "question" })
    );
}
