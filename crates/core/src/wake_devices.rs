//! Devices a person wakes with Wake-on-LAN from Gitoodo: by hand from the settings, and when
//! Gitoodo starts for the devices marked so (test devices, a build box, a NAS).
//!
//! The list lives in the config folder (`wake-devices.json`). A device is named by its MAC
//! address; the IPv4 address it was last seen at is only shown. The magic packet
//! ([`crate::wake_on_lan::magic_packet`]) goes out as UDP broadcast to port 9 on every IPv4
//! network this computer is on, so the device wakes whichever of them it sleeps in.
//!
//! The scan offers the devices on this computer's networks: one empty UDP datagram to port 9 of
//! every address of each network (a /24 around this computer's address on larger ones) makes the
//! system resolve their MAC addresses, which the neighbour table then lists (`arp -a` on macOS
//! and Windows, `/proc/net/arp` on Linux). It needs no privilege, account or fixed name.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::wake_on_lan::{self, OwnNet, PORT};

/// The list's file in the config folder.
pub const FILE: &str = "wake-devices.json";

/// One device to wake.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Device {
    /// The name the person gave it.
    pub name: String,
    /// Its MAC address, `aa:bb:cc:dd:ee:ff`.
    pub mac: String,
    /// The IPv4 address it was last seen at, if known (shown only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// Woken each time Gitoodo starts.
    pub on_start: bool,
}

/// The saved list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub devices: Vec<Device>,
}

/// Why a list was not saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SaveError {
    /// The MAC address of the device at `index` is not one a card can have.
    Mac { index: usize },
    /// The file could not be written.
    Write { message: String },
}

fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// The saved list; an empty one when there is none or the file cannot be read.
#[must_use]
pub fn load(dir: &Path) -> Config {
    let Ok(text) = std::fs::read(path(dir)) else {
        return Config::default();
    };
    serde_json::from_slice(&text).unwrap_or_else(|e| {
        tracing::warn!(event = "wake_devices.unreadable", error = %e, "the Wake-on-LAN device list cannot be read");
        Config::default()
    })
}

/// Reads a MAC address written with `:`, `-` or nothing between the bytes, with one or two hex
/// digits per byte where separated (`arp` on macOS writes `0:1b:…`).
#[must_use]
pub fn parse_mac_loose(text: &str) -> Option<[u8; 6]> {
    let text = text.trim();
    let parts: Vec<&str> = if text.contains([':', '-']) {
        text.split([':', '-']).collect()
    } else if text.len() == 12 {
        (0..6).map(|i| &text[i * 2..i * 2 + 2]).collect()
    } else {
        return None;
    };
    if parts.len() != 6 {
        return None;
    }
    let mut mac = [0_u8; 6];
    for (byte, part) in mac.iter_mut().zip(parts) {
        if part.is_empty() || part.len() > 2 || !part.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        *byte = u8::from_str_radix(part, 16).ok()?;
    }
    Some(mac)
}

/// The list as it is saved (pure): names trimmed (an empty one becomes the MAC address), MAC
/// addresses written the same way, the second entry of one MAC address dropped.
///
/// # Errors
/// A MAC address that is not one a network card can have.
pub fn normalize(config: Config) -> Result<Config, SaveError> {
    let mut devices: Vec<Device> = Vec::new();
    for (index, device) in config.devices.into_iter().enumerate() {
        let mac = parse_mac_loose(&device.mac)
            .filter(|m| wake_on_lan::usable_mac(*m))
            .ok_or(SaveError::Mac { index })?;
        let mac = wake_on_lan::format_mac(mac);
        if devices.iter().any(|d| d.mac == mac) {
            continue;
        }
        let name = device.name.trim();
        devices.push(Device {
            name: if name.is_empty() {
                mac.clone()
            } else {
                name.to_owned()
            },
            address: device
                .address
                .filter(|a| a.trim().parse::<Ipv4Addr>().is_ok())
                .map(|a| a.trim().to_owned()),
            mac,
            on_start: device.on_start,
        });
    }
    Ok(Config { devices })
}

/// Saves the list and returns it as saved.
///
/// # Errors
/// An invalid MAC address or a file that cannot be written.
pub fn save(dir: &Path, config: Config) -> Result<Config, SaveError> {
    let config = normalize(config)?;
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let mut staged = tempfile::NamedTempFile::new_in(dir)?;
        std::io::Write::write_all(&mut staged, &serde_json::to_vec_pretty(&config)?)?;
        staged.persist(path(dir)).map_err(|e| e.error)?;
        Ok(())
    };
    write().map_err(|e| SaveError::Write {
        message: e.to_string(),
    })?;
    Ok(config)
}

