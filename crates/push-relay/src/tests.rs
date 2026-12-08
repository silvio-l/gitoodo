//! The relay against mocked push services.

use super::*;
use crate::apns::ApnsConfig;
use crate::config::Config;
use crate::fcm::{FcmConfig, ServiceAccount};
use limit::Quotas;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair};
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const APNS_TOKEN: &str = "a1b2c3d4";
const FCM_TOKEN: &str = "fcm:TOKEN-1_x";

fn p256_pem() -> String {
    let rng = ring::rand::SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).unwrap();
    jwt::pkcs8_pem(pkcs8.as_ref())
}

/// A throwaway RSA key for the FCM service account, made once per test run (no key in the tree).
fn rsa_pem() -> String {
    static PEM: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PEM.get_or_init(|| {
        use aws_lc_rs::encoding::AsDer;
        let key = aws_lc_rs::rsa::KeyPair::generate(aws_lc_rs::rsa::KeySize::Rsa2048).unwrap();
        jwt::pkcs8_pem(key.as_der().unwrap().as_ref())
    })
    .clone()
}

fn peer() -> IpAddr {
    "203.0.113.5".parse().unwrap()
}

async fn relay_with(server: &MockServer, quotas: Quotas) -> Relay {
    Relay::new(Config {
        listen: config::DEFAULT_LISTEN.parse().unwrap(),
        secret: b"0123456789abcdef0123456789abcdef".to_vec(),
        trust_proxy: false,
        apns: Some(ApnsConfig {
            key_pem: p256_pem(),
            key_id: "KID".into(),
            team_id: "TEAM".into(),
            topic: "app.example".into(),
            production_url: format!("{}/prod", server.uri()),
            sandbox_url: format!("{}/sandbox", server.uri()),
        }),
        fcm: Some(FcmConfig {
            account: ServiceAccount {
                project_id: "proj".into(),
                client_email: "relay@proj.example".into(),
                private_key: rsa_pem(),
                token_uri: format!("{}/token", server.uri()),
            },
            api_url: format!("{}/fcm", server.uri()),
        }),
        quotas,
    })
    .unwrap()
}

async fn relay(server: &MockServer) -> Relay {
    relay_with(server, Quotas::default()).await
}

fn post(path: &str, body: &serde_json::Value) -> Request {
    Request {
        method: "POST".into(),
        path: path.into(),
        forwarded: None,
        body: body.to_string().into_bytes(),
    }
}

fn push_body(relay: &Relay, platform: Platform, token: &str) -> serde_json::Value {
    serde_json::json!({
        "v": 1,
        "platform": platform,
        "env": "sandbox",
        "token": token,
        "grant": relay.grant(platform, Env::Sandbox, token),
        "kind": "question",
        "c": "c2VhbGVk",
    })
}

#[tokio::test]
async fn register_grants_a_token_and_push_needs_that_grant() {
    let server = MockServer::start().await;
    let relay = relay(&server).await;
    let reply = relay
        .handle(
            &post(
                "/v1/register",
                &serde_json::json!({ "v": 1, "platform": "apns", "env": "sandbox", "token": APNS_TOKEN }),
            ),
            peer(),
        )
        .await;
    assert_eq!(reply.status, 200);
    let grant = reply.body["grant"].as_str().unwrap().to_owned();
    assert_eq!(grant, relay.grant(Platform::Apns, Env::Sandbox, APNS_TOKEN));

    // The grant binds platform, env and token.
    for (platform, env, token) in [
        ("apns", "production", APNS_TOKEN),
        ("apns", "sandbox", "ffff"),
        ("fcm", "sandbox", APNS_TOKEN),
    ] {
        let body = serde_json::json!({
            "v": 1, "platform": platform, "env": env, "token": token,
            "grant": grant, "kind": "question",
        });
        let reply = relay.handle(&post("/v1/push", &body), peer()).await;
        assert_eq!(reply.status, 403, "{platform} {env} {token}");
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn apns_push_carries_provider_token_topic_and_ciphertext() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(format!("/sandbox/3/device/{APNS_TOKEN}")))
        .and(header("apns-topic", "app.example"))
        .and(header("apns-push-type", "alert"))
        .and(body_partial_json(serde_json::json!({
            "aps": { "mutable-content": 1, "alert": { "loc-key": "GITOODO_PUSH_QUESTION" } },
            "gitoodo": { "v": 1, "k": "question", "c": "c2VhbGVk" },
        })))
        .respond_with(ResponseTemplate::new(200))
        .expect(2)
        .mount(&server)
        .await;
    let relay = relay(&server).await;
    let body = push_body(&relay, Platform::Apns, APNS_TOKEN);
    for _ in 0..2 {
        assert_eq!(
            relay.handle(&post("/v1/push", &body), peer()).await.status,
            202
        );
    }
    let requests = server.received_requests().await.unwrap();
    let bearer = |i: usize| {
        requests[i].headers["authorization"]
            .to_str()
            .unwrap()
            .trim_start_matches("bearer ")
            .to_owned()
    };
    let (head, claims) = jwt::decode_unverified(&bearer(0)).unwrap();
    assert_eq!(
        (head["alg"].as_str(), head["kid"].as_str()),
        (Some("ES256"), Some("KID"))
    );
    assert_eq!(claims["iss"], "TEAM");
    assert_eq!(bearer(0), bearer(1), "the provider token is reused");
}

