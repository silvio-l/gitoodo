//! Waking a sleeping worker machine with Wake-on-LAN (#2539).
//!
//! The machine's own Gitoodo service names its network cards in the handshake ([`Nic`]: IPv4
//! address, prefix length and MAC address). The main host keeps the card it reached the machine
//! on next to the machine's last working address (`last_address`). When the machine later does
//! not answer (asleep or not on the network) and this computer is on the same network, it sends
//! a magic packet ([`magic_packet`]: 6 × `0xFF`, then the MAC address 16 times) as UDP broadcast
//! to port 9, to `255.255.255.255` and to the network's own broadcast address, and tries the
//! connection again a bounded number of times. Without a known MAC address or from another
//! network nothing is sent.
//!
//! Needs no privilege, fixed name, path or account: an unprivileged UDP socket with broadcast
//! on, on macOS, Linux and Windows. Whether the machine wakes is up to its firmware and network
//! card (Wake-on-LAN on; Wi-Fi cards often do not support it).

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// The UDP port magic packets go to (the "discard" port all Wake-on-LAN cards listen for).
pub const PORT: u16 = 9;

/// One network card of a machine as its service reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Nic {
    /// Its IPv4 address.
    pub address: String,
    /// The length of its network prefix (24 for `255.255.255.0`).
    pub prefix: u8,
    /// Its MAC address, `aa:bb:cc:dd:ee:ff`.
    pub mac: String,
}

/// Reads a MAC address written with `:` or `-` between the six bytes.
#[must_use]
pub fn parse_mac(text: &str) -> Option<[u8; 6]> {
    let parts: Vec<&str> = text.trim().split([':', '-']).collect();
    if parts.len() != 6 {
        return None;
    }
    let mut mac = [0_u8; 6];
    for (byte, part) in mac.iter_mut().zip(parts) {
        if part.len() != 2 {
            return None;
        }
        *byte = u8::from_str_radix(part, 16).ok()?;
    }
    Some(mac)
}

/// The MAC address as `aa:bb:cc:dd:ee:ff`.
#[must_use]
pub fn format_mac(mac: [u8; 6]) -> String {
    mac.iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// Whether a MAC address can belong to a card that wakes: not all zero, not a group address.
#[must_use]
pub fn usable_mac(mac: [u8; 6]) -> bool {
    mac != [0; 6] && mac[0] & 1 == 0
}

/// The magic packet for `mac`: six bytes `0xFF`, then the address sixteen times.
#[must_use]
pub fn magic_packet(mac: [u8; 6]) -> [u8; 102] {
    let mut packet = [0xFF_u8; 102];
    for chunk in packet[6..].as_chunks_mut::<6>().0 {
        *chunk = mac;
    }
    packet
}

/// The network mask of a prefix length.
#[must_use]
pub fn mask(prefix: u8) -> Ipv4Addr {
    match prefix {
        0 => Ipv4Addr::UNSPECIFIED,
        p if p >= 32 => Ipv4Addr::BROADCAST,
        p => Ipv4Addr::from(u32::MAX << (32 - u32::from(p))),
    }
}

/// The prefix length of a network mask (its leading ones).
#[must_use]
pub fn prefix_of(mask: Ipv4Addr) -> u8 {
    u8::try_from(u32::from(mask).leading_ones()).unwrap_or(32)
}

/// One IPv4 network this computer is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnNet {
    pub address: Ipv4Addr,
    pub prefix: u8,
}

impl OwnNet {
    pub(crate) fn contains(self, other: Ipv4Addr) -> bool {
        let m = u32::from(mask(self.prefix));
        u32::from(self.address) & m == u32::from(other) & m
    }

    pub(crate) fn broadcast(self) -> Ipv4Addr {
        Ipv4Addr::from(u32::from(self.address) | !u32::from(mask(self.prefix)))
    }
}

