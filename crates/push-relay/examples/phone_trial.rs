//! A desktop and a push relay for trying the phone app without a Gitoodo desktop or push keys
//! (docs/mobile.md, "Push" → "Local trial"). It serves the desktop's phone access with a list
//! of questions typed in here, and a relay whose Apple push service is faked: a push for an
//! iPhone simulator goes to it with `xcrun simctl push`. The simulator shows such a push without
//! the app's notification extension, so it says only "New question"; the tap runs as with a real
//! push. A push for Android is printed (FCM needs the Firebase
//! project's keys; with `--fcm-account FILE` the relay sends through the real FCM).
//!
//! ```text
//! cargo run -p gitoodo-push-relay --example phone_trial -- [--port 47900] [--relay-port 8788]
//!     [--simulator booted|<udid>] [--fcm-account service-account.json]
//! ```
//!
//! Commands on stdin: `pair` (a new pairing code), `q <title>` (a new question, with a push),
//! `a <title>` (a new approval), `quiet <title>` (a question without push), `done` (the last
//! item leaves the list), `list`, `quit`. The Android emulator reaches the desktop at
//! `10.0.2.2` and the relay after `adb reverse tcp:<relay-port> tcp:<relay-port>`.

#![expect(clippy::print_stdout, reason = "an interactive trial tool")]
#![expect(
    clippy::unwrap_used,
    reason = "an interactive trial tool; a panic is the failure"
)]

use gitoodo_core::mobile::push::{self, PushItem, PushKind, PushNotice};
use gitoodo_core::mobile::server::{self, Asset, MobileBackend};
use gitoodo_core::mobile::{self as mobile, CallError, MobileHub, Op};
use gitoodo_core::secrets::MemoryStore;
use gitoodo_core::store::mobile::PairedDevice;
use gitoodo_push_relay::apns::ApnsConfig;
use gitoodo_push_relay::fcm::{FcmConfig, ServiceAccount};
use gitoodo_push_relay::limit::Quotas;
use gitoodo_push_relay::{Relay, config, http};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::io::AsyncBufReadExt as _;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate, matchers};

const BUNDLE: &str = "de.gitoodo.app.mobile";

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// The list the phone shows; `q`/`a` add to it, `done` takes the last one away.
#[derive(Default)]
struct Trial {
    items: Mutex<Vec<serde_json::Value>>,
}

impl Trial {
    fn add(&self, title: &str, approval: bool) -> u64 {
        let mut items = self.items.lock().unwrap();
        let number = 100 + items.len() as u64;
        let now = time_text();
        items.push(serde_json::json!({
            "account": "trial",
            "repo": "trial/phone",
            "number": number,
            "kind": if approval { "pull" } else { "issue" },
            "place": if approval { "approval" } else { "question" },
            "title": title,
            "author": "gitoodo",
            "body": "",
            "url": format!("https://forge.example/trial/phone/issues/{number}"),
            "waiting_since": now,
            "comments": [],
            "checklist": [],
            "blocks": [{
                "id": format!("trial-{number}"),
                "kind": "worker",
                "version": 2,
                "origin": "strict",
                "addressee": "You",
                "mention": "you",
                "context": [],
                "questions": [{
                    "number": 1,
                    "kind": "yesno",
                    "text": title,
                    "recommended": [],
                }],
            }],
        }));
        number
    }
}