#[tokio::test]
async fn content_free_push_has_no_ciphertext_and_no_mutable_content() {
    let payload = apns::payload(Kind::Approval, None);
    assert!(payload["aps"].get("mutable-content").is_none());
    assert!(payload["gitoodo"].get("c").is_none());
    assert_eq!(payload["aps"]["alert"]["loc-key"], "GITOODO_PUSH_APPROVAL");
    let message = fcm::message("t", Kind::Approval, None);
    assert!(message["message"]["data"].get("c").is_none());
}

#[tokio::test]
async fn apns_answers_map_to_relay_answers() {
    for (status, body, expected) in [
        (410, serde_json::json!({ "reason": "Unregistered" }), 410),
        (400, serde_json::json!({ "reason": "BadDeviceToken" }), 410),
        (400, serde_json::json!({ "reason": "PayloadTooLarge" }), 502),
        (429, serde_json::json!({ "reason": "TooManyRequests" }), 429),
        (
            403,
            serde_json::json!({ "reason": "ExpiredProviderToken" }),
            502,
        ),
        (500, serde_json::json!({}), 502),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .mount(&server)
            .await;
        let relay = relay(&server).await;
        let reply = relay
            .handle(
                &post("/v1/push", &push_body(&relay, Platform::Apns, APNS_TOKEN)),
                peer(),
            )
            .await;
        assert_eq!(reply.status, expected, "APNs {status}");
    }
}

#[tokio::test]
async fn fcm_push_buys_an_access_token_once_and_sends_data_only() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({ "access_token": "AT", "expires_in": 3600 })),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/fcm/v1/projects/proj/messages:send"))
        .and(header("authorization", "Bearer AT"))
        .and(body_partial_json(serde_json::json!({
            "message": {
                "token": FCM_TOKEN,
                "data": { "gitoodo": "1", "k": "question", "c": "c2VhbGVk" },
                "android": { "priority": "HIGH" },
            }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({ "name": "m" })))
        .expect(2)
        .mount(&server)
        .await;
    let relay = relay(&server).await;
    let body = push_body(&relay, Platform::Fcm, FCM_TOKEN);
    for _ in 0..2 {
        assert_eq!(
            relay.handle(&post("/v1/push", &body), peer()).await.status,
            202
        );
    }
    let requests = server.received_requests().await.unwrap();
    let form = String::from_utf8(requests[0].body.clone()).unwrap();
    let assertion = form.split("assertion=").nth(1).unwrap();
    let (head, claims) = jwt::decode_unverified(assertion).unwrap();
    assert_eq!(head["alg"], "RS256");
    assert_eq!(claims["iss"], "relay@proj.example");
    assert_eq!(
        claims["scope"],
        "https://www.googleapis.com/auth/firebase.messaging"
    );
}

#[tokio::test]
async fn fcm_unregistered_token_is_gone() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!({ "access_token": "AT" })),
        )
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/fcm/v1/projects/proj/messages:send"))
        .respond_with(ResponseTemplate::new(404).set_body_json(serde_json::json!({
            "error": { "status": "NOT_FOUND", "details": [{ "errorCode": "UNREGISTERED" }] }
        })))
        .mount(&server)
        .await;
    let relay = relay(&server).await;
    let reply = relay
        .handle(
            &post("/v1/push", &push_body(&relay, Platform::Fcm, FCM_TOKEN)),
            peer(),
        )
        .await;
    assert_eq!(reply.status, 410);
}

