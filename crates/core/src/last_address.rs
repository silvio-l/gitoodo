//! The last working address of each remote machine (#2537), so a machine whose name stops
//! resolving (a `.local` name when multicast DNS drops out) is still reached.
//!
//! Before each connection [`route`] asks `ssh -G` what the target means (host name, port, host
//! key name; the user's ssh config applies) and resolves the name. When it resolves, the address
//! is remembered once the connection signed in ([`Learned::keep`]). When it does not, and an
//! address is known, `ssh` goes to that address with `HostKeyAlias` set to the name's host key
//! entry and `StrictHostKeyChecking=yes`: only the machine that holds the known key for the name
//! is accepted, never another computer that now has the old address.
//!
//! The book lives in the state folder ([`FILE`]), keyed by the host key name, so it needs no
//! fixed names, paths or accounts and works with every `ssh` that knows `-G` (OpenSSH on macOS,
//! Linux and Windows).

use std::collections::BTreeMap;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::orchestration::dispatch::satellite::Link;

/// File in the state folder that holds the book.
pub const FILE: &str = "host-addresses.json";

/// How long `ssh -G` and the name lookup may take before the name counts as unresolved.
const WAIT: Duration = Duration::from_secs(5);

/// What `ssh` makes of a target, from `ssh -G`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    /// The host name `ssh` connects to (after the user's config).
    pub hostname: String,
    pub port: u16,
    /// The name its host key is filed under in `known_hosts`.
    pub key_name: String,
    /// The connection goes through a jump host or a proxy command, which resolves the name
    /// itself: no address of this computer's network applies.
    pub proxied: bool,
}

/// Reads `ssh -G` output (`keyword value` per line). `None` without a host name.
#[must_use]
pub fn parse_config(output: &str) -> Option<Route> {
    let mut hostname = None;
    let mut port = 22;
    let mut alias = None;
    let mut proxied = false;
    for line in output.lines() {
        let Some((key, value)) = line.trim().split_once(' ') else {
            continue;
        };
        let value = value.trim();
        match key.to_ascii_lowercase().as_str() {
            "hostname" if !value.is_empty() => hostname = Some(value.to_owned()),
            "port" => port = value.parse().unwrap_or(22),
            "hostkeyalias" if !value.eq_ignore_ascii_case("none") => {
                alias = Some(value.to_owned());
            }
            "proxyjump" | "proxycommand" if !value.eq_ignore_ascii_case("none") => {
                proxied = true;
            }
            _ => {}
        }
    }
    let hostname = hostname?;
    // `ssh` files a key under the bare name on port 22, under `[name]:port` otherwise; a
    // `HostKeyAlias` is used as it is.
    let key_name = alias.unwrap_or_else(|| {
        if port == 22 {
            hostname.clone()
        } else {
            format!("[{hostname}]:{port}")
        }
    });
    Some(Route {
        hostname,
        port,
        key_name,
        proxied,
    })
}

/// The address worth keeping of those a name resolved to: IPv4 first (an IPv6 link-local address
/// needs its interface, which may change), else the first one.
#[must_use]
pub fn pick(addrs: &[SocketAddr]) -> Option<IpAddr> {
    addrs
        .iter()
        .map(SocketAddr::ip)
        .find(IpAddr::is_ipv4)
        .or_else(|| addrs.first().map(SocketAddr::ip))
}

