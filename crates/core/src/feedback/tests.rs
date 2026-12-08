use super::*;
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const NOW: i64 = 1_800_000_000;

fn message(id: &str) -> Message {
    Message {
        id: id.to_owned(),
        category: Some("problem".to_owned()),
        message: "It crashes.\n\nTechnical details:\nGitoodo 0.1.0".to_owned(),
        email: Some("me@example.com".to_owned()),
        anonymous: false,
        app_version: "0.1.0".to_owned(),
        attachments: vec![],
    }
}

fn config(server: &MockServer) -> RelayConfig {
    RelayConfig::parse(&server.uri(), "gitoodo-test").unwrap()
}

#[test]
fn relay_config_accepts_https_and_loopback_only() {
    assert!(RelayConfig::parse("https://relay.example.org", "gitoodo").is_ok());
    assert!(RelayConfig::parse("http://127.0.0.1:8080", "gitoodo").is_ok());
    for bad in [
        "http://relay.example.org",
        "ftp://relay.example.org",
        "https://user:pw@relay.example.org",
        "https://relay.example.org/?x=1",
        "nonsense",
    ] {
        assert_eq!(
            RelayConfig::parse(bad, "gitoodo"),
            Err(InvalidMessage::RelayUrl),
            "{bad}"
        );
    }
    assert_eq!(
        RelayConfig::parse("https://relay.example.org", "bad sender"),
        Err(InvalidMessage::Sender)
    );
    // The website's senders belong to the contact form, never to the app.
    for web in ["gitoodo-web", "gitoodo-web-test"] {
        assert_eq!(
            RelayConfig::parse("https://relay.example.org", web),
            Err(InvalidMessage::Sender),
            "{web}"
        );
    }
    assert!(RelayConfig::parse("https://relay.example.org", "gitoodo-test").is_ok());
}

#[test]
fn check_refuses_a_body_over_the_relay_byte_limit() {
    let c = RelayConfig::parse("https://relay.example.org", "gitoodo").unwrap();
    let mut m = message("abcdefgh-1");
    // 5000 characters, but four bytes each: within the character limit, over 16 KiB.
    m.message = "\u{1F600}".repeat(MAX_MESSAGE_CHARS);
    assert_eq!(m.validate(), Ok(()));
    assert_eq!(check(&c, &m), Err(InvalidMessage::Body));
    m.message = "\u{4E2D}".repeat(MAX_MESSAGE_CHARS);
    assert_eq!(check(&c, &m), Ok(()));
}

#[test]
fn endpoint_appends_the_versioned_path() {
    let c = RelayConfig::parse("https://relay.example.org/", "gitoodo").unwrap();
    assert_eq!(c.endpoint(), "https://relay.example.org/v1/feedback");
}

#[test]
fn validation_mirrors_the_relay_rules() {
    assert_eq!(message("abcdefgh-1").validate(), Ok(()));
    let mut m = message("short");
    assert_eq!(m.validate(), Err(InvalidMessage::Id));
    m = message("abcdefgh-1");
    m.message = "  ".to_owned();
    assert_eq!(m.validate(), Err(InvalidMessage::Text));
    m.message = "x".repeat(MAX_MESSAGE_CHARS + 1);
    assert_eq!(m.validate(), Err(InvalidMessage::Text));
    m.message = "ä".repeat(MAX_MESSAGE_CHARS);
    assert_eq!(m.validate(), Ok(()));
    m = message("abcdefgh-1");
    m.category = Some("spam".to_owned());
    assert_eq!(m.validate(), Err(InvalidMessage::Category));
    m = message("abcdefgh-1");
    m.email = Some("not-an-address".to_owned());
    assert_eq!(m.validate(), Err(InvalidMessage::Email));
    m = message("abcdefgh-1");
    m.anonymous = true;
    assert_eq!(m.validate(), Err(InvalidMessage::Email));
    m = message("abcdefgh-1");
    m.app_version = "1 0".to_owned();
    assert_eq!(m.validate(), Err(InvalidMessage::Version));
}