#[tokio::test]
async fn rate_limits_per_phone_and_per_sender() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    let quotas = Quotas {
        window: Duration::from_secs(600),
        register_peer: 1,
        push_peer: 3,
        push_target: 2,
    };
    let relay = relay_with(&server, quotas).await;
    let one = push_body(&relay, Platform::Apns, "aa");
    let two = push_body(&relay, Platform::Apns, "bb");
    assert_eq!(
        relay.handle(&post("/v1/push", &one), peer()).await.status,
        202
    );
    assert_eq!(
        relay.handle(&post("/v1/push", &one), peer()).await.status,
        202
    );
    assert_eq!(
        relay.handle(&post("/v1/push", &one), peer()).await.status,
        429,
        "phone"
    );
    assert_eq!(
        relay.handle(&post("/v1/push", &two), peer()).await.status,
        429,
        "sender"
    );
    let other: IpAddr = "198.51.100.1".parse().unwrap();
    assert_eq!(
        relay.handle(&post("/v1/push", &two), other).await.status,
        202
    );

    let register = serde_json::json!({ "v": 1, "platform": "fcm", "token": "t" });
    assert_eq!(
        relay
            .handle(&post("/v1/register", &register), peer())
            .await
            .status,
        200
    );
    assert_eq!(
        relay
            .handle(&post("/v1/register", &register), peer())
            .await
            .status,
        429
    );
}

#[tokio::test]
async fn malformed_requests_and_missing_platforms_are_refused() {
    let server = MockServer::start().await;
    let relay = relay(&server).await;
    let mut body = push_body(&relay, Platform::Apns, APNS_TOKEN);
    for (field, value) in [
        ("v", serde_json::json!(2)),
        ("token", serde_json::json!("not/hex")),
        ("c", serde_json::json!("has spaces")),
        ("c", serde_json::json!("a".repeat(MAX_SEALED + 1))),
        ("extra", serde_json::json!(1)),
    ] {
        let mut bad = body.clone();
        bad[field] = value;
        let reply = relay.handle(&post("/v1/push", &bad), peer()).await;
        assert_eq!(reply.status, 400, "{field}");
    }
    body["kind"] = "other".into();
    assert_eq!(
        relay.handle(&post("/v1/push", &body), peer()).await.status,
        400
    );

    let only_fcm = Relay::new(Config {
        listen: config::DEFAULT_LISTEN.parse().unwrap(),
        secret: vec![1; 32],
        trust_proxy: false,
        apns: None,
        fcm: Some(FcmConfig {
            account: ServiceAccount {
                project_id: "p".into(),
                client_email: "c".into(),
                private_key: rsa_pem(),
                token_uri: server.uri(),
            },
            api_url: server.uri(),
        }),
        quotas: Quotas::default(),
    })
    .unwrap();
    let register = serde_json::json!({ "v": 1, "platform": "apns", "token": "ab" });
    let reply = only_fcm
        .handle(&post("/v1/register", &register), peer())
        .await;
    assert_eq!(reply.status, 503);
    let health = only_fcm
        .handle(
            &Request {
                method: "GET".into(),
                path: "/health".into(),
                forwarded: None,
                body: vec![],
            },
            peer(),
        )
        .await;
    assert_eq!(
        health.body,
        serde_json::json!({ "v": 1, "apns": false, "fcm": true })
    );
    let get_push = Request {
        method: "GET".into(),
        path: "/v1/push".into(),
        forwarded: None,
        body: vec![],
    };
    assert_eq!(only_fcm.handle(&get_push, peer()).await.status, 405);
}