fn time_text() -> String {
    let secs = now_secs();
    let days = secs / 86_400;
    let rest = secs % 86_400;
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

#[async_trait::async_trait]
impl MobileBackend for Trial {
    fn asset(&self, _path: &str) -> Option<Asset> {
        None
    }

    fn host_name(&self) -> String {
        "Trial desktop".into()
    }

    async fn call(&self, device: &PairedDevice, op: Op) -> Result<serde_json::Value, CallError> {
        let items = serde_json::Value::Array(self.items.lock().unwrap().clone());
        match op {
            Op::Sync(args) => {
                Ok(serde_json::to_value(mobile::sync_reply(items, args.since.as_deref())).unwrap())
            }
            Op::Questions => Ok(items),
            Op::Answer(args) => {
                println!("{}: answered #{}", device.name, args.number);
                self.items
                    .lock()
                    .unwrap()
                    .retain(|i| i["number"].as_u64() != Some(args.number));
                Ok(serde_json::json!({}))
            }
            other => {
                println!("{}: {other:?}", device.name);
                Ok(serde_json::json!({}))
            }
        }
    }

    fn changed(&self) {
        println!("(the phone list changed: paired or a push address arrived)");
    }
}

/// The faked Apple push service: hands the push to the simulator.
struct Simulator(String);

impl Respond for Simulator {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let token = request.url.path().rsplit('/').next().unwrap_or_default();
        let mut body: serde_json::Value = serde_json::from_slice(&request.body).unwrap_or_default();
        body["Simulator Target Bundle"] = BUNDLE.into();
        let file = std::env::temp_dir().join("gitoodo-phone-trial.apns");
        std::fs::write(&file, body.to_string()).unwrap();
        let pushed = std::process::Command::new("xcrun")
            .args(["simctl", "push", &self.0, BUNDLE])
            .arg(&file)
            .status()
            .is_ok_and(|s| s.success());
        println!(
            "APNs push for token {}… to the simulator: {}",
            &token[..token.len().min(8)],
            if pushed { "delivered" } else { "failed" }
        );
        ResponseTemplate::new(if pushed { 200 } else { 500 })
    }
}

/// The faked FCM: prints what Google would get.
struct Printer;

impl Respond for Printer {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        if request.url.path().ends_with("/token") {
            return ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({ "access_token": "trial" }));
        }
        println!("FCM message: {}", String::from_utf8_lossy(&request.body));
        ResponseTemplate::new(200).set_body_json(serde_json::json!({}))
    }
}

fn arg(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

fn throwaway_p256() -> String {
    use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair};
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(
        &ECDSA_P256_SHA256_FIXED_SIGNING,
        &ring::rand::SystemRandom::new(),
    )
    .unwrap();
    gitoodo_push_relay::jwt::pkcs8_pem(pkcs8.as_ref())
}

fn throwaway_rsa() -> String {
    use aws_lc_rs::encoding::AsDer as _;
    let key = aws_lc_rs::rsa::KeyPair::generate(aws_lc_rs::rsa::KeySize::Rsa2048).unwrap();
    gitoodo_push_relay::jwt::pkcs8_pem(key.as_der().unwrap().as_ref())
}

async fn start_relay(port: u16) -> String {
    let services = MockServer::start().await;
    let simulator = arg("--simulator").unwrap_or_else(|| "booted".into());
    Mock::given(matchers::path_regex("^/apns.*/3/device/"))
        .respond_with(Simulator(simulator))
        .mount(&services)
        .await;
    Mock::given(matchers::method("POST"))
        .respond_with(Printer)
        .mount(&services)
        .await;
    let fcm = match arg("--fcm-account") {
        Some(file) => {
            let account: ServiceAccount =
                serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
            FcmConfig {
                account,
                api_url: gitoodo_push_relay::fcm::API_URL.into(),
            }
        }
        None => FcmConfig {
            account: ServiceAccount {
                project_id: "trial".into(),
                client_email: "relay@trial.example".into(),
                private_key: throwaway_rsa(),
                token_uri: format!("{}/token", services.uri()),
            },
            api_url: format!("{}/fcm", services.uri()),
        },
    };
    let relay = Relay::new(config::Config {
        listen: config::DEFAULT_LISTEN.parse().unwrap(),
        secret: ring::rand::generate::<[u8; 32]>(&ring::rand::SystemRandom::new())
            .unwrap()
            .expose()
            .to_vec(),
        trust_proxy: false,
        apns: Some(ApnsConfig {
            key_pem: throwaway_p256(),
            key_id: "TRIAL".into(),
            team_id: "TRIAL".into(),
            topic: BUNDLE.into(),
            production_url: format!("{}/apns", services.uri()),
            sandbox_url: format!("{}/apns-sandbox", services.uri()),
        }),
        fcm: Some(fcm),
        quotas: Quotas::default(),
    })
    .unwrap();
    let listener = http::listen(format!("127.0.0.1:{port}").parse().unwrap())
        .await
        .unwrap();
    let (stop, stop_rx) = tokio::sync::watch::channel(false);
    tokio::spawn(async move {
        http::serve(listener, Arc::new(relay), stop_rx).await;
    });
    // Both run until the trial ends.
    std::mem::forget(stop);
    std::mem::forget(services);
    format!("http://127.0.0.1:{port}")
}