#[test]
fn body_carries_the_reply_address_only_when_not_anonymous() {
    let c = RelayConfig::parse("https://relay.example.org", "gitoodo").unwrap();
    let with = request_body(&c, &message("abcdefgh-1"));
    assert_eq!(with["email"], "me@example.com");
    assert_eq!(with["idempotency_key"], "abcdefgh-1");
    assert_eq!(with["sender"], "gitoodo");
    let mut m = message("abcdefgh-1");
    m.anonymous = true;
    m.email = None;
    let without = request_body(&c, &m);
    assert!(without.get("email").is_none());
    assert_eq!(without["anonymous"], true);
    assert!(without.get("website").is_none());
}

#[test]
fn classify_maps_the_relay_contract() {
    let ok = r#"{"reference":"FB-ABCDEFGHIJ"}"#;
    assert_eq!(
        classify(201, None, ok, NOW),
        Outcome::Accepted {
            reference: "FB-ABCDEFGHIJ".to_owned()
        }
    );
    assert_eq!(
        classify(200, None, ok, NOW),
        Outcome::Accepted {
            reference: "FB-ABCDEFGHIJ".to_owned()
        }
    );
    // Success without a reference is not a receipt.
    assert_eq!(
        classify(201, None, "{}", NOW),
        Outcome::Retry { after_secs: None }
    );
    for status in [400, 403, 413, 415] {
        assert_eq!(
            classify(status, None, "", NOW),
            Outcome::Rejected { status }
        );
    }
    assert_eq!(
        classify(429, Some("120"), "", NOW),
        Outcome::Retry {
            after_secs: Some(120)
        }
    );
    assert_eq!(
        classify(503, Some("60"), "", NOW),
        Outcome::Retry {
            after_secs: Some(60)
        }
    );
    assert_eq!(
        classify(500, None, "", NOW),
        Outcome::Retry { after_secs: None }
    );
}

#[test]
fn retry_after_reads_seconds_and_http_dates_and_is_capped() {
    assert_eq!(retry_after(Some("30"), NOW), Some(30));
    assert_eq!(retry_after(Some("-5"), NOW), Some(0));
    assert_eq!(retry_after(Some("999999999"), NOW), Some(MAX_AGE_SECS));
    assert_eq!(retry_after(Some("garbage"), NOW), None);
    assert_eq!(retry_after(None, NOW), None);
    // 2027-01-15 08:00:00 GMT is 1_800_000_000 + 0..; use a date relative to NOW.
    let at = UNIX_EPOCH + Duration::from_secs(u64::try_from(NOW + 90).unwrap());
    let date = httpdate::fmt_http_date(at);
    assert_eq!(retry_after(Some(&date), NOW), Some(90));
}

#[test]
fn backoff_doubles_is_capped_and_respects_retry_after() {
    assert_eq!(backoff_secs(1, None), 30);
    assert_eq!(backoff_secs(2, None), 60);
    assert_eq!(backoff_secs(3, None), 120);
    assert_eq!(backoff_secs(30, None), BACKOFF_CAP_SECS);
    assert_eq!(backoff_secs(1, Some(900)), 900);
    assert_eq!(backoff_secs(5, Some(10)), 480);
}

#[test]
fn cooldown_allows_one_send_per_minute() {
    assert_eq!(cooldown_remaining(None, NOW), 0);
    assert_eq!(cooldown_remaining(Some(NOW), NOW), 60);
    assert_eq!(cooldown_remaining(Some(NOW), NOW + 45), 15);
    assert_eq!(cooldown_remaining(Some(NOW), NOW + 60), 0);
    assert_eq!(cooldown_remaining(Some(NOW + 100), NOW), 60);
}

#[test]
fn outbox_retries_when_due_and_gives_up_after_24_hours() {
    let c = RelayConfig::parse("https://relay.example.org", "gitoodo").unwrap();
    let mut o = Outbox::default();
    o.enqueue(c, message("abcdefgh-1"), None, NOW);
    assert!(o.due(NOW).is_empty());
    assert_eq!(o.due(NOW + 30).len(), 1);

    let retry = Outcome::Retry { after_secs: None };
    assert_eq!(o.record("abcdefgh-1", &retry, NOW + 30), None);
    assert_eq!(o.status("abcdefgh-1"), Some(&Status::Pending));
    // The next attempt waits for the longer backoff.
    assert!(o.due(NOW + 31).is_empty());

    let late = NOW + MAX_AGE_SECS;
    let change = o.record("abcdefgh-1", &retry, late).unwrap();
    assert_eq!(change.status, Status::Expired);
    assert!(o.due(late + 10_000).is_empty());
}