/// The networks a magic packet can go to: IPv4 with a broadcast address (prefix 1 to 30).
fn wake_networks(own: &[OwnNet]) -> Vec<OwnNet> {
    own.iter()
        .copied()
        .filter(|n| (1..=30).contains(&n.prefix) && !n.address.is_loopback())
        .filter(|n| !n.address.is_link_local())
        .collect()
}

/// Sends the magic packet for `mac` on every network this computer is on; how many networks it
/// went out on.
///
/// # Errors
/// No network to send on, or no packet could be sent.
pub fn wake(mac: [u8; 6]) -> std::io::Result<usize> {
    let nets = wake_networks(&wake_on_lan::own_networks());
    if nets.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NetworkUnreachable,
            "this computer is on no IPv4 network",
        ));
    }
    let mut sent = 0;
    let mut last = None;
    for net in nets {
        let mut to = vec![SocketAddrV4::new(Ipv4Addr::BROADCAST, PORT)];
        to.push(SocketAddrV4::new(net.broadcast(), PORT));
        match wake_on_lan::send(&wake_on_lan::Plan {
            mac,
            from: net.address,
            to,
        }) {
            Ok(()) => sent += 1,
            Err(e) => last = Some(e),
        }
    }
    match (sent, last) {
        (0, Some(e)) => Err(e),
        (n, _) => Ok(n),
    }
}

/// Wakes the devices marked for the start (blocking; run it on its own thread): waits up to a
/// minute for a network, then sends three rounds a few seconds apart, since a card that just
/// lost its link may miss the first.
pub fn wake_at_start(dir: &Path) {
    let devices: Vec<Device> = load(dir)
        .devices
        .into_iter()
        .filter(|d| d.on_start)
        .collect();
    if devices.is_empty() {
        return;
    }
    for _ in 0..30 {
        if !wake_networks(&wake_on_lan::own_networks()).is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    for round in 1..=3 {
        for device in &devices {
            let Some(mac) = parse_mac_loose(&device.mac) else {
                continue;
            };
            match wake(mac) {
                Ok(nets) => {
                    if round == 1 {
                        tracing::info!(event = "wake_devices.start_sent", mac = %device.mac, nets, "sent Wake-on-LAN at start");
                    }
                }
                Err(e) => {
                    tracing::warn!(event = "wake_devices.start_failed", mac = %device.mac, error = %e, "cannot send Wake-on-LAN at start");
                }
            }
        }
        if round < 3 {
            std::thread::sleep(Duration::from_secs(3));
        }
    }
}

/// A device the scan found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Found {
    pub address: String,
    pub mac: String,
    /// Its name, where one of the sources of [`crate::device_names`] or the system's neighbour
    /// table names it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// What the device says it is (UPnP name or model), where that says more than the name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// One neighbour of a neighbour table listing (pure): IPv4 address, MAC address and, where the
/// line starts with one, the host name (`name (192.168.50.2) at 0:1b:…` on macOS, `  192.168.50.2
/// 00-1b-…  dynamic` on Windows, `/proc/net/arp` on Linux).
#[must_use]
pub fn parse_neighbors(text: &str) -> Vec<(Ipv4Addr, [u8; 6], Option<String>)> {
    let mut found = Vec::new();
    for line in text.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let mut address = None;
        let mut mac = None;
        let mut name = None;
        for (i, token) in tokens.iter().enumerate() {
            let bare = token.trim_matches(|c| c == '(' || c == ')');
            if address.is_none()
                && let Ok(ip) = bare.parse::<Ipv4Addr>()
            {
                address = Some(ip);
                if i == 1 && token.starts_with('(') {
                    let first = tokens[0];
                    if first != "?" {
                        name = Some(first.trim_end_matches('.').to_owned());
                    }
                }
                continue;
            }
            if mac.is_none()
                && bare.contains([':', '-'])
                && let Some(m) = parse_mac_loose(bare)
            {
                mac = Some(m);
            }
        }
        if let (Some(address), Some(mac)) = (address, mac)
            && wake_on_lan::usable_mac(mac)
        {
            found.push((address, mac, name));
        }
    }
    found
}

/// The addresses the scan knocks at in `net`: all of a /22 or smaller network, otherwise the /24
/// around this computer's address; neither the network's nor its broadcast address nor its own.
fn sweep_targets(net: OwnNet) -> Vec<Ipv4Addr> {
    let net = if net.prefix < 22 {
        OwnNet {
            address: net.address,
            prefix: 24,
        }
    } else {
        net
    };
    let mask = u32::from(wake_on_lan::mask(net.prefix));
    let base = u32::from(net.address) & mask;
    let last = base | !mask;
    ((base + 1)..last)
        .map(Ipv4Addr::from)
        .filter(|a| *a != net.address)
        .collect()
}

