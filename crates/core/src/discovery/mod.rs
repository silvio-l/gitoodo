//! Machine suggestions for the "Add remote machine" assistant (#440). Before any search the
//! assistant lists what this computer's SSH setup already knows ([`ssh_files`]); on request it
//! adds the SSH machines of the local network ([`network`]). Suggestions are de-duplicated by
//! address and port and carry every source they came from.

pub mod network;
pub mod ssh_files;

use std::collections::HashSet;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use serde::Serialize;

use network::{Announced, ProbeLimits};
use ssh_files::{KnownHosts, config_hosts, parse_known_hosts};

/// Where a suggestion came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// A `Host` alias of `~/.ssh/config`.
    SshConfig,
    /// A readable entry of `~/.ssh/known_hosts`.
    KnownHosts,
    /// Answered the network search (TCP probe or mDNS announcement).
    Network,
}

/// One machine the assistant offers; picking it fills the manual entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Suggestion {
    /// A valid Gitoodo machine name derived from the alias or host name (may be empty).
    pub name: String,
    /// What the user recognises: the alias, announced host name or the address.
    pub label: String,
    /// What goes into the host field: the ssh config alias (so `ssh` applies its whole `Host`
    /// block), else the address or name.
    pub host: String,
    /// Where it points: the alias's `HostName`, else the same as `host`.
    pub address: String,
    pub port: u16,
    pub user: Option<String>,
    pub identity_file: Option<String>,
    pub sources: Vec<Source>,
    /// Found in `known_hosts`, readable or hashed: this computer has its host key.
    pub connected_before: bool,
    /// Every name the machine goes by here (alias, `HostName`, `HostKeyAlias`), so other sources
    /// naming any of them merge into this row.
    #[serde(skip)]
    pub names: Vec<String>,
}

impl Suggestion {
    /// Whether `name` on `port` is this machine.
    fn is(&self, name: &str, port: u16) -> bool {
        self.port == port && (same(&self.host, name) || self.names.iter().any(|n| same(n, name)))
    }
}

/// A Gitoodo machine name (lowercase letters, digits, dashes, at most 32) from the first label
/// of `text`; empty when nothing usable is left or the result is the reserved `local`.
#[must_use]
pub fn suggested_name(text: &str) -> String {
    let first = if text.parse::<std::net::IpAddr>().is_ok() {
        text
    } else {
        text.split('.').next().unwrap_or(text)
    };
    let mut name = String::new();
    for c in first.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            name.push(c);
        } else if !name.ends_with('-') {
            name.push('-');
        }
    }
    let name: String = name.trim_matches('-').chars().take(32).collect();
    let name = name.trim_end_matches('-').to_owned();
    if name == "local" { String::new() } else { name }
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// What the SSH setup below `home` knows: config aliases first, then readable `known_hosts`
/// names that no alias already covers. Returns the parsed `known_hosts` for later marking.
#[must_use]
pub fn known_machines(home: &Path) -> (Vec<Suggestion>, KnownHosts) {
    let ssh = home.join(".ssh");
    let known =
        parse_known_hosts(&std::fs::read_to_string(ssh.join("known_hosts")).unwrap_or_default());
    let mut list: Vec<Suggestion> = Vec::new();
    for h in config_hosts(&ssh.join("config"), home) {
        let port = h.port.unwrap_or(22);
        // Two aliases for one address and port are one machine; the first alias names it.
        if list.iter().any(|s| s.is(&h.host_name, port)) {
            continue;
        }
        let mut names = vec![h.alias.clone(), h.host_name.clone()];
        names.extend(h.host_key_alias.clone());
        list.push(Suggestion {
            name: suggested_name(&h.alias),
            connected_before: names.iter().any(|n| known.contains(n, port)),
            label: h.alias.clone(),
            host: h.alias,
            address: h.host_name,
            port,
            user: h.user,
            identity_file: h.identity_file,
            sources: vec![Source::SshConfig],
            names,
        });
    }
    for entry in &known.plain {
        if let Some(found) = list.iter_mut().find(|s| s.is(&entry.host, entry.port)) {
            found.connected_before = true;
            if !found.sources.contains(&Source::KnownHosts) {
                found.sources.push(Source::KnownHosts);
            }
            continue;
        }
        list.push(Suggestion {
            name: suggested_name(&entry.host),
            label: entry.host.clone(),
            host: entry.host.clone(),
            address: entry.host.clone(),
            port: entry.port,
            user: None,
            identity_file: None,
            sources: vec![Source::KnownHosts],
            connected_before: true,
            names: Vec::new(),
        });
    }
    (list, known)
}

/// Adds one network hit: merges into a suggestion with the same address (or announced name) and
/// port, otherwise appends a new one.
fn add_found(
    list: &mut Vec<Suggestion>,
    known: &KnownHosts,
    address: &str,
    port: u16,
    name: Option<&str>,
) {
    let hit = list
        .iter_mut()
        .find(|s| s.is(address, port) || name.is_some_and(|n| s.is(n, port)));
    if let Some(found) = hit {
        if !found.sources.contains(&Source::Network) {
            found.sources.push(Source::Network);
        }
        found.connected_before |= known.contains(address, port);
        return;
    }
    list.push(Suggestion {
        name: suggested_name(name.unwrap_or(address)),
        label: name.unwrap_or(address).to_owned(),
        host: address.to_owned(),
        address: address.to_owned(),
        port,
        user: None,
        identity_file: None,
        sources: vec![Source::Network],
        names: name.map(str::to_owned).into_iter().collect(),
        connected_before: known.contains(address, port)
            || name.is_some_and(|n| known.contains(n, port)),
    });
}

/// Merges the network results into `list`: announced services first (they bring a name), then
/// the plain TCP hits.
pub fn merge_found(
    list: &mut Vec<Suggestion>,
    known: &KnownHosts,
    probed: &[SocketAddr],
    announced: &[Announced],
) {
    let mut named = HashSet::new();
    for a in announced {
        let address = a.address.to_string();
        add_found(list, known, &address, a.port, Some(&a.host_name));
        named.insert((address, a.port));
    }
    for addr in probed {
        let address = addr.ip().to_string();
        if !named.contains(&(address.clone(), addr.port())) {
            add_found(list, known, &address, addr.port(), None);
        }
    }
}

/// The SSH machines among `targets` plus the announced ones (collected while the probe runs),
/// merged into the known machines of `home`.
pub async fn search(
    home: &Path,
    targets: Vec<SocketAddr>,
    limits: ProbeLimits,
    announced: impl Future<Output = Vec<Announced>>,
    cancel: Arc<AtomicBool>,
    progress: impl Fn(usize, usize) + Send + Sync + 'static,
) -> Vec<Suggestion> {
    let (probed, announced) =
        tokio::join!(network::probe(targets, limits, cancel, progress), announced);
    let (mut list, known) = known_machines(home);
    merge_found(&mut list, &known, &probed, &announced);
    list
}