#[test]
fn outbox_expire_marks_old_pending_and_prunes_finished() {
    let c = RelayConfig::parse("https://relay.example.org", "gitoodo").unwrap();
    let mut o = Outbox::default();
    o.enqueue(c, message("abcdefgh-1"), None, NOW);
    assert!(o.expire(NOW + MAX_AGE_SECS - 1).is_empty());
    let changes = o.expire(NOW + MAX_AGE_SECS);
    assert_eq!(changes.len(), 1);
    assert_eq!(o.status("abcdefgh-1"), Some(&Status::Expired));
    o.expire(NOW + MAX_AGE_SECS + KEEP_FINISHED_SECS);
    assert_eq!(o.status("abcdefgh-1"), None);
}

#[test]
fn outbox_delivery_and_refusal_are_final() {
    let c = RelayConfig::parse("https://relay.example.org", "gitoodo").unwrap();
    let mut o = Outbox::default();
    o.enqueue(c.clone(), message("abcdefgh-1"), None, NOW);
    o.enqueue(c, message("abcdefgh-2"), None, NOW);
    let done = Outcome::Accepted {
        reference: "FB-1234567890".to_owned(),
    };
    let change = o.record("abcdefgh-1", &done, NOW + 40).unwrap();
    assert_eq!(
        change.status,
        Status::Delivered {
            reference: "FB-1234567890".to_owned()
        }
    );
    let change = o
        .record("abcdefgh-2", &Outcome::Rejected { status: 400 }, NOW + 40)
        .unwrap();
    assert_eq!(change.status, Status::Rejected);
    assert!(o.due(NOW + 10_000).is_empty());
    // A finished message is not recorded twice.
    assert_eq!(o.record("abcdefgh-1", &done, NOW + 50), None);
}

fn expected_body(id: &str) -> serde_json::Value {
    json!({
        "sender": "gitoodo-test",
        "message": "It crashes.\n\nTechnical details:\nGitoodo 0.1.0",
        "category": "problem",
        "email": "me@example.com",
        "anonymous": false,
        "app_version": "0.1.0",
        "idempotency_key": id,
    })
}

#[tokio::test]
async fn contract_201_yields_the_reference() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v1/feedback"))
        .and(body_json(expected_body("abcdefgh-1")))
        .respond_with(
            ResponseTemplate::new(201).set_body_json(json!({"reference": "FB-ABCDEFGHIJ"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let outcome = post(&config(&server), &message("abcdefgh-1")).await;
    assert_eq!(
        outcome,
        Outcome::Accepted {
            reference: "FB-ABCDEFGHIJ".to_owned()
        }
    );
}

#[tokio::test]
async fn contract_400_is_rejected_not_retried() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error": "invalid_request"})))
        .mount(&server)
        .await;
    assert_eq!(
        post(&config(&server), &message("abcdefgh-1")).await,
        Outcome::Rejected { status: 400 }
    );
}

#[tokio::test]
async fn contract_429_and_503_are_retried_with_retry_after() {
    for (status, secs) in [(429, "120"), (503, "60")] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status).insert_header("Retry-After", secs))
            .mount(&server)
            .await;
        assert_eq!(
            post(&config(&server), &message("abcdefgh-1")).await,
            Outcome::Retry {
                after_secs: Some(secs.parse().unwrap())
            }
        );
    }
}

#[tokio::test]
async fn offline_is_a_transient_retry() {
    // A port nobody listens on: bind, note it, release it.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let c = RelayConfig::parse(&format!("http://127.0.0.1:{port}"), "gitoodo-test").unwrap();
    assert_eq!(
        post(&c, &message("abcdefgh-1")).await,
        Outcome::Retry { after_secs: None }
    );
}

