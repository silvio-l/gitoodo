//! The forge host's shared limit and backoff (#1696): never more than `MAX_PER_HOST` requests
//! at once for all accounts of a host, accounts take turns, and a 429 holds the whole host back
//! (`Retry-After`, else a doubling wait).

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gitoodo_core::forge::host_gate::{MAX_PER_HOST, interactive};
use gitoodo_core::forge::http::{HttpClient, Secret};
use gitoodo_core::forge::{ForgeError, RetryPolicy};
use reqwest::Method;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

/// Arrivals at the server: path, account (the auth header) and time.
type Arrivals = Arc<Mutex<Vec<(String, String, Instant)>>>;

/// Answers each path with its scripted replies in order (the last one repeats) and notes every
/// arrival.
struct Recorder {
    arrivals: Arrivals,
    script: Vec<(&'static str, Vec<ResponseTemplate>)>,
    served: Mutex<Vec<usize>>,
    delay: Duration,
}

impl Respond for Recorder {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let path = request.url.path().to_owned();
        let account = request
            .headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        self.arrivals
            .lock()
            .unwrap()
            .push((path.clone(), account, Instant::now()));
        let mut served = self.served.lock().unwrap();
        let reply = self
            .script
            .iter()
            .enumerate()
            .find(|(_, (p, _))| *p == path)
            .map(|(i, (_, replies))| {
                let n = served[i];
                served[i] += 1;
                replies[n.min(replies.len() - 1)].clone()
            })
            .unwrap_or_else(|| ResponseTemplate::new(200).set_body_string("{}"));
        reply.set_delay(self.delay)
    }
}