fn print_offer(hub: &MobileHub, port: u16) {
    let offer = hub.start_pairing(now_secs()).unwrap();
    println!("Pairing codes (valid for a few minutes; type `pair` for a new one):");
    for ip in mobile::lan_addresses() {
        println!("  {}", mobile::page_url(ip, port, Some(&offer)));
    }
    println!(
        "  simulator: {}",
        mobile::page_url([127, 0, 0, 1].into(), port, Some(&offer))
    );
    println!(
        "  emulator:  {}",
        mobile::page_url([10, 0, 2, 2].into(), port, Some(&offer))
    );
}

#[tokio::main]
async fn main() {
    let port: u16 = arg("--port").map_or(47_900, |p| p.parse().unwrap());
    let relay_port: u16 = arg("--relay-port").map_or(8788, |p| p.parse().unwrap());
    let relay = start_relay(relay_port).await;
    let dir = tempfile::tempdir().unwrap();
    let hub =
        Arc::new(MobileHub::load(dir.path().to_path_buf(), Arc::new(MemoryStore::new())).unwrap());
    hub.set_push_relay(Some(&relay)).unwrap();
    let trial = Arc::new(Trial::default());
    trial.add("Which database should we use?", false);
    let listener = server::listen(port).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (_stop, stop_rx) = tokio::sync::watch::channel(false);
    let backend: Arc<dyn MobileBackend> = trial.clone();
    tokio::spawn(server::serve(listener, Arc::clone(&hub), backend, stop_rx));
    println!("Desktop on port {port}, relay at {relay}");
    print_offer(&hub, port);

    let mut lines = tokio::io::BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let (command, rest) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
        match command {
            "pair" => print_offer(&hub, port),
            "q" | "a" | "quiet" => {
                let approval = command == "a";
                let title = if rest.is_empty() {
                    "A new question"
                } else {
                    rest
                };
                let number = trial.add(title, approval);
                if command == "quiet" {
                    continue;
                }
                let notice = PushNotice {
                    kind: if approval {
                        PushKind::Approval
                    } else {
                        PushKind::Question
                    },
                    account: "trial".into(),
                    item: Some(PushItem {
                        repo: "trial/phone".into(),
                        number,
                        title: title.into(),
                    }),
                    count: 1,
                    waiting: Some(trial.items.lock().unwrap().len()),
                };
                let sent = push::deliver(&hub, &notice, now_secs()).await;
                println!("#{number} listed, {sent} push(es) sent");
            }
            "done" => {
                trial.items.lock().unwrap().pop();
            }
            "list" => {
                for item in trial.items.lock().unwrap().iter() {
                    println!("  #{} {}", item["number"], item["title"]);
                }
                for device in hub.devices() {
                    println!(
                        "  phone {} ({}): push {}",
                        device.name,
                        device.id,
                        if device.push.is_some() {
                            "registered"
                        } else {
                            "none"
                        }
                    );
                }
            }
            "quit" => break,
            "" => {}
            other => println!("unknown command {other}"),
        }
    }
}