/// Where and what to send to wake a machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub mac: [u8; 6],
    /// The own address the packets leave from (the card on the machine's network).
    pub from: Ipv4Addr,
    /// The broadcast addresses they go to.
    pub to: Vec<SocketAddrV4>,
}

/// Whether and how to wake the machine whose card `nic` was kept (pure): only with a usable
/// MAC address and when one of `own` networks holds its address, the same network as the
/// machine's own prefix says (a /31 or /32 has no broadcast and is left alone).
#[must_use]
pub fn plan(nic: Option<&Nic>, own: &[OwnNet]) -> Option<Plan> {
    let nic = nic?;
    let mac = parse_mac(&nic.mac).filter(|m| usable_mac(*m))?;
    let address: Ipv4Addr = nic.address.parse().ok()?;
    if nic.prefix == 0 || nic.prefix > 30 {
        return None;
    }
    let net = own.iter().copied().find(|net| {
        net.prefix == nic.prefix
            && net.contains(address)
            && net.address != address
            && !net.address.is_loopback()
    })?;
    let mut to = vec![SocketAddrV4::new(Ipv4Addr::BROADCAST, PORT)];
    let subnet = SocketAddrV4::new(net.broadcast(), PORT);
    if !to.contains(&subnet) {
        to.push(subnet);
    }
    Some(Plan {
        mac,
        from: net.address,
        to,
    })
}

/// Sends the magic packet of `plan` to each of its addresses; the error of the last send that
/// failed when none went out.
///
/// # Errors
/// No packet could be sent.
pub fn send(plan: &Plan) -> std::io::Result<()> {
    let packet = magic_packet(plan.mac);
    let socket = UdpSocket::bind(SocketAddrV4::new(plan.from, 0))
        .or_else(|_| UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)))?;
    socket.set_broadcast(true)?;
    let mut sent = false;
    let mut last = None;
    for to in &plan.to {
        match socket.send_to(&packet, to) {
            Ok(_) => sent = true,
            Err(e) => last = Some(e),
        }
    }
    match (sent, last) {
        (false, Some(e)) => Err(e),
        _ => Ok(()),
    }
}

/// The IPv4 networks this computer is on now (loopback left out).
#[must_use]
pub fn own_networks() -> Vec<OwnNet> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback())
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(v4) => Some(OwnNet {
                address: v4.ip,
                prefix: prefix_of(v4.netmask),
            }),
            if_addrs::IfAddr::V6(_) => None,
        })
        .collect()
}

/// How long the cards this computer reports stay cached (the service answers a handshake every
/// few seconds; the cards rarely change).
const NICS_FRESH: Duration = Duration::from_secs(300);

static NICS: Mutex<Option<(Instant, Vec<Nic>)>> = Mutex::new(None);

/// The network cards of this computer with an IPv4 address and a MAC address, for the
/// handshake answer of its service. Cached for a few minutes.
#[must_use]
pub fn own_nics() -> Vec<Nic> {
    let mut cached = NICS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((at, nics)) = cached.as_ref()
        && at.elapsed() < NICS_FRESH
    {
        return nics.clone();
    }
    let nics = read_nics();
    *cached = Some((Instant::now(), nics.clone()));
    nics
}

#[cfg(unix)]
fn read_nics() -> Vec<Nic> {
    use std::collections::BTreeMap;
    let Ok(all) = nix::ifaddrs::getifaddrs() else {
        return Vec::new();
    };
    let mut macs: BTreeMap<String, [u8; 6]> = BTreeMap::new();
    let mut v4: Vec<(String, Ipv4Addr, u8)> = Vec::new();
    for entry in all {
        if entry
            .flags
            .contains(nix::net::if_::InterfaceFlags::IFF_LOOPBACK)
        {
            continue;
        }
        let Some(address) = entry.address.as_ref() else {
            continue;
        };
        if let Some(link) = address.as_link_addr()
            && let Some(mac) = link.addr()
        {
            macs.insert(entry.interface_name.clone(), mac);
        } else if let Some(ip) = address.as_sockaddr_in() {
            let prefix = entry
                .netmask
                .as_ref()
                .and_then(|m| m.as_sockaddr_in())
                .map_or(32, |m| prefix_of(m.ip()));
            v4.push((entry.interface_name.clone(), ip.ip(), prefix));
        }
    }
    v4.into_iter()
        .filter_map(|(name, address, prefix)| {
            let mac = macs.get(&name).copied().filter(|m| usable_mac(*m))?;
            Some(Nic {
                address: address.to_string(),
                prefix,
                mac: format_mac(mac),
            })
        })
        .collect()
}