#[tokio::test]
async fn submit_accepts_and_then_enforces_the_cooldown() {
    let dir = tempfile::tempdir().unwrap();
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(201).set_body_json(json!({"reference": "FB-ABCDEFGHIJ"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let store = OutboxStore::load(dir.path());
    let c = config(&server);
    let first = store.submit(&c, message("abcdefgh-1"), NOW).await.unwrap();
    assert_eq!(
        first,
        Submit::Accepted {
            reference: "FB-ABCDEFGHIJ".to_owned()
        }
    );
    let second = store
        .submit(&c, message("abcdefgh-2"), NOW + 10)
        .await
        .unwrap();
    assert_eq!(second, Submit::Cooldown { wait_secs: 50 });
}

#[tokio::test]
async fn submit_rejects_an_invalid_message_without_sending() {
    let dir = tempfile::tempdir().unwrap();
    let server = MockServer::start().await;
    let store = OutboxStore::load(dir.path());
    let mut m = message("abcdefgh-1");
    m.message = String::new();
    assert_eq!(
        store.submit(&config(&server), m, NOW).await,
        Err(InvalidMessage::Text)
    );
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn submit_queues_on_503_and_tick_delivers_with_the_same_id() {
    let dir = tempfile::tempdir().unwrap();
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503).insert_header("Retry-After", "60"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(body_json(expected_body("abcdefgh-1")))
        .respond_with(
            ResponseTemplate::new(201).set_body_json(json!({"reference": "FB-ABCDEFGHIJ"})),
        )
        .mount(&server)
        .await;
    let store = OutboxStore::load(dir.path());
    let c = config(&server);
    let now = now_secs();
    assert_eq!(
        store.submit(&c, message("abcdefgh-1"), now).await.unwrap(),
        Submit::Queued
    );
    assert_eq!(store.status("abcdefgh-1"), Some(Status::Pending));

    // Not due yet: the relay's Retry-After of 60 s holds the retry back.
    assert!(store.tick(now + 30).await.is_empty());

    // The outbox survives a restart.
    let reloaded = OutboxStore::load(dir.path());
    assert_eq!(reloaded.status("abcdefgh-1"), Some(Status::Pending));

    let changes = reloaded.tick(now + 61).await;
    assert_eq!(changes.len(), 1);
    assert_eq!(
        reloaded.status("abcdefgh-1"),
        Some(Status::Delivered {
            reference: "FB-ABCDEFGHIJ".to_owned()
        })
    );
}

#[tokio::test]
async fn submit_with_a_refusal_is_not_queued() {
    let dir = tempfile::tempdir().unwrap();
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    let store = OutboxStore::load(dir.path());
    assert_eq!(
        store
            .submit(&config(&server), message("abcdefgh-1"), NOW)
            .await
            .unwrap(),
        Submit::Rejected
    );
    assert_eq!(store.status("abcdefgh-1"), None);
}

#[test]
fn a_corrupt_outbox_file_starts_empty() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(FILE), b"{not json").unwrap();
    let store = OutboxStore::load(dir.path());
    assert_eq!(store.status("abcdefgh-1"), None);
}

/// Real send through the deployed relay with the test sender (`[TEST][Gitoodo]` subject prefix),
/// sent twice with the same ID: one mail arrives, both answers carry the same reference.
/// Run by hand: `GITOODO_RELAY_E2E=https://relay.silvio-und-maik.de cargo test -p gitoodo-core
/// relay_e2e -- --ignored --nocapture`.
#[tokio::test]
#[ignore = "sends one real mail (and one deduplicated resend) through the deployed relay"]
async fn relay_e2e_sends_one_test_message() {
    let url = std::env::var("GITOODO_RELAY_E2E").unwrap();
    let c = RelayConfig::parse(&url, "gitoodo-test").unwrap();
    let stamp = now_secs();
    let m = Message {
        id: format!("e2e-{stamp}-{}", std::process::id()),
        category: Some("other".to_owned()),
        message: "[TEST] Delivery check of the Gitoodo feedback client (#206). No action needed."
            .to_owned(),
        email: None,
        anonymous: true,
        app_version: crate::version().to_owned(),
        attachments: vec![],
    };
    let first = match post(&c, &m).await {
        Outcome::Accepted { reference } => reference,
        other => panic!("relay did not accept: {other:?}"),
    };
    // Sending the same message again (a retry after a lost answer) must not make a second mail:
    // the relay answers with the first reference (php-relay idempotency).
    match post(&c, &m).await {
        Outcome::Accepted { reference } => assert_eq!(reference, first, "resend made a new mail"),
        other => panic!("relay did not accept the resend: {other:?}"),
    }
    println!("E2E reference: {first} (resend deduplicated)");
}

// ---- Screenshots (#207) ----

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = u32::try_from(data.len()).unwrap().to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_input = kind.to_vec();
    crc_input.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
    out
}

/// A real, decodable RGB PNG of `w`×`h` pixels in one colour; `noise` adds incompressible rows
/// so the file reaches a wanted size.
fn png(w: u32, h: u32, rgb: [u8; 3], noise: bool) -> Vec<u8> {
    use std::io::Write as _;
    let mut raw = Vec::new();
    let mut seed = 0x1234_5678u32;
    for _ in 0..h {
        // Filter type "none" in front of every row.
        raw.extend_from_slice(&[0]);
        for _ in 0..w {
            if noise {
                for _ in 0..3 {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    raw.push(seed.to_be_bytes()[1]);
                }
            } else {
                raw.extend_from_slice(&rgb);
            }
        }
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(&raw).unwrap();
    let idat = z.finish().unwrap();
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    out.extend(png_chunk(b"IHDR", &ihdr));
    out.extend(png_chunk(b"IDAT", &idat));
    out.extend(png_chunk(b"IEND", &[]));
    out
}

/// The same PNG with metadata chunks in front of and behind the image data, plus a trailer.
fn png_with_metadata(w: u32, h: u32) -> Vec<u8> {
    let clean = png(w, h, [20, 140, 160], false);
    let ihdr_end = 8 + 25;
    let mut out = clean[..ihdr_end].to_vec();
    out.extend(png_chunk(b"tEXt", b"Author\0Jane Doe"));
    out.extend(png_chunk(b"eXIf", b"MM\0*GPS 52.52N 13.40E"));
    out.extend(png_chunk(
        b"iTXt",
        b"XML:com.adobe.xmp\0\0\0\0\0<x:xmpmeta>jane</x:xmpmeta>",
    ));
    out.extend(png_chunk(b"sRGB", &[0]));
    out.extend(png_chunk(b"tIME", &[7, 234, 11, 19, 12, 0, 0]));
    let iend = clean.len() - 12;
    out.extend_from_slice(&clean[ihdr_end..iend]);
    out.extend(png_chunk(b"zTXt", b"Comment\0\0secret"));
    out.extend_from_slice(&clean[iend..]);
    out.extend_from_slice(b"trailing jane@example.org");
    out
}

fn jpeg_segment(marker: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0xFF, marker];
    out.extend_from_slice(&u16::try_from(payload.len() + 2).unwrap().to_be_bytes());
    out.extend_from_slice(payload);
    out
}

/// A JPEG-shaped file: the structure the cleaner walks (scan data with stuffed bytes and a
/// restart marker), with EXIF, XMP, IPTC, a comment and a trailer around it.
fn jpeg_with_metadata() -> Vec<u8> {
    let mut out = vec![0xFF, 0xD8];
    out.extend(jpeg_segment(0xE0, b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0"));
    out.extend(jpeg_segment(0xE1, b"Exif\0\0MM GPS Jane's phone"));
    out.extend(jpeg_segment(
        0xE1,
        b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta/>",
    ));
    out.extend(jpeg_segment(0xE2, b"ICC_PROFILE\0\x01\x01display-p3"));
    out.extend(jpeg_segment(0xED, b"Photoshop 3.0\08BIM IPTC Jane"));
    out.extend(jpeg_segment(0xFE, b"comment by Jane"));
    out.extend(jpeg_segment(0xDB, &[0; 65]));
    out.extend(jpeg_segment(0xC0, &[8, 0, 1, 0, 1, 1, 1, 0x11, 0]));
    out.extend(jpeg_segment(0xDA, &[1, 1, 0, 0, 63, 0]));
    out.extend_from_slice(&[0x12, 0xFF, 0x00, 0x34, 0xFF, 0xD0, 0x56]);
    out.extend_from_slice(&[0xFF, 0xD9]);
    out.extend_from_slice(b"\xFF\xD8 trailing thumbnail with EXIF");
    out
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn png_metadata_is_stripped_and_the_picture_kept() {
    let dirty = png_with_metadata(3, 2);
    let (kind, clean) = strip_metadata(&dirty).unwrap();
    assert_eq!(kind, ImageKind::Png);
    for gone in [
        &b"tEXt"[..],
        b"eXIf",
        b"iTXt",
        b"tIME",
        b"zTXt",
        b"Jane",
        b"jane",
        b"GPS",
    ] {
        assert!(!contains(&clean, gone), "{}", String::from_utf8_lossy(gone));
    }
    // Colour information stays; the picture is the very same chunks.
    assert!(contains(&clean, b"sRGB"));
    let mut expected = png(3, 2, [20, 140, 160], false);
    let sr = png_chunk(b"sRGB", &[0]);
    expected.splice(33..33, sr);
    assert_eq!(clean, expected);
    // Cleaning is idempotent.
    assert_eq!(strip_metadata(&clean).unwrap().1, clean);
}

#[test]
fn jpeg_metadata_is_stripped_and_the_scan_kept() {
    let dirty = jpeg_with_metadata();
    let (kind, clean) = strip_metadata(&dirty).unwrap();
    assert_eq!(kind, ImageKind::Jpeg);
    for gone in [
        &b"Exif"[..],
        b"xmpmeta",
        b"8BIM",
        b"comment",
        b"Jane",
        b"trailing",
    ] {
        assert!(!contains(&clean, gone), "{}", String::from_utf8_lossy(gone));
    }
    assert!(contains(&clean, b"JFIF\0"));
    assert!(contains(&clean, b"ICC_PROFILE\0"));
    assert!(contains(
        &clean,
        &[0x12, 0xFF, 0x00, 0x34, 0xFF, 0xD0, 0x56, 0xFF, 0xD9]
    ));
    assert!(clean.ends_with(&[0xFF, 0xD9]));
    assert_eq!(strip_metadata(&clean).unwrap().1, clean);
}

#[test]
fn only_intact_png_and_jpeg_are_taken() {
    assert_eq!(
        strip_metadata(b"GIF89a....").unwrap_err(),
        InvalidAttachment::Format
    );
    assert_eq!(strip_metadata(b"").unwrap_err(), InvalidAttachment::Format);
    let png = png(2, 2, [0, 0, 0], false);
    // Cut off before IEND, or a chunk length beyond the end.
    assert_eq!(
        strip_metadata(&png[..png.len() - 12]).unwrap_err(),
        InvalidAttachment::Damaged
    );
    let mut long = png.clone();
    long[33..37].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(
        strip_metadata(&long).unwrap_err(),
        InvalidAttachment::Damaged
    );
    let jpeg = jpeg_with_metadata();
    let eoi = jpeg.len() - 37;
    assert_eq!(
        strip_metadata(&jpeg[..eoi - 2]).unwrap_err(),
        InvalidAttachment::Damaged
    );
}

fn attachment(bytes: &[u8], index: usize) -> Attachment {
    Attachment::from_image(bytes, index).unwrap()
}

#[test]
fn attachments_get_the_apps_names_and_types() {
    let a = attachment(&png_with_metadata(2, 2), 0);
    assert_eq!(a.name, "screenshot-1.png");
    assert_eq!(a.mime, "image/png");
    let b = attachment(&jpeg_with_metadata(), 3);
    assert_eq!(b.name, "screenshot-4.jpg");
    assert_eq!(b.mime, "image/jpeg");
    // Whatever the frontend sends is cleaned and renamed again, and its type must match.
    let foreign = Attachment {
        name: "../Jane's invoice.png".to_owned(),
        mime: "image/png".to_owned(),
        data: base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            png_with_metadata(2, 2),
        ),
    };
    let cleaned = foreign.cleaned(1).unwrap();
    assert_eq!(cleaned.name, "screenshot-2.png");
    assert_eq!(cleaned.data, a.data);
    let lying = Attachment {
        mime: "image/jpeg".to_owned(),
        ..foreign.clone()
    };
    assert_eq!(lying.cleaned(0), Err(InvalidAttachment::Format));
    let svg = Attachment {
        mime: "image/svg+xml".to_owned(),
        ..foreign
    };
    assert_eq!(svg.cleaned(0), Err(InvalidAttachment::Format));
}

#[test]
fn at_most_four_attachments_of_four_mb_together() {
    let small = attachment(&png(2, 2, [1, 2, 3], false), 0);
    let four = vec![small.clone(); MAX_ATTACHMENTS];
    assert_eq!(clean_all(&four).unwrap().len(), 4);
    let mut five = four.clone();
    five.push(small.clone());
    assert_eq!(clean_all(&five), Err(InvalidAttachment::TooMany));

    // About 1.3 MB of incompressible pixels each: three fit, four do not.
    let big = png(760, 560, [0, 0, 0], true);
    assert!(
        big.len() > 1_250_000 && big.len() < MAX_ATTACHMENT_BYTES / 3,
        "{}",
        big.len()
    );
    let big = attachment(&big, 0);
    assert!(clean_all(&vec![big.clone(); 3]).is_ok());
    let too_large = vec![big.clone(); 4];
    assert_eq!(clean_all(&too_large), Err(InvalidAttachment::TooLarge));

    // One image alone above the limit is refused when it is taken.
    let huge = png(1200, 1200, [0, 0, 0], true);
    assert!(huge.len() > MAX_ATTACHMENT_BYTES);
    assert_eq!(
        Attachment::from_image(&huge, 0),
        Err(InvalidAttachment::TooLarge)
    );

    // The message checks the same, so an oversized message is never queued.
    let mut m = message("abcdefgh-1");
    m.attachments = too_large;
    assert_eq!(
        m.validate(),
        Err(InvalidMessage::Attachment(InvalidAttachment::TooLarge))
    );
    m.attachments = vec![big; 3];
    assert_eq!(m.validate(), Ok(()));
    let c = RelayConfig::parse("https://relay.example.org", "gitoodo").unwrap();
    assert_eq!(check(&c, &m), Ok(()));
    let size = serde_json::to_vec(&request_body(&c, &m)).unwrap().len();
    assert!(size > MAX_TEXT_BODY_BYTES && size <= MAX_BODY_BYTES);
}

#[test]
fn the_text_part_keeps_its_own_byte_limit_with_attachments() {
    let c = RelayConfig::parse("https://relay.example.org", "gitoodo").unwrap();
    let mut m = message("abcdefgh-1");
    m.attachments = vec![attachment(&png(2, 2, [1, 2, 3], false), 0)];
    m.message = "\u{1F600}".repeat(MAX_MESSAGE_CHARS);
    assert_eq!(check(&c, &m), Err(InvalidMessage::Body));
}

#[tokio::test]
async fn attachments_are_sent_cleaned_in_the_request_body() {
    let server = MockServer::start().await;
    let clean = attachment(&png_with_metadata(2, 2), 0);
    let mut expected = request_body(&config(&server), &message("abcdefgh-1"));
    expected["attachments"] =
        json!([{"name": "screenshot-1.png", "type": "image/png", "data": clean.data}]);
    Mock::given(method("POST"))
        .and(path("/v1/feedback"))
        .and(body_json(&expected))
        .respond_with(ResponseTemplate::new(201).set_body_string(r#"{"reference":"FB-1"}"#))
        .expect(1)
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let store = OutboxStore::load(dir.path());
    let mut m = message("abcdefgh-1");
    // Handed over with metadata and a foreign name: cleaned and renamed before it leaves.
    m.attachments = vec![Attachment {
        name: "Jane.png".to_owned(),
        mime: "image/png".to_owned(),
        data: base64::Engine::encode(
            &base64::engine::general_purpose::STANDARD,
            png_with_metadata(2, 2),
        ),
    }];
    let result = store.submit(&config(&server), m, NOW).await.unwrap();
    assert_eq!(
        result,
        Submit::Accepted {
            reference: "FB-1".to_owned()
        }
    );
}

#[tokio::test]
async fn attachments_wait_in_the_outbox_with_their_message() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let store = OutboxStore::load(dir.path());
    let mut m = message("abcdefgh-2");
    m.attachments = vec![attachment(&png(2, 2, [9, 9, 9], false), 0)];
    let shot = m.attachments.clone();
    let result = store.submit(&config(&server), m, NOW).await.unwrap();
    assert_eq!(result, Submit::Queued);
    assert_eq!(store.pending_attachments("abcdefgh-2"), shot);
    // Across a restart, too: the outbox file holds them.
    let reloaded = OutboxStore::load(dir.path());
    assert_eq!(reloaded.pending_attachments("abcdefgh-2"), shot);

    // Delivered later: the status stays, the screenshots go.
    server.reset().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(201).set_body_string(r#"{"reference":"FB-2"}"#))
        .mount(&server)
        .await;
    let changes = reloaded.tick(NOW + 3600).await;
    assert_eq!(changes.len(), 1);
    assert!(reloaded.pending_attachments("abcdefgh-2").is_empty());
    let saved = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
    assert!(!saved.contains(&shot[0].data));
}

#[test]
fn outbox_files_without_attachments_still_load() {
    let old = r#"{"id":"abcdefgh-1","category":null,"message":"hi","email":null,"anonymous":true,"app_version":"0.1.0"}"#;
    let m: Message = serde_json::from_str(old).unwrap();
    assert!(m.attachments.is_empty());
    // And a message without screenshots sends no `attachments` field at all.
    let c = RelayConfig::parse("https://relay.example.org", "gitoodo").unwrap();
    assert!(request_body(&c, &m).get("attachments").is_none());
}

/// Real send with two screenshots through the deployed relay and the test sender: both arrive as
/// mail attachments without metadata; a third request with too large attachments is refused.
/// Run by hand: `GITOODO_RELAY_E2E=https://relay.silvio-und-maik.de cargo test -p gitoodo-core
/// relay_e2e_attachments -- --ignored --nocapture`.
#[tokio::test]
#[ignore = "sends one real mail with screenshots through the deployed relay"]
async fn relay_e2e_attachments() {
    let url = std::env::var("GITOODO_RELAY_E2E").unwrap();
    let c = RelayConfig::parse(&url, "gitoodo-test").unwrap();
    let stamp = now_secs();
    let shots = vec![
        Attachment::from_image(&png_with_metadata(320, 200), 0).unwrap(),
        Attachment::from_image(&png(200, 120, [200, 30, 120], false), 1).unwrap(),
    ];
    let m = Message {
        id: format!("e2e-att-{stamp}-{}", std::process::id()),
        category: Some("other".to_owned()),
        message: "[TEST] Screenshot delivery check of the Gitoodo feedback client (#207): \
                  screenshot-1.png teal 320x200, screenshot-2.png magenta 200x120, both without \
                  metadata. No action needed."
            .to_owned(),
        email: None,
        anonymous: true,
        app_version: crate::version().to_owned(),
        attachments: shots,
    }
    .with_clean_attachments()
    .unwrap();
    check(&c, &m).unwrap();
    match post(&c, &m).await {
        Outcome::Accepted { reference } => println!("E2E reference with screenshots: {reference}"),
        other => panic!("relay did not accept: {other:?}"),
    }
    // Too large: four images of about 1.3 MB pass the app only when its check is skipped; the
    // relay refuses them for good.
    let big = Attachment::from_image(&png(800, 560, [0, 0, 0], true), 0).unwrap();
    let oversized = Message {
        id: format!("e2e-big-{stamp}-{}", std::process::id()),
        attachments: vec![big; 4],
        ..m
    };
    assert!(check(&c, &oversized).is_err());
    match post(&c, &oversized).await {
        Outcome::Rejected { status } => println!("E2E oversized refused with {status}"),
        other => panic!("relay took oversized attachments: {other:?}"),
    }
}
