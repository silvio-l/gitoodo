//! Standalone relay backend. Only lifecycle events and fixed error categories go to stderr.

use std::io::Write as _;
use std::net::{IpAddr, SocketAddr};
use std::process::ExitCode;
use tokio::net::TcpListener;

fn event(name: &str) {
    let _ = writeln!(std::io::stderr().lock(), "{{\"event\":\"{name}\"}}");
}

#[tokio::main]
async fn main() -> ExitCode {
    let Some(listen) = env_value("GITOODO_MOBILE_RELAY_LISTEN", Some("127.0.0.1:8091")) else {
        event("invalid_listen");
        return ExitCode::from(2);
    };
    let Ok(listen) = listen.parse::<SocketAddr>() else {
        event("invalid_listen");
        return ExitCode::from(2);
    };
    let proxy = match std::env::var("GITOODO_MOBILE_RELAY_PROXY") {
        Ok(value) => match value.parse::<IpAddr>() {
            Ok(ip) => Some(ip),
            Err(_) => {
                event("invalid_proxy");
                return ExitCode::from(2);
            }
        },
        Err(std::env::VarError::NotPresent) => None,
        Err(_) => {
            event("invalid_proxy");
            return ExitCode::from(2);
        }
    };
    let Ok(listener) = TcpListener::bind(listen).await else {
        event("bind_failed");
        return ExitCode::FAILURE;
    };
    event("listening");
    match gitoodo_mobile_relay::serve(listener, proxy, shutdown()).await {
        Ok(()) => {
            event("stopped");
            ExitCode::SUCCESS
        }
        Err(_) => {
            event("serve_failed");
            ExitCode::FAILURE
        }
    }
}

fn env_value(name: &str, default: Option<&str>) -> Option<String> {
    match std::env::var(name) {
        Ok(value) => Some(value),
        Err(std::env::VarError::NotPresent) => default.map(str::to_owned),
        Err(_) => None,
    }
}

async fn shutdown() {
    #[cfg(unix)]
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}