/// The `ssh` options that send the connection to `address` and check the host key of
/// `key_name` there, strictly (an unknown or other key is refused, never asked or added).
#[must_use]
pub fn fallback_options(address: &str, key_name: &str) -> Vec<String> {
    [
        format!("HostName={address}"),
        format!("HostKeyAlias={key_name}"),
        "CheckHostIP=no".to_owned(),
        "StrictHostKeyChecking=yes".to_owned(),
    ]
    .into_iter()
    .flat_map(|o| ["-o".to_owned(), o])
    .collect()
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Book {
    #[serde(default)]
    hosts: BTreeMap<String, Entry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Entry {
    address: String,
    /// When it last worked (Unix seconds).
    seen: i64,
    /// The network card the machine was reached on, to wake it (#2539).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    nic: Option<crate::wake_on_lan::Nic>,
}

fn read(path: &Path) -> Book {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// The address last kept for the host key name `key_name`.
#[must_use]
pub fn known(path: &Path, key_name: &str) -> Option<String> {
    read(path).hosts.get(key_name).map(|e| e.address.clone())
}

/// Keeps `address` for `key_name` (atomic replace; nothing is written when it is already kept).
///
/// # Errors
/// The file cannot be written.
pub fn remember(path: &Path, key_name: &str, address: IpAddr) -> std::io::Result<()> {
    let mut book = read(path);
    let address = address.to_string();
    if book
        .hosts
        .get(key_name)
        .is_some_and(|e| e.address == address)
    {
        return Ok(());
    }
    let nic = book.hosts.get(key_name).and_then(|e| e.nic.clone());
    book.hosts.insert(
        key_name.to_owned(),
        Entry {
            address,
            seen: now(),
            nic,
        },
    );
    write(path, &book)
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// The network card kept for the host key name `key_name` (#2539).
#[must_use]
pub fn nic(path: &Path, key_name: &str) -> Option<crate::wake_on_lan::Nic> {
    read(path).hosts.get(key_name).and_then(|e| e.nic.clone())
}

/// Keeps the card `nic` the machine filed under `key_name` was reached on (call after a
/// successful sign-in only; nothing is written when it is already kept).
///
/// # Errors
/// The file cannot be written.
pub fn remember_nic(
    path: &Path,
    key_name: &str,
    nic: &crate::wake_on_lan::Nic,
) -> std::io::Result<()> {
    let mut book = read(path);
    if let Some(entry) = book.hosts.get_mut(key_name) {
        if entry.nic.as_ref() == Some(nic) {
            return Ok(());
        }
        entry.nic = Some(nic.clone());
    } else {
        book.hosts.insert(
            key_name.to_owned(),
            Entry {
                address: nic.address.clone(),
                seen: now(),
                nic: Some(nic.clone()),
            },
        );
    }
    write(path, &book)
}

fn write(path: &Path, book: &Book) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir)?;
    let mut staged = tempfile::NamedTempFile::new_in(dir)?;
    std::io::Write::write_all(&mut staged, &serde_json::to_vec_pretty(book)?)?;
    staged.persist(path).map_err(|e| e.error)?;
    Ok(())
}

/// The book of this installation, in its state folder.
#[must_use]
pub fn default_book() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(book) = TEST_BOOK.with(|book| book.borrow().clone()) {
        return Some(book);
    }
    crate::paths::state_dir().ok().map(|d| d.join(FILE))
}

#[cfg(test)]
thread_local! {
    /// Overrides the state directory's book for a test on the current thread.
    pub(crate) static TEST_BOOK: std::cell::RefCell<Option<PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

/// An address that answered for a name: kept only once the connection signed in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Learned {
    book: PathBuf,
    key_name: String,
    address: IpAddr,
}

impl Learned {
    /// Keeps the address (call after a successful sign-in only). A failure to write is logged,
    /// never fatal: the connection itself worked.
    pub fn keep(&self) {
        if let Err(e) = remember(&self.book, &self.key_name, self.address) {
            tracing::warn!(event = "remote.last_address_unsaved", error = %e, "cannot keep the last working address");
        }
    }
}

/// How to connect this time.
#[derive(Debug, Clone)]
pub struct Routed {
    /// `link` unchanged, or with the options for the last working address.
    pub link: Link,
    /// The address the name resolved to, to keep after the sign-in.
    pub learned: Option<Learned>,
    /// The kept address the connection goes to because the name did not resolve.
    pub fallback: Option<String>,
    /// The name the machine's host key is filed under: its entry in the book (#2539).
    pub key_name: Option<String>,
    /// The address the connection goes to, when known: the one the name resolved to, the kept
    /// one, or the target's own IP address.
    pub address: Option<IpAddr>,
}

/// Decides how to reach `link` with the book at `book` (see the module). Never fails: whatever
/// cannot be found out leaves the link as it is.
pub async fn route(program: &str, link: &Link, book: Option<&Path>) -> Routed {
    let unchanged = Routed {
        link: link.clone(),
        learned: None,
        fallback: None,
        key_name: None,
        address: None,
    };
    let Some(book) = book else {
        return unchanged;
    };
    if !link.extra.is_empty() {
        return unchanged;
    }
    let Some(route) = ask_config(program, link).await else {
        return unchanged;
    };
    if route.proxied {
        return unchanged;
    }
    if let Ok(address) = route.hostname.parse::<IpAddr>() {
        return Routed {
            key_name: Some(route.key_name),
            address: Some(address),
            ..unchanged
        };
    }
    let lookup = tokio::net::lookup_host((route.hostname.as_str(), route.port));
    let resolved = match tokio::time::timeout(WAIT, lookup).await {
        Ok(Ok(addrs)) => pick(&addrs.collect::<Vec<_>>()),
        _ => None,
    };
    if let Some(address) = resolved {
        return Routed {
            learned: Some(Learned {
                book: book.to_owned(),
                key_name: route.key_name.clone(),
                address,
            }),
            key_name: Some(route.key_name),
            address: Some(address),
            ..unchanged
        };
    }
    let Some(address) = known(book, &route.key_name) else {
        return Routed {
            key_name: Some(route.key_name),
            ..unchanged
        };
    };
    tracing::info!(event = "remote.last_address", host = %route.hostname, address = %address, "name does not resolve, trying the last working address");
    let mut routed = link.clone();
    routed.extra = fallback_options(&address, &route.key_name);
    Routed {
        link: routed,
        learned: None,
        address: address.parse().ok(),
        fallback: Some(address),
        key_name: Some(route.key_name),
    }
}

/// The link for one connection to `link` of any kind (a command, a copy, a terminal, a setup
/// step; #2537): through the last working address, pinned to the name's host key, when the name
/// does not resolve; else unchanged. The one place every `ssh`/`scp` to a worker machine goes
/// through, so none of them depends on the name alone. Only a signed-in handshake keeps a new
/// address ([`Learned::keep`]); these connections only use it.
pub async fn reach(program: &str, link: &Link) -> Link {
    reach_in(program, link, default_book().as_deref()).await
}

/// [`reach`] with the book at `book`.
pub async fn reach_in(program: &str, link: &Link, book: Option<&Path>) -> Link {
    route(program, link, book).await.link
}

/// [`reach`] for code that runs without an async runtime (one-shot commands). Inside a runtime
/// it cannot wait here and leaves the link unchanged.
#[must_use]
pub fn reach_blocking(program: &str, link: &Link) -> Link {
    if tokio::runtime::Handle::try_current().is_ok() {
        return link.clone();
    }
    match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime.block_on(reach(program, link)),
        Err(_) => link.clone(),
    }
}