async fn server(
    delay: Duration,
    script: Vec<(&'static str, Vec<ResponseTemplate>)>,
) -> (MockServer, Arrivals) {
    let server = MockServer::start().await;
    let arrivals = Arrivals::default();
    let served = Mutex::new(vec![0; script.len()]);
    Mock::given(any())
        .respond_with(Recorder {
            arrivals: Arc::clone(&arrivals),
            script,
            served,
            delay,
        })
        .mount(&server)
        .await;
    (server, arrivals)
}

fn client(server: &MockServer, token: &str, retry: RetryPolicy) -> HttpClient {
    HttpClient::new(
        &server.uri(),
        "Authorization",
        Secret::new(format!("token {token}")),
    )
    .unwrap()
    .with_retry(retry)
}

async fn get(client: &HttpClient, path: &str) -> Result<(), ForgeError> {
    let url = client.endpoint(&[path], &[]);
    client.send(Method::GET, url, None).await.map(|_| ())
}

/// The most arrivals inside any span shorter than one reply's delay: a place is only free again
/// once its reply arrived, so this is the most requests that ran at once.
fn most_at_once(arrivals: &Arrivals, span: Duration) -> usize {
    let mut times: Vec<Instant> = arrivals.lock().unwrap().iter().map(|a| a.2).collect();
    times.sort();
    (0..times.len())
        .map(|i| {
            times[i..]
                .iter()
                .take_while(|t| **t - times[i] < span)
                .count()
        })
        .max()
        .unwrap_or(0)
}

/// Queue polling futures without polling them again: a wrongly assigned place stays occupied,
/// so an interactive read/write can finish only if it receives a place ahead of those reads.
#[tokio::test]
async fn interactive_reads_and_writes_pass_waiting_poll_requests() {
    for method in [Method::GET, Method::POST] {
        let (server, arrivals) = server(Duration::from_millis(100), Vec::new()).await;
        let c = Arc::new(client(&server, "account-a", RetryPolicy::none()));
        let mut running = Vec::new();
        for i in 0..MAX_PER_HOST {
            let c = Arc::clone(&c);
            running.push(tokio::spawn(async move {
                get(&c, &format!("running{i}")).await
            }));
        }
        for i in 0..MAX_PER_HOST {
            wait_for_arrival(&arrivals, &format!("running{i}")).await;
        }
        let mut polls = Vec::new();
        for _ in 0..MAX_PER_HOST * 2 {
            let mut poll = Box::pin(get(&c, "poll"));
            assert!(futures_util::poll!(&mut poll).is_pending());
            polls.push(poll);
        }
        let action = interactive(c.send(method, c.endpoint(&["action"], &[]), None));
        tokio::time::timeout(Duration::from_secs(3), action)
            .await
            .expect("interactive request was left behind queued polling reads")
            .unwrap();
        let paths: Vec<_> = arrivals
            .lock()
            .unwrap()
            .iter()
            .map(|a| a.0.clone())
            .collect();
        assert_eq!(paths.len(), MAX_PER_HOST + 1);
        assert_eq!(paths[MAX_PER_HOST], "/action");
        drop(polls);
        for task in running {
            task.await.unwrap().unwrap();
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_limit_holds_for_all_accounts_of_a_host_together() {
    let delay = Duration::from_millis(150);
    let (server, arrivals) = server(delay, Vec::new()).await;
    let a = Arc::new(client(&server, "account-a", RetryPolicy::none()));
    let b = Arc::new(client(&server, "account-b", RetryPolicy::none()));
    let mut tasks = Vec::new();
    for i in 0..48 {
        let c = Arc::clone(if i % 2 == 0 { &a } else { &b });
        tasks.push(tokio::spawn(async move {
            if i % 3 == 0 {
                interactive(get(&c, &format!("r{i}"))).await
            } else {
                get(&c, &format!("r{i}")).await
            }
        }));
    }
    for t in tasks {
        t.await.unwrap().unwrap();
    }
    assert_eq!(arrivals.lock().unwrap().len(), 48);
    let most = most_at_once(&arrivals, delay - Duration::from_millis(10));
    assert!(most <= MAX_PER_HOST, "{most} requests at once");
    assert!(most > 1, "the requests ran one by one");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_small_account_is_not_starved_by_a_large_one() {
    let (server, _arrivals) = server(Duration::from_millis(100), Vec::new()).await;
    let large = Arc::new(client(&server, "large", RetryPolicy::none()));
    let small = Arc::new(client(&server, "small", RetryPolicy::none()));
    let large_done = Arc::new(AtomicUsize::new(0));
    let mut tasks = Vec::new();
    for i in 0..40 {
        let (c, done) = (Arc::clone(&large), Arc::clone(&large_done));
        tasks.push(tokio::spawn(async move {
            get(&c, &format!("large{i}")).await.unwrap();
            done.fetch_add(1, Ordering::SeqCst);
        }));
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    let mut small_tasks = Vec::new();
    for i in 0..3 {
        let (c, done) = (Arc::clone(&small), Arc::clone(&large_done));
        small_tasks.push(tokio::spawn(async move {
            get(&c, &format!("small{i}")).await.unwrap();
            done.load(Ordering::SeqCst)
        }));
    }
    for t in small_tasks {
        let large_before = t.await.unwrap();
        // In turn: the small account's reads follow the first round, not all 40 large ones.
        assert!(large_before < 20, "{large_before} large reads came first");
    }
    for t in tasks {
        t.await.unwrap();
    }
    assert_eq!(large_done.load(Ordering::SeqCst), 40);
}

fn first_arrival(arrivals: &Arrivals, path: &str, nth: usize) -> Instant {
    arrivals
        .lock()
        .unwrap()
        .iter()
        .filter(|a| a.0 == format!("/{path}"))
        .nth(nth)
        .unwrap()
        .2
}

async fn wait_for_arrival(arrivals: &Arrivals, path: &str) {
    let target = format!("/{path}");
    for _ in 0..200 {
        if arrivals.lock().unwrap().iter().any(|a| a.0 == target) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    unreachable!("{path} never arrived");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rate_limit_with_retry_after_holds_the_whole_host_back() {
    let (server, arrivals) = server(
        Duration::ZERO,
        vec![(
            "/limited",
            vec![
                ResponseTemplate::new(429).insert_header("Retry-After", "1"),
                ResponseTemplate::new(200).set_body_string("{}"),
            ],
        )],
    )
    .await;
    let retry = RetryPolicy {
        max_retries: 2,
        base_delay: Duration::from_millis(50),
        max_delay: Duration::from_secs(5),
    };
    let a = Arc::new(client(&server, "account-a", retry));
    let b = client(&server, "account-b", retry);
    let limited = {
        let a = Arc::clone(&a);
        tokio::spawn(async move { get(&a, "limited").await })
    };
    wait_for_arrival(&arrivals, "limited").await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    interactive(get(&b, "other")).await.unwrap();
    limited.await.unwrap().unwrap();
    let start = first_arrival(&arrivals, "limited", 0);
    let retried = first_arrival(&arrivals, "limited", 1) - start;
    let other = first_arrival(&arrivals, "other", 0) - start;
    assert!(
        retried >= Duration::from_millis(950),
        "retried after {retried:?}"
    );
    assert!(
        other >= Duration::from_millis(950),
        "other account after {other:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rate_limit_without_retry_after_waits_longer_each_time() {
    let base = Duration::from_millis(300);
    let (server, arrivals) = server(
        Duration::ZERO,
        vec![(
            "/limited",
            vec![
                ResponseTemplate::new(429),
                ResponseTemplate::new(429),
                ResponseTemplate::new(200).set_body_string("{}"),
            ],
        )],
    )
    .await;
    let retry = RetryPolicy {
        max_retries: 3,
        base_delay: base,
        max_delay: Duration::from_secs(5),
    };
    let a = Arc::new(client(&server, "account-a", retry));
    let b = client(&server, "account-b", retry);
    let limited = {
        let a = Arc::clone(&a);
        tokio::spawn(async move { get(&a, "limited").await })
    };
    wait_for_arrival(&arrivals, "limited").await;
    tokio::time::sleep(Duration::from_millis(30)).await;
    interactive(get(&b, "other")).await.unwrap();
    limited.await.unwrap().unwrap();
    let t0 = first_arrival(&arrivals, "limited", 0);
    let t1 = first_arrival(&arrivals, "limited", 1);
    let t2 = first_arrival(&arrivals, "limited", 2);
    let other = first_arrival(&arrivals, "other", 0) - t0;
    assert!(
        t1 - t0 >= base - Duration::from_millis(20),
        "first wait {:?}",
        t1 - t0
    );
    assert!(
        t2 - t1 >= base * 2 - Duration::from_millis(20),
        "second wait {:?}",
        t2 - t1
    );
    assert!(
        other >= base - Duration::from_millis(20),
        "other account after {other:?}"
    );
}