#[cfg(windows)]
fn read_nics() -> Vec<Nic> {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let system = std::env::var_os("SystemRoot").map_or_else(
        || std::path::PathBuf::from(r"C:\Windows"),
        std::path::PathBuf::from,
    );
    let Ok(out) = std::process::Command::new(system.join("System32").join("getmac.exe"))
        .args(["/fo", "csv", "/nh", "/v"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return Vec::new();
    };
    let listed = String::from_utf8_lossy(&out.stdout);
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback())
        .filter_map(|i| {
            let if_addrs::IfAddr::V4(v4) = &i.addr else {
                return None;
            };
            let mac = getmac_mac(&listed, &i.name, &i.adapter_name)?;
            Some(Nic {
                address: v4.ip.to_string(),
                prefix: prefix_of(v4.netmask),
                mac: format_mac(mac),
            })
        })
        .collect()
}

#[cfg(not(any(unix, windows)))]
fn read_nics() -> Vec<Nic> {
    Vec::new()
}

/// The MAC address `getmac /fo csv /nh /v` lists for the adapter with the connection name
/// `name` or the transport `\Device\Tcpip_{GUID}` of `guid` (a Wi-Fi adapter lists no
/// transport; pure, so it is tested on every system).
#[must_use]
pub fn getmac_mac(listed: &str, name: &str, guid: &str) -> Option<[u8; 6]> {
    let guid = guid.trim().to_ascii_lowercase();
    let name = name.trim();
    listed.lines().find_map(|line| {
        let fields: Vec<&str> = line
            .trim()
            .split("\",\"")
            .map(|f| f.trim_matches('"'))
            .collect();
        let named = !name.is_empty() && fields.first().is_some_and(|f| *f == name);
        let carried = !guid.is_empty()
            && fields
                .iter()
                .any(|f| f.to_ascii_lowercase().contains(&guid));
        (named || carried)
            .then(|| fields.iter().find_map(|f| parse_mac(f)))
            .flatten()
            .filter(|m| usable_mac(*m))
    })
}

/// How long after a wake round that did not wake the machine no new round starts: it stays
/// bounded while the regular check keeps finding the machine away.
#[cfg(not(test))]
const PAUSE: Duration = Duration::from_secs(15 * 60);
#[cfg(test)]
const PAUSE: Duration = Duration::from_secs(3600);

#[derive(Clone, Copy)]
struct RoundState {
    started: Instant,
    running: bool,
}

static ROUNDS: Mutex<Option<HashMap<String, RoundState>>> = Mutex::new(None);

/// Active Wake-on-LAN round for one key; clears `running` on drop while keeping the timestamp.
pub struct RoundGuard {
    key: String,
}

impl Drop for RoundGuard {
    fn drop(&mut self) {
        if let Some(rounds) = ROUNDS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
            && let Some(state) = rounds.get_mut(&self.key)
        {
            state.running = false;
        }
    }
}

/// Starts a wake round for `key`. Unless `force` is set (an explicit manual or desktop retry),
/// returns `None` while an earlier round started less than [`PAUSE`] ago; an in-flight round is
/// never overlapped even with `force`.
#[must_use]
pub fn start_round(key: &str, force: bool) -> Option<RoundGuard> {
    let mut rounds = ROUNDS.lock().unwrap_or_else(PoisonError::into_inner);
    let rounds = rounds.get_or_insert_with(HashMap::new);
    if let Some(state) = rounds.get(key)
        && (state.running || (!force && state.started.elapsed() < PAUSE))
    {
        return None;
    }
    rounds.insert(
        key.to_owned(),
        RoundState {
            started: Instant::now(),
            running: true,
        },
    );
    Some(RoundGuard {
        key: key.to_owned(),
    })
}