/// `ssh -G` for the link's target and port: what the user's config makes of it.
async fn ask_config(program: &str, link: &Link) -> Option<Route> {
    let mut command = tokio::process::Command::new(program);
    command.arg("-G");
    if let Some(port) = link.port {
        command.args(["-p", &port.to_string()]);
    }
    command
        .args(["--", &link.target])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let output = tokio::time::timeout(WAIT, command.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_config(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_names_the_key_like_ssh() {
        let plain = parse_config("user me\nhostname box.local\nport 22\n").unwrap();
        assert_eq!(plain.key_name, "box.local");
        assert!(!plain.proxied);
        let port = parse_config("hostname box.local\nport 2222\n").unwrap();
        assert_eq!(port.key_name, "[box.local]:2222");
        let alias = parse_config("hostname box.local\nport 2222\nhostkeyalias box\n").unwrap();
        assert_eq!(alias.key_name, "box");
        let jump = parse_config("hostname box.local\nproxyjump gate\n").unwrap();
        assert!(jump.proxied);
        assert!(
            !parse_config("hostname box\nproxycommand none\n")
                .unwrap()
                .proxied
        );
        assert_eq!(parse_config("port 22\n"), None);
    }

    #[test]
    fn ipv4_is_kept_first() {
        let v6: SocketAddr = "[fe80::1]:22".parse().unwrap();
        let v4: SocketAddr = "192.168.1.5:22".parse().unwrap();
        assert_eq!(pick(&[v6, v4]), Some(v4.ip()));
        assert_eq!(pick(&[v6]), Some(v6.ip()));
        assert_eq!(pick(&[]), None);
    }

    #[test]
    fn fallback_pins_the_names_key() {
        let o = fallback_options("192.168.1.5", "[box.local]:2222");
        let pairs: Vec<&str> = o.chunks(2).map(|c| c[1].as_str()).collect();
        assert!(o.chunks(2).all(|c| c[0] == "-o"));
        assert_eq!(
            pairs,
            [
                "HostName=192.168.1.5",
                "HostKeyAlias=[box.local]:2222",
                "CheckHostIP=no",
                "StrictHostKeyChecking=yes"
            ]
        );
    }

    #[test]
    fn the_book_keeps_one_address_per_name() {
        let dir = tempfile::tempdir().unwrap();
        let book = dir.path().join("state").join(FILE);
        assert_eq!(known(&book, "box.local"), None);
        remember(&book, "box.local", "192.168.1.5".parse().unwrap()).unwrap();
        remember(&book, "other", "10.0.0.2".parse().unwrap()).unwrap();
        remember(&book, "box.local", "192.168.1.9".parse().unwrap()).unwrap();
        assert_eq!(known(&book, "box.local").as_deref(), Some("192.168.1.9"));
        assert_eq!(known(&book, "other").as_deref(), Some("10.0.0.2"));
    }

    /// #2537 for every connection: an unresolved name goes to the kept address with the name's
    /// key pinned; a resolving name, or none kept, leaves the link as it is.
    #[cfg(unix)]
    #[tokio::test]
    async fn every_connection_reaches_the_kept_address() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let ssh = dir.path().join("ssh");
        std::fs::write(
            &ssh,
            "#!/bin/sh\n[ \"$1\" = -G ] || exit 255\nshift\n[ \"$1\" = -p ] && shift 2\nprintf 'hostname %s\\nport 22\\n' \"${2#*@}\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap();
        let ssh = ssh.to_str().unwrap();
        let book = dir.path().join(FILE);
        let asleep = Link::key("me@gitoodo-worker.invalid");
        assert_eq!(reach_in(ssh, &asleep, Some(&book)).await, asleep);
        remember(
            &book,
            "gitoodo-worker.invalid",
            "192.0.2.7".parse().unwrap(),
        )
        .unwrap();
        let reached = reach_in(ssh, &asleep, Some(&book)).await;
        assert_eq!(reached.target, asleep.target);
        assert_eq!(
            reached.extra,
            fallback_options("192.0.2.7", "gitoodo-worker.invalid")
        );
        let exec = crate::orchestration::dispatch::satellite::ssh_exec_args(&reached, "true");
        assert!(exec.iter().any(|a| a == "HostName=192.0.2.7"), "{exec:?}");
        let copy = crate::orchestration::dispatch::satellite::scp_args("f", &reached, "r");
        assert!(
            copy.iter()
                .any(|a| a == "HostKeyAlias=gitoodo-worker.invalid"),
            "{copy:?}"
        );
        let awake = Link::key("me@localhost");
        assert_eq!(reach_in(ssh, &awake, Some(&book)).await, awake);
        assert_eq!(reach_in(ssh, &asleep, None).await, asleep);
    }
}
