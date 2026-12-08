//! `gitoodo-push-relay`: reads its configuration from the environment (`config`), listens and
//! serves until SIGINT/SIGTERM. Exits 2 on a bad configuration, naming the variable only.

use gitoodo_push_relay::{Relay, config, http, log};
use std::process::ExitCode;
use std::sync::Arc;

fn main() -> ExitCode {
    let config = match config::from_env(
        |name| std::env::var(name).ok(),
        |path| std::fs::read_to_string(path).ok(),
    ) {
        Ok(config) => config,
        Err(err) => {
            log("config_failed", &[("error", &err.to_string())]);
            return ExitCode::from(2);
        }
    };
    let Ok(runtime) = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    else {
        log("start_failed", &[("error", "runtime")]);
        return ExitCode::FAILURE;
    };
    runtime.block_on(run(config))
}

async fn run(config: config::Config) -> ExitCode {
    let addr = config.listen;
    let relay = match Relay::new(config) {
        Ok(relay) => Arc::new(relay),
        Err(err) => {
            log("config_failed", &[("error", &err.to_string())]);
            return ExitCode::from(2);
        }
    };
    let listener = match http::listen(addr).await {
        Ok(listener) => listener,
        Err(_) => {
            log("start_failed", &[("error", "the address cannot be bound")]);
            return ExitCode::FAILURE;
        }
    };
    let bound = listener
        .local_addr()
        .map_or_else(|_| addr.to_string(), |a| a.to_string());
    log("listening", &[("addr", &bound)]);
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    tokio::spawn(async move {
        shutdown().await;
        let _ = stop_tx.send(true);
    });
    http::serve(listener, relay, stop_rx).await;
    log("stopped", &[]);
    ExitCode::SUCCESS
}

#[cfg(unix)]
async fn shutdown() {
    use tokio::signal::unix::{SignalKind, signal};
    match signal(SignalKind::terminate()) {
        Ok(mut term) => {
            tokio::select! {
                _ = term.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
        }
        Err(_) => {
            let _ = tokio::signal::ctrl_c().await;
        }
    }
}

#[cfg(not(unix))]
async fn shutdown() {
    let _ = tokio::signal::ctrl_c().await;
}
