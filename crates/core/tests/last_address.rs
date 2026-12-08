//! #2537 with a real `ssh` and `sshd`: a machine whose name does not resolve is reached at its
//! last working address, and only when that address shows the name's known host key.
//!
//! Starts a private `sshd` on a free loopback port as the current user (own host keys, own
//! authorized key, own client config through `ssh -F`), so nothing of the user's ssh setup is
//! read or changed. Skipped where no `sshd` is installed.
#![cfg(unix)]
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions are not covered by clippy.toml"
)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use gitoodo_core::last_address;
use gitoodo_core::orchestration::dispatch::satellite::{Link, ssh_exec_args};

/// A name that never resolves (RFC 2606).
const NAME: &str = "gitoodo-worker.invalid";

fn sshd() -> Option<PathBuf> {
    ["/usr/sbin/sshd", "/usr/bin/sshd", "/usr/local/sbin/sshd"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
}

fn keygen(path: &Path) {
    let ok = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(path)
        .status()
        .unwrap()
        .success();
    assert!(ok, "ssh-keygen");
}

fn public(path: &Path) -> String {
    let text = std::fs::read_to_string(path.with_extension("pub")).unwrap();
    let mut parts = text.split_whitespace();
    format!("{} {}", parts.next().unwrap(), parts.next().unwrap())
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn whoami() -> String {
    let out = Command::new("id").arg("-un").output().unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

#[tokio::test]
async fn a_machine_whose_name_does_not_resolve_is_reached_only_with_its_key() {
    let Some(sshd) = sshd() else {
        eprintln!("skipped: no sshd installed");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    for key in ["host", "other", "client"] {
        keygen(&d.join(key));
    }
    std::fs::copy(d.join("client.pub"), d.join("authorized_keys")).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    std::fs::write(
        d.join("sshd_config"),
        format!(
            "Port {port}\nListenAddress 127.0.0.1\nHostKey {host}\nAuthorizedKeysFile {auth}\nPidFile {pid}\nStrictModes no\nUsePAM no\nPasswordAuthentication no\nKbdInteractiveAuthentication no\n",
            host = d.join("host").display(),
            auth = d.join("authorized_keys").display(),
            pid = d.join("sshd.pid").display(),
        ),
    )
    .unwrap();
    let Ok(child) = Command::new(&sshd)
        .args(["-D", "-e", "-f"])
        .arg(d.join("sshd_config"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        eprintln!("skipped: sshd does not start");
        return;
    };
    let _server = Server(child);
    let start = Instant::now();
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        if start.elapsed() > Duration::from_secs(10) {
            eprintln!("skipped: sshd does not listen");
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    let known_hosts = d.join("known_hosts");
    std::fs::write(
        d.join("ssh_config"),
        format!(
            "Host *\n  User {user}\n  IdentityFile {id}\n  IdentitiesOnly yes\n  UserKnownHostsFile {kh}\n  GlobalKnownHostsFile /dev/null\n  UpdateHostKeys no\n",
            user = whoami(),
            id = d.join("client").display(),
            kh = known_hosts.display(),
        ),
    )
    .unwrap();
    let ssh = d.join("ssh");
    std::fs::write(
        &ssh,
        format!(
            "#!/bin/sh\nexec ssh -F '{}' \"$@\"\n",
            d.join("ssh_config").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
    let ssh = ssh.to_str().unwrap();
    let link = Link {
        port: Some(port),
        ..Link::key(NAME)
    };
    let key_name = format!("[{NAME}]:{port}");
    let book = d.join(last_address::FILE);
    let run = |link: &Link| {
        Command::new(ssh)
            .args(ssh_exec_args(link, "echo reached"))
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };

    // Nothing kept yet: the name alone does not reach the machine.
    let routed = last_address::route(ssh, &link, Some(&book)).await;
    assert!(routed.fallback.is_none() && routed.learned.is_none());

    // The name's key is known, its last address kept: the machine is reached there.
    std::fs::write(
        &known_hosts,
        format!("{key_name} {}\n", public(&d.join("host"))),
    )
    .unwrap();
    last_address::remember(&book, &key_name, "127.0.0.1".parse().unwrap()).unwrap();
    let routed = last_address::route(ssh, &link, Some(&book)).await;
    assert!(routed.fallback.is_some(), "{routed:?}");
    let out = run(&routed.link);
    assert!(
        out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == "reached",
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // Every other connection (commands, copies, setup) takes the same way.
    assert_eq!(
        last_address::reach_in(ssh, &link, Some(&book)).await,
        routed.link
    );

    // Another computer under the old address (another host key for the name): refused.
    std::fs::write(
        &known_hosts,
        format!("{key_name} {}\n", public(&d.join("other"))),
    )
    .unwrap();
    let out = run(&routed.link);
    assert!(!out.status.success(), "accepted another host key");
    assert_ne!(String::from_utf8_lossy(&out.stdout).trim(), "reached");

    // No key known for the name: refused too, never asked or added.
    std::fs::write(&known_hosts, "").unwrap();
    let out = run(&routed.link);
    assert!(!out.status.success(), "accepted an unknown host key");
    assert_eq!(std::fs::read_to_string(&known_hosts).unwrap(), "");
}
