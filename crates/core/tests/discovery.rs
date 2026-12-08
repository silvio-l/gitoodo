//! Contract of the machine suggestions (#440): fixture `~/.ssh` files and fake SSH listeners on
//! 127.0.0.1 ephemeral ports. Nothing here touches the real network or the real home folder.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::fs;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gitoodo_core::discovery::network::{Announced, ProbeLimits, probe};
use gitoodo_core::discovery::ssh_files::config_hosts;
use gitoodo_core::discovery::{Source, known_machines, search};
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpListener;

fn fast() -> ProbeLimits {
    ProbeLimits {
        concurrency: 4,
        connect_timeout: Duration::from_millis(300),
        banner_timeout: Duration::from_millis(300),
    }
}

/// A listener that greets every connection with `greeting`; returns its address.
async fn fake_server(greeting: &'static [u8]) -> SocketAddr {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            stream.write_all(greeting).await.ok();
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    });
    addr
}

/// A port nobody listens on (bound once, then released).
async fn closed_port() -> SocketAddr {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    listener.local_addr().unwrap()
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn fixture_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let ssh = home.path().join(".ssh");
    write(
        &ssh.join("config"),
        "User fallback\n\
         Include conf.d/*.conf\n\
         Include ~/extra/more\n\
         Host nas backup-box\n  HostName nas.lan\n  Port 2222\n  IdentityFile ~/.ssh/id_nas\n\
         Host *.example web-*\n  User wildcard\n\
         Match host nas\n  User never\n\
         Host build\n  HostName=10.0.0.5\n\
         Host *\n  User last\n",
    );
    write(
        &ssh.join("conf.d/a.conf"),
        "Host pi\n  HostName \"pi.local\"\n  User pi\n",
    );
    write(&ssh.join("conf.d/skip.txt"), "Host not-included\n");
    write(
        &home.path().join("extra/more"),
        "Host deep\n  HostName deep.lan\n",
    );
    write(
        &ssh.join("known_hosts"),
        "# comment\n\
         nas.lan,10.0.0.9 ssh-ed25519 AAAA\n\
         [nas.lan]:2222 ssh-ed25519 AAAA\n\
         *.wild ssh-rsa AAAA\n\
         @cert-authority *.corp ssh-rsa AAAA\n\
         |1|c2FsdA==|aGFzaA== ssh-ed25519 AAAA\n",
    );
    home
}

#[test]
fn config_aliases_follow_includes_and_skip_patterns() {
    let home = fixture_home();
    let hosts = config_hosts(&home.path().join(".ssh/config"), home.path());
    let aliases: Vec<&str> = hosts.iter().map(|h| h.alias.as_str()).collect();
    assert_eq!(aliases, ["pi", "deep", "nas", "backup-box", "build"]);
    let nas = &hosts[2];
    assert_eq!(nas.host_name, "nas.lan");
    assert_eq!(nas.port, Some(2222));
    // The first `User` that applies wins: the top-level default before any `Host` line.
    assert_eq!(nas.user.as_deref(), Some("fallback"));
    assert_eq!(nas.identity_file.as_deref(), Some("~/.ssh/id_nas"));
    assert_eq!(hosts[0].host_name, "pi.local");
    assert_eq!(hosts[4].host_name, "10.0.0.5");
    assert_eq!(hosts[4].port, None);
}

#[test]
fn known_machines_merge_config_and_known_hosts() {
    let home = fixture_home();
    let (list, _) = known_machines(home.path());
    let nas = list.iter().find(|s| s.label == "nas").unwrap();
    assert_eq!(nas.sources, [Source::SshConfig, Source::KnownHosts]);
    assert!(nas.connected_before);
    // The alias is the target, so ssh applies its block; the address is shown next to it.
    assert_eq!((nas.host.as_str(), nas.port), ("nas", 2222));
    assert_eq!(nas.address, "nas.lan");
    // backup-box shares HostName and port with nas: one address, one suggestion.
    assert!(list.iter().all(|s| s.label != "backup-box"));
    let pi = list.iter().find(|s| s.label == "pi").unwrap();
    assert!(!pi.connected_before);
    assert_eq!(pi.sources, [Source::SshConfig]);
    let plain: Vec<(&str, u16)> = list
        .iter()
        .filter(|s| s.sources == [Source::KnownHosts])
        .map(|s| (s.host.as_str(), s.port))
        .collect();
    assert_eq!(plain, [("nas.lan", 22), ("10.0.0.9", 22)]);
    assert!(list.iter().all(|s| !s.host.contains('*')));
    assert_eq!(
        list.iter().find(|s| s.host == "10.0.0.9").unwrap().name,
        "10-0-0-9"
    );
}

