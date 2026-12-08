//! Measurement behind the figures in `docs/startup.md` ("Requests per forge host", #1696): two
//! accounts read one busy forge at once. Run with
//! `cargo test -p gitoodo-core --test forge_host_load -- --ignored --nocapture`.
//!
//! The simulated forge answers in 40 ms plus 10 ms for every other request it is serving, and
//! refuses with `429` and `Retry-After: 1` while it serves more than 8. The large account reads
//! 240 times, 16 at a time; the small one 15 times, 4 at a time; both start together.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gitoodo_core::forge::RetryPolicy;
use gitoodo_core::forge::http::{HttpClient, Secret};
use reqwest::Method;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;

const CAPACITY: usize = 8;

struct Forge {
    in_flight: AtomicUsize,
    refused: AtomicUsize,
}

async fn serve(forge: Arc<Forge>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let forge = Arc::clone(&forge);
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                        match socket.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let end = buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
                    buf.drain(..end);
                    let others = forge.in_flight.fetch_add(1, Ordering::SeqCst);
                    let reply: &[u8] = if others >= CAPACITY {
                        forge.refused.fetch_add(1, Ordering::SeqCst);
                        b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 1\r\nContent-Length: 0\r\n\r\n"
                    } else {
                        let others = u32::try_from(others).unwrap();
                        tokio::time::sleep(Duration::from_millis(40 + 10 * u64::from(others)))
                            .await;
                        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}"
                    };
                    forge.in_flight.fetch_sub(1, Ordering::SeqCst);
                    if socket.write_all(reply).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    format!("http://{addr}")
}

/// Reads `count` times, `streams` at a time; the time until the last answer and the failures.
async fn account(base: String, token: &str, count: usize, streams: usize) -> (Duration, usize) {
    let client = Arc::new(
        HttpClient::new(
            &base,
            "Authorization",
            Secret::new(format!("token {token}")),
        )
        .unwrap()
        .with_retry(RetryPolicy::standard()),
    );
    let streams = Arc::new(Semaphore::new(streams));
    let started = Instant::now();
    let mut tasks = Vec::new();
    for i in 0..count {
        let (client, streams) = (Arc::clone(&client), Arc::clone(&streams));
        tasks.push(tokio::spawn(async move {
            let _slot = streams.acquire().await.unwrap();
            let url = client.endpoint(&["read", &i.to_string()], &[]);
            client.send(Method::GET, url, None).await.is_err()
        }));
    }
    let mut failed = 0;
    for t in tasks {
        failed += usize::from(t.await.unwrap());
    }
    (started.elapsed(), failed)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "measurement, run by hand"]
async fn two_accounts_on_one_busy_forge() {
    let forge = Arc::new(Forge {
        in_flight: AtomicUsize::new(0),
        refused: AtomicUsize::new(0),
    });
    let base = serve(Arc::clone(&forge)).await;
    let large = tokio::spawn(account(base.clone(), "large", 240, 16));
    let small = tokio::spawn(account(base, "small", 15, 4));
    let (small_time, small_failed) = small.await.unwrap();
    let (large_time, large_failed) = large.await.unwrap();
    println!(
        "small: {small_time:.2?} ({small_failed} failed), large: {large_time:.2?} \
         ({large_failed} failed), 429 answers: {}",
        forge.refused.load(Ordering::SeqCst)
    );
}