/// Starts a wake round for the machine filed under `key`: `false` when one started less than
/// [`PAUSE`] ago (it runs, or it did not wake the machine), so connections at the same time
/// send no second round.
#[must_use]
pub fn begin_round(key: &str) -> bool {
    start_round(key, false).is_some()
}

/// The machine filed under `key` was reached: its next outage may wake it at once.
pub fn reached(key: &str) {
    if let Some(rounds) = ROUNDS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_mut()
    {
        rounds.remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nic(address: &str, prefix: u8, mac: &str) -> Nic {
        Nic {
            address: address.into(),
            prefix,
            mac: mac.into(),
        }
    }

    fn net(address: &str, prefix: u8) -> OwnNet {
        OwnNet {
            address: address.parse().unwrap(),
            prefix,
        }
    }

    #[test]
    fn the_magic_packet_is_six_ff_and_sixteen_times_the_mac() {
        let mac = [0x00, 0x11, 0x22, 0x33, 0x44, 0x55];
        let packet = magic_packet(mac);
        assert_eq!(packet.len(), 6 + 16 * 6);
        assert_eq!(packet[..6], [0xFF; 6]);
        for chunk in packet[6..].chunks(6) {
            assert_eq!(chunk, mac);
        }
    }

    #[test]
    fn mac_addresses_read_and_write() {
        assert_eq!(
            parse_mac("AA-bb-01-02-03-04"),
            Some([0xAA, 0xBB, 1, 2, 3, 4])
        );
        assert_eq!(
            parse_mac("aa:bb:01:02:03:04"),
            Some([0xAA, 0xBB, 1, 2, 3, 4])
        );
        assert_eq!(parse_mac("aa:bb:01:02:03"), None);
        assert_eq!(parse_mac("aa:bb:01:02:03:zz"), None);
        assert_eq!(parse_mac("aabb:01:02:03:04:05"), None);
        assert_eq!(format_mac([0xAA, 0xBB, 1, 2, 3, 4]), "aa:bb:01:02:03:04");
        assert!(!usable_mac([0; 6]));
        assert!(!usable_mac([0x01, 0, 0x5e, 0, 0, 1]));
        assert!(usable_mac([0x02, 0, 0, 0, 0, 1]));
    }

    #[test]
    fn masks_and_prefixes() {
        assert_eq!(mask(24), Ipv4Addr::new(255, 255, 255, 0));
        assert_eq!(mask(0), Ipv4Addr::UNSPECIFIED);
        assert_eq!(mask(32), Ipv4Addr::BROADCAST);
        assert_eq!(prefix_of(Ipv4Addr::new(255, 255, 252, 0)), 22);
        assert_eq!(
            net("192.168.50.10", 24).broadcast(),
            Ipv4Addr::new(192, 168, 50, 255)
        );
    }

    /// #2539: a packet only with a known MAC address and from the same network.
    #[test]
    fn a_wake_needs_the_mac_and_the_same_network() {
        let own = [net("10.8.0.2", 24), net("192.168.50.10", 24)];
        let worker = nic("192.168.50.42", 24, "aa:bb:cc:dd:ee:f0");
        let plan = plan(Some(&worker), &own).expect("same network, MAC known");
        assert_eq!(plan.mac, [0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xF0]);
        assert_eq!(plan.from, Ipv4Addr::new(192, 168, 50, 10));
        assert_eq!(
            plan.to,
            [
                SocketAddrV4::new(Ipv4Addr::BROADCAST, PORT),
                SocketAddrV4::new(Ipv4Addr::new(192, 168, 50, 255), PORT)
            ]
        );
        // No MAC known.
        assert_eq!(super::plan(None, &own), None);
        assert_eq!(super::plan(Some(&nic("192.168.50.42", 24, "")), &own), None);
        assert_eq!(
            super::plan(Some(&nic("192.168.50.42", 24, "00:00:00:00:00:00")), &own),
            None
        );
        // Another network: elsewhere, or the same numbers with another prefix.
        assert_eq!(super::plan(Some(&worker), &[net("192.168.1.10", 24)]), None);
        assert_eq!(
            super::plan(Some(&worker), &[net("192.168.50.10", 16)]),
            None
        );
        assert_eq!(super::plan(Some(&worker), &[]), None);
        // Its own address here is no other machine; a point-to-point link has no broadcast.
        assert_eq!(
            super::plan(Some(&worker), &[net("192.168.50.42", 24)]),
            None
        );
        assert_eq!(
            super::plan(Some(&nic("192.168.50.42", 32, "aa:bb:cc:dd:ee:f0")), &own),
            None
        );
    }

    #[test]
    fn a_packet_goes_out() {
        let listener = UdpSocket::bind("127.0.0.1:0").unwrap();
        listener
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let std::net::SocketAddr::V4(at) = listener.local_addr().unwrap() else {
            panic!("not IPv4");
        };
        let mac = [0x02, 1, 2, 3, 4, 5];
        send(&Plan {
            mac,
            from: Ipv4Addr::LOCALHOST,
            to: vec![at],
        })
        .unwrap();
        let mut got = [0_u8; 200];
        let n = listener.recv(&mut got).unwrap();
        assert_eq!(got[..n], magic_packet(mac));
    }

    #[test]
    fn getmac_names_the_card_by_its_name_or_transport() {
        // As a German Windows 11 lists it: Wi-Fi without a transport, Ethernet with one.
        let listed = "\"WLAN\",\"Intel(R) Wi-Fi 6 AX201 160MHz\",\"00-A5-54-54-BE-1F\",\"Nicht zutreffend\"\r\n\"Ethernet\",\"Intel(R) Ethernet Connection\",\"3C-52-82-11-22-33\",\"\\Device\\Tcpip_{1A2B3C4D-0000-1111-2222-333344445555}\"\r\n\"Bluetooth-Netzwerkverbindung\",\"Bluetooth Device (Personal Area Network)\",\"00-A5-54-54-BE-23\",\"Medien ausgeworfen\"\r\n";
        assert_eq!(
            getmac_mac(listed, "WLAN", "{9B769D1B-3245-4AB8-A1E9-710AD8E38248}"),
            Some([0x00, 0xA5, 0x54, 0x54, 0xBE, 0x1F])
        );
        assert_eq!(
            getmac_mac(listed, "Renamed", "{1a2b3c4d-0000-1111-2222-333344445555}"),
            Some([0x3C, 0x52, 0x82, 0x11, 0x22, 0x33])
        );
        assert_eq!(
            getmac_mac(
                listed,
                "LAN-Verbindung* 1",
                "{ffffffff-0000-1111-2222-333344445555}"
            ),
            None
        );
        assert_eq!(getmac_mac(listed, "", ""), None);
    }

    #[test]
    fn a_round_is_not_repeated_until_the_machine_was_reached() {
        let key = "round-test.invalid";
        assert!(begin_round(key));
        assert!(!begin_round(key));
        // An explicit retry may start a new round once the first ended, without overlapping one.
        let active = start_round(key, true).expect("explicit retry after finished round");
        assert!(start_round(key, true).is_none(), "no overlap while running");
        drop(active);
        assert!(start_round(key, true).is_some());
        reached(key);
        assert!(begin_round(key));
        reached(key);
    }

    #[test]
    fn this_computer_names_its_cards() {
        for nic in own_nics() {
            assert!(nic.address.parse::<Ipv4Addr>().is_ok(), "{nic:?}");
            assert!(parse_mac(&nic.mac).is_some_and(usable_mac), "{nic:?}");
        }
    }
}