#[test]
fn missing_ssh_folder_yields_nothing() {
    let home = tempfile::tempdir().unwrap();
    assert!(known_machines(home.path()).0.is_empty());
}

#[tokio::test]
async fn probe_counts_only_ssh_greetings_and_reports_progress() {
    let ssh = fake_server(b"SSH-2.0-Fake\r\n").await;
    let http = fake_server(b"HTTP/1.1 400\r\n").await;
    let closed = closed_port().await;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let found = probe(
        vec![closed, ssh, http],
        fast(),
        Arc::new(AtomicBool::new(false)),
        move |d, t| {
            log.lock().unwrap().push((d, t));
        },
    )
    .await;
    assert_eq!(found, [ssh]);
    let mut steps = seen.lock().unwrap().clone();
    steps.sort_unstable();
    assert_eq!(steps, [(1, 3), (2, 3), (3, 3)]);
}

#[tokio::test]
async fn cancelled_probe_starts_no_connection() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let accepted = Arc::new(AtomicUsize::new(0));
    let count = accepted.clone();
    tokio::spawn(async move {
        while listener.accept().await.is_ok() {
            count.fetch_add(1, Ordering::SeqCst);
        }
    });
    let found = probe(
        vec![addr; 5],
        fast(),
        Arc::new(AtomicBool::new(true)),
        |_, _| {},
    )
    .await;
    assert!(found.is_empty());
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(accepted.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn search_merges_network_hits_by_address() {
    let home = fixture_home();
    let ssh = fake_server(b"SSH-2.0-Fake\r\n").await;
    // The config knows 127.0.0.1 on this port; the hit must join it instead of a second entry.
    write(
        &home.path().join(".ssh/conf.d/b.conf"),
        &format!("Host loop\n  HostName 127.0.0.1\n  Port {}\n", ssh.port()),
    );
    let other = fake_server(b"SSH-2.0-Other\r\n").await;
    let announced = vec![Announced {
        host_name: "printer.local".into(),
        address: Ipv4Addr::LOCALHOST,
        port: other.port(),
    }];
    let list = search(
        home.path(),
        vec![ssh, other],
        fast(),
        async { announced },
        Arc::new(AtomicBool::new(false)),
        |_, _| {},
    )
    .await;
    let looped: Vec<_> = list.iter().filter(|s| s.address == "127.0.0.1").collect();
    assert_eq!(looped.len(), 2);
    assert_eq!(looped[0].label, "loop");
    assert_eq!(looped[0].sources, [Source::SshConfig, Source::Network]);
    assert_eq!(looped[1].label, "printer.local");
    assert_eq!(looped[1].name, "printer");
    assert_eq!(looped[1].sources, [Source::Network]);
    assert!(!looped[1].connected_before);
}

/// The reported case: an alias with its own key and `HostKeyAlias`, whose host key `known_hosts`
/// keeps under the alias. One row, the alias as target, the key known.
#[test]
fn an_alias_with_host_key_alias_is_one_machine() {
    let home = tempfile::tempdir().unwrap();
    let ssh = home.path().join(".ssh");
    write(
        &ssh.join("config"),
        "Host pc840\n    HostName pc-840g8.local\n    User alex\n    \
         IdentityFile ~/.ssh/id_ed25519_pc840\n    IdentitiesOnly yes\n    HostKeyAlias pc840\n",
    );
    write(&ssh.join("known_hosts"), "pc840 ssh-ed25519 AAAA\n");
    let hosts = config_hosts(&ssh.join("config"), home.path());
    assert_eq!(hosts[0].host_key_alias.as_deref(), Some("pc840"));
    let (list, _) = known_machines(home.path());
    assert_eq!(list.len(), 1, "{list:?}");
    let hp = &list[0];
    assert_eq!(hp.host, "pc840");
    assert_eq!(hp.address, "pc-840g8.local");
    assert_eq!(hp.user.as_deref(), Some("alex"));
    assert_eq!(hp.sources, [Source::SshConfig, Source::KnownHosts]);
    assert!(hp.connected_before);
}
