//! The local network search for SSH machines (#440): addresses of this computer's own subnets
//! (at most a /24 each), a TCP probe that only counts a port as SSH when it greets with `SSH-`,
//! and the `_ssh._tcp` / `_sftp-ssh._tcp` services announced over mDNS. Runs only when the user
//! starts it; bounded concurrency, short timeouts and a cancel flag.

use std::collections::BTreeSet;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use tokio::io::AsyncReadExt as _;
use tokio::net::TcpStream;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

/// Smallest prefix scanned per interface; a wider network is narrowed to the /24 around us.
const MIN_PREFIX: u8 = 24;

/// How the probe behaves; tests shorten the timeouts.
#[derive(Debug, Clone, Copy)]
pub struct ProbeLimits {
    /// Connections in flight at once.
    pub concurrency: usize,
    /// Time for the TCP handshake.
    pub connect_timeout: Duration,
    /// Time for the server's `SSH-` greeting after connecting.
    pub banner_timeout: Duration,
}

impl Default for ProbeLimits {
    fn default() -> Self {
        Self {
            concurrency: 64,
            connect_timeout: Duration::from_millis(500),
            banner_timeout: Duration::from_millis(1500),
        }
    }
}

/// The addresses to probe for one IPv4 interface: its subnet without network, broadcast and
/// itself, capped to the /24 around the address. Loopback and link-local yield nothing.
#[must_use]
pub fn subnet_hosts(ip: Ipv4Addr, netmask: Ipv4Addr) -> Vec<Ipv4Addr> {
    if ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() {
        return Vec::new();
    }
    let prefix = u8::try_from(u32::from(netmask).leading_ones())
        .unwrap_or(32)
        .max(MIN_PREFIX);
    if prefix >= 31 {
        return Vec::new();
    }
    let mask = u32::MAX << (32 - u32::from(prefix));
    let network = u32::from(ip) & mask;
    let broadcast = network | !mask;
    ((network + 1)..broadcast)
        .map(Ipv4Addr::from)
        .filter(|a| *a != ip)
        .collect()
}

/// The probe targets of every private IPv4 interface of this computer, de-duplicated.
#[must_use]
pub fn local_targets() -> Vec<Ipv4Addr> {
    let mut targets = BTreeSet::new();
    for iface in if_addrs::get_if_addrs().unwrap_or_default() {
        if let if_addrs::IfAddr::V4(v4) = iface.addr
            && v4.ip.is_private()
        {
            targets.extend(subnet_hosts(v4.ip, v4.netmask));
        }
    }
    targets.into_iter().collect()
}

/// Whether `addr` accepts a TCP connection and greets like an SSH server.
async fn speaks_ssh(addr: SocketAddr, limits: ProbeLimits) -> bool {
    let Ok(Ok(mut stream)) =
        tokio::time::timeout(limits.connect_timeout, TcpStream::connect(addr)).await
    else {
        return false;
    };
    let mut buf = [0_u8; 4];
    matches!(
        tokio::time::timeout(limits.banner_timeout, stream.read_exact(&mut buf)).await,
        Ok(Ok(_))
    ) && &buf == b"SSH-"
}

/// Probes `targets` and returns the ones that answered as SSH, in input order. `progress` gets
/// (done, total) after every finished probe; once `cancel` is set no new probe starts.
pub async fn probe(
    targets: Vec<SocketAddr>,
    limits: ProbeLimits,
    cancel: Arc<AtomicBool>,
    progress: impl Fn(usize, usize) + Send + Sync + 'static,
) -> Vec<SocketAddr> {
    let total = targets.len();
    let done = Arc::new(AtomicUsize::new(0));
    let gate = Arc::new(Semaphore::new(limits.concurrency.max(1)));
    let progress = Arc::new(progress);
    let mut tasks = JoinSet::new();
    for (index, addr) in targets.into_iter().enumerate() {
        let (gate, cancel, done, progress) =
            (gate.clone(), cancel.clone(), done.clone(), progress.clone());
        tasks.spawn(async move {
            let Ok(_permit) = gate.acquire_owned().await else {
                return None;
            };
            let found = !cancel.load(Ordering::Relaxed) && speaks_ssh(addr, limits).await;
            progress(done.fetch_add(1, Ordering::Relaxed) + 1, total);
            found.then_some((index, addr))
        });
    }
    let mut found: Vec<(usize, SocketAddr)> =
        tasks.join_all().await.into_iter().flatten().collect();
    found.sort_unstable();
    found.into_iter().map(|(_, addr)| addr).collect()
}

/// One SSH service announced over mDNS.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Announced {
    /// Host name without the trailing dot, e.g. `nas.local`.
    pub host_name: String,
    pub address: Ipv4Addr,
    pub port: u16,
}

/// mDNS service types that mean "SSH runs here".
const SSH_SERVICES: [&str; 2] = ["_ssh._tcp.local.", "_sftp-ssh._tcp.local."];

/// Listens for announced SSH services for up to `window`; returns early when `cancel` is set.
/// Blocking; call it from a blocking task. A failing mDNS socket just yields nothing.
#[must_use]
pub fn browse_mdns(window: Duration, cancel: &AtomicBool) -> Vec<Announced> {
    let Ok(daemon) = mdns_sd::ServiceDaemon::new() else {
        return Vec::new();
    };
    let receivers: Vec<_> = SSH_SERVICES
        .iter()
        .filter_map(|service| daemon.browse(service).ok())
        .collect();
    let mut found = Vec::new();
    let end = Instant::now() + window;
    while Instant::now() < end && !cancel.load(Ordering::Relaxed) {
        for receiver in &receivers {
            while let Ok(event) = receiver.recv_timeout(Duration::from_millis(50)) {
                if let mdns_sd::ServiceEvent::ServiceResolved(info) = event {
                    let host_name = info.get_hostname().trim_end_matches('.').to_owned();
                    for address in info.get_addresses_v4() {
                        let entry = Announced {
                            host_name: host_name.clone(),
                            address,
                            port: info.get_port(),
                        };
                        if !found.contains(&entry) {
                            found.push(entry);
                        }
                    }
                }
            }
        }
    }
    drop(daemon.shutdown());
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subnet_is_capped_to_the_own_24() {
        let hosts = subnet_hosts(Ipv4Addr::new(10, 1, 2, 3), Ipv4Addr::new(255, 0, 0, 0));
        assert_eq!(hosts.len(), 253);
        assert_eq!(hosts.first(), Some(&Ipv4Addr::new(10, 1, 2, 1)));
        assert_eq!(hosts.last(), Some(&Ipv4Addr::new(10, 1, 2, 254)));
        assert!(!hosts.contains(&Ipv4Addr::new(10, 1, 2, 3)));
        let small = subnet_hosts(
            Ipv4Addr::new(192, 168, 5, 9),
            Ipv4Addr::new(255, 255, 255, 248),
        );
        assert_eq!(small.len(), 5);
        assert!(subnet_hosts(Ipv4Addr::LOCALHOST, Ipv4Addr::new(255, 0, 0, 0)).is_empty());
        assert!(
            subnet_hosts(Ipv4Addr::new(169, 254, 1, 1), Ipv4Addr::new(255, 255, 0, 0)).is_empty()
        );
    }
}