/// The neighbour table of this computer as text, with host names where the system adds them.
fn neighbor_table() -> String {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/net/arp").unwrap_or_default()
    }
    #[cfg(target_os = "macos")]
    {
        run_arp(&["-an"], Duration::from_secs(5)).unwrap_or_default()
    }
    #[cfg(windows)]
    {
        run_arp(&["-a"], Duration::from_secs(10)).unwrap_or_default()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        String::new()
    }
}

/// Output of `arp` with `args`, `None` when it does not finish in time.
#[cfg(any(target_os = "macos", windows))]
fn run_arp(args: &[&str], limit: Duration) -> Option<String> {
    use std::process::{Command, Stdio};
    #[cfg(target_os = "macos")]
    let mut command = Command::new("/usr/sbin/arp");
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let system = std::env::var_os("SystemRoot")
            .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
        let mut c = Command::new(system.join("System32").join("ARP.EXE"));
        c.creation_flags(CREATE_NO_WINDOW);
        c
    };
    let mut child = command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stdout, &mut out);
        out
    });
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < limit => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    reader
        .join()
        .ok()
        .map(|out| String::from_utf8_lossy(&out).into_owned())
}

/// Scans this computer's IPv4 networks for devices (blocking, a few seconds): knocks at every
/// address so the system learns their MAC addresses, then reads its neighbour table. Sorted by
/// address; this computer's own cards are left out.
#[must_use]
pub fn scan() -> Vec<Found> {
    let nets = wake_networks(&wake_on_lan::own_networks());
    for net in &nets {
        let Ok(socket) = UdpSocket::bind(SocketAddrV4::new(net.address, 0)) else {
            continue;
        };
        for target in sweep_targets(*net) {
            let _ = socket.send_to(&[], SocketAddrV4::new(target, PORT));
        }
    }
    if !nets.is_empty() {
        std::thread::sleep(Duration::from_millis(2500));
    }
    let own: Vec<Ipv4Addr> = nets.iter().map(|n| n.address).collect();
    let mut neighbors: BTreeMap<u32, (Ipv4Addr, [u8; 6], Option<String>)> = BTreeMap::new();
    for (address, mac, name) in parse_neighbors(&neighbor_table()) {
        if own.contains(&address)
            || !nets
                .iter()
                .any(|n| n.contains(address) && address != n.broadcast())
        {
            continue;
        }
        neighbors.insert(u32::from(address), (address, mac, name));
    }
    let addresses: Vec<Ipv4Addr> = neighbors.values().map(|(a, _, _)| *a).collect();
    let mut names = crate::device_names::lookup(&addresses, &own);
    let mut found: Vec<Found> = neighbors
        .into_values()
        .map(|(address, mac, table_name)| {
            let names = names.remove(&address).unwrap_or_default();
            Found {
                address: address.to_string(),
                mac: wake_on_lan::format_mac(mac),
                name: names
                    .best()
                    .or_else(|| table_name.and_then(|n| crate::device_names::clean_host(&n))),
                model: names.detail(),
            }
        })
        .collect();
    let named = found.iter().filter(|f| f.name.is_some()).count();
    tracing::info!(
        event = "wake_devices.scanned",
        devices = found.len(),
        named,
        "network scan done"
    );
    // Named devices first, by name; the others by address after them.
    found.sort_by_key(|f| (f.name.is_none(), f.name.as_ref().map(|n| n.to_lowercase())));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(name: &str, mac: &str, on_start: bool) -> Device {
        Device {
            name: name.into(),
            mac: mac.into(),
            address: None,
            on_start,
        }
    }

    #[test]
    fn loose_mac_addresses_are_read() {
        assert_eq!(
            parse_mac_loose("0:1b:2:a3:4:ff"),
            Some([0, 0x1B, 2, 0xA3, 4, 0xFF])
        );
        assert_eq!(
            parse_mac_loose("AA-BB-CC-00-11-22"),
            Some([0xAA, 0xBB, 0xCC, 0, 0x11, 0x22])
        );
        assert_eq!(
            parse_mac_loose("aabbcc001122"),
            Some([0xAA, 0xBB, 0xCC, 0, 0x11, 0x22])
        );
        assert_eq!(parse_mac_loose("aa:bb:cc:00:11"), None);
        assert_eq!(parse_mac_loose("aa:bb:cc:00:11:zz"), None);
        assert_eq!(parse_mac_loose("aa:bb:cc:00:11:223"), None);
        assert_eq!(parse_mac_loose(""), None);
    }

    #[test]
    fn the_list_is_normalized_before_it_is_saved() {
        let config = Config {
            devices: vec![
                device("  Build box ", "AA-BB-CC-00-11-22", true),
                device("", "02:00:00:00:00:01", false),
                device("Twice", "aa:bb:cc:00:11:22", false),
            ],
        };
        let saved = normalize(config).unwrap();
        assert_eq!(
            saved.devices,
            vec![
                device("Build box", "aa:bb:cc:00:11:22", true),
                device("02:00:00:00:00:01", "02:00:00:00:00:01", false),
            ]
        );
        let bad = Config {
            devices: vec![
                device("ok", "02:00:00:00:00:01", false),
                device("group", "01:00:5e:00:00:01", false),
            ],
        };
        assert_eq!(normalize(bad), Err(SaveError::Mac { index: 1 }));
    }

    #[test]
    fn the_list_survives_a_round_trip_and_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()), Config::default());
        let saved = save(
            dir.path(),
            Config {
                devices: vec![Device {
                    address: Some("192.168.50.20".into()),
                    ..device("NAS", "02:00:00:00:00:02", true)
                }],
            },
        )
        .unwrap();
        assert_eq!(load(dir.path()), saved);
        std::fs::write(dir.path().join(FILE), "not json").unwrap();
        assert_eq!(load(dir.path()), Config::default());
    }

    #[test]
    fn neighbour_tables_of_each_system_are_read() {
        let macos = "router.lan (192.168.50.1) at 3c:a6:2f:1:2:3 on en0 ifscope [ethernet]\n\
                     ? (192.168.50.42) at 0:11:22:33:44:55 on en0 ifscope [ethernet]\n\
                     ? (192.168.50.50) at (incomplete) on en0 ifscope [ethernet]\n\
                     ? (192.168.50.255) at ff:ff:ff:ff:ff:ff on en0 ifscope [ethernet]\n\
                     ? (224.0.0.251) at 1:0:5e:0:0:fb on en0 ifscope permanent [ethernet]\n";
        assert_eq!(
            parse_neighbors(macos),
            vec![
                (
                    Ipv4Addr::new(192, 168, 50, 1),
                    [0x3C, 0xA6, 0x2F, 1, 2, 3],
                    Some("router.lan".to_owned())
                ),
                (
                    Ipv4Addr::new(192, 168, 50, 42),
                    [0, 0x11, 0x22, 0x33, 0x44, 0x55],
                    None
                ),
            ]
        );
        let windows = "\r\nSchnittstelle: 192.168.50.10 --- 0x7\r\n  Internetadresse       Physische Adresse     Typ\r\n  192.168.50.1           3c-a6-2f-01-02-03     dynamisch\r\n  192.168.50.255         ff-ff-ff-ff-ff-ff     statisch\r\n";
        assert_eq!(
            parse_neighbors(windows),
            vec![(
                Ipv4Addr::new(192, 168, 50, 1),
                [0x3C, 0xA6, 0x2F, 1, 2, 3],
                None
            )]
        );
        let linux = "IP address       HW type     Flags       HW address            Mask     Device\n\
                     192.168.50.1      0x1         0x2         3c:a6:2f:01:02:03     *        eth0\n\
                     192.168.50.9      0x1         0x0         00:00:00:00:00:00     *        eth0\n";
        assert_eq!(
            parse_neighbors(linux),
            vec![(
                Ipv4Addr::new(192, 168, 50, 1),
                [0x3C, 0xA6, 0x2F, 1, 2, 3],
                None
            )]
        );
    }

    #[test]
    fn the_sweep_stays_inside_a_small_network() {
        let home = OwnNet {
            address: Ipv4Addr::new(192, 168, 50, 10),
            prefix: 24,
        };
        let targets = sweep_targets(home);
        assert_eq!(targets.len(), 253);
        assert_eq!(targets.first(), Some(&Ipv4Addr::new(192, 168, 50, 1)));
        assert_eq!(targets.last(), Some(&Ipv4Addr::new(192, 168, 50, 254)));
        assert!(!targets.contains(&home.address));
        let large = OwnNet {
            address: Ipv4Addr::new(10, 1, 2, 3),
            prefix: 8,
        };
        let targets = sweep_targets(large);
        assert_eq!(targets.len(), 253);
        assert_eq!(targets.first(), Some(&Ipv4Addr::new(10, 1, 2, 1)));
    }

    #[test]
    fn only_networks_with_a_broadcast_are_woken_on() {
        let nets = [
            OwnNet {
                address: Ipv4Addr::new(192, 168, 50, 10),
                prefix: 24,
            },
            OwnNet {
                address: Ipv4Addr::new(10, 8, 0, 2),
                prefix: 32,
            },
            OwnNet {
                address: Ipv4Addr::new(169, 254, 3, 4),
                prefix: 16,
            },
        ];
        assert_eq!(wake_networks(&nets), vec![nets[0]]);
    }

    /// Scans the real network of the computer running it; by hand only (`--ignored`).
    #[test]
    #[ignore = "knocks at every address of this computer's networks"]
    fn scan_this_network() {
        for found in scan() {
            println!("{found:?}");
        }
    }
}
