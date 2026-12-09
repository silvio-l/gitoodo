//! Names of devices on this computer's networks, for the Wake-on-LAN scan (`wake_devices`).
//! A device found only by its address cannot be told apart, so several sources are asked at
//! once and each answers for the devices it knows:
//!
//! - the system's reverse lookup (`getnameinfo`): the names the router hands out with DHCP and
//!   keeps in its DNS, the hosts file, and on macOS `.local` names, on Windows NetBIOS names;
//! - mDNS (Bonjour, Avahi): a reverse query sent straight to the device's port 5353, answered by
//!   Macs, iPhones, Linux machines, printers and NAS;
//! - NetBIOS: a node status query to port 137, answered by Windows and Samba;
//! - UPnP (SSDP): a search on `239.255.255.250:1900`; routers, NAS, TVs and media players answer
//!   with a description whose `friendlyName` and `modelName` are read over plain HTTP from the
//!   answering address only.
//!
//! Everything is unprivileged UDP and TCP on the local network, bounded to a few seconds.

use std::collections::HashMap;
use std::io::{Read as _, Write as _};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream, UdpSocket};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// What the sources said about one device.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Names {
    /// From mDNS.
    pub mdns: Option<String>,
    /// From the system's reverse lookup.
    pub dns: Option<String>,
    /// From NetBIOS.
    pub netbios: Option<String>,
    /// UPnP `friendlyName`.
    pub friendly: Option<String>,
    /// UPnP `modelName` (with the maker where it is not already in it).
    pub model: Option<String>,
}

impl Names {
    /// The name to show: a host name where one is known (mDNS, then the router's, then NetBIOS),
    /// otherwise the UPnP name.
    #[must_use]
    pub fn best(&self) -> Option<String> {
        self.mdns
            .clone()
            .or_else(|| self.dns.clone())
            .or_else(|| self.netbios.clone())
            .or_else(|| self.friendly.clone())
    }

    /// A second line: the UPnP name or model where it says more than the shown name.
    #[must_use]
    pub fn detail(&self) -> Option<String> {
        let best = self.best();
        [self.friendly.as_ref(), self.model.as_ref()]
            .into_iter()
            .flatten()
            .find(|d| best.as_deref() != Some(d.as_str()))
            .cloned()
    }
}

/// How long the sources are listened to.
const WAIT: Duration = Duration::from_millis(2500);

/// Asks every source about `addresses` at once; `from` are this computer's own addresses (the
/// UPnP search goes out on each). Blocks for a few seconds.
#[must_use]
pub fn lookup(addresses: &[Ipv4Addr], from: &[Ipv4Addr]) -> HashMap<Ipv4Addr, Names> {
    let mut names: HashMap<Ipv4Addr, Names> = HashMap::new();
    if addresses.is_empty() {
        return names;
    }
    let dns = spawn_reverse_lookups(addresses);
    let (mdns, netbios, upnp) = std::thread::scope(|s| {
        let mdns = s.spawn(|| ask_mdns(addresses));
        let netbios = s.spawn(|| ask_netbios(addresses));
        let upnp = s.spawn(|| ask_upnp(addresses, from));
        (
            mdns.join().unwrap_or_default(),
            netbios.join().unwrap_or_default(),
            upnp.join().unwrap_or_default(),
        )
    });
    let deadline = Instant::now() + Duration::from_millis(500);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match dns.recv_timeout(left) {
            Ok((ip, name)) => names.entry(ip).or_default().dns = Some(name),
            Err(_) => break,
        }
    }
    for (ip, name) in mdns {
        names.entry(ip).or_default().mdns = Some(name);
    }
    for (ip, name) in netbios {
        names.entry(ip).or_default().netbios = Some(name);
    }
    for (ip, (friendly, model)) in upnp {
        let entry = names.entry(ip).or_default();
        entry.friendly = friendly;
        entry.model = model;
    }
    names
}

/// A host name as people say it (pure): without the trailing dot and the local domain
/// (`.local`, the router's `.fritz.box`, `.lan` …); `None` for an empty one or one that only
/// repeats the address.
#[must_use]
pub fn clean_host(name: &str) -> Option<String> {
    let name = name.trim().trim_end_matches('.');
    if name.is_empty() || name.parse::<IpAddr>().is_ok() {
        return None;
    }
    let first = name.split('.').next().unwrap_or(name);
    let digits_only = first
        .chars()
        .all(|c| c.is_ascii_digit() || c == '-' || c == '_');
    if first.is_empty() || digits_only || first.ends_with("in-addr") {
        return None;
    }
    Some(first.to_owned())
}

// --- System reverse lookup ----------------------------------------------------------------

/// Starts one reverse lookup per address on its own thread (a lookup without an answer can
/// take seconds and cannot be cancelled); the answers arrive on the channel. Lookups still
/// running when nobody listens any more end on their own.
fn spawn_reverse_lookups(addresses: &[Ipv4Addr]) -> mpsc::Receiver<(Ipv4Addr, String)> {
    let (tx, rx) = mpsc::channel();
    for chunk in addresses.chunks(addresses.len().div_ceil(32).max(1)) {
        let chunk = chunk.to_vec();
        let tx = tx.clone();
        let _ = std::thread::Builder::new()
            .name("device-names-dns".into())
            .spawn(move || {
                for ip in chunk {
                    if let Ok(name) = dns_lookup::lookup_addr(&IpAddr::V4(ip))
                        && let Some(name) = clean_host(&name)
                        && tx.send((ip, name)).is_err()
                    {
                        return;
                    }
                }
            });
    }
    rx
}

// --- DNS messages (mDNS) ------------------------------------------------------------------

/// The reverse name of `ip`: `4.3.2.1.in-addr.arpa`.
#[must_use]
pub fn reverse_name(ip: Ipv4Addr) -> String {
    let [a, b, c, d] = ip.octets();
    format!("{d}.{c}.{b}.{a}.in-addr.arpa")
}

/// A DNS query for `name` of type PTR, with the "unicast response" bit for mDNS.
#[must_use]
pub fn ptr_query(id: u16, name: &str) -> Vec<u8> {
    let mut msg = Vec::with_capacity(64);
    msg.extend_from_slice(&id.to_be_bytes());
    msg.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in name.split('.') {
        msg.push(u8::try_from(label.len()).unwrap_or(63).min(63));
        msg.extend_from_slice(&label.as_bytes()[..label.len().min(63)]);
    }
    msg.push(0);
    msg.extend_from_slice(&12_u16.to_be_bytes());
    msg.extend_from_slice(&0x8001_u16.to_be_bytes());
    msg
}

/// Reads the (possibly compressed) name at `pos`; the name and the position after it.
fn read_name(msg: &[u8], mut pos: usize) -> Option<(String, usize)> {
    let mut labels: Vec<String> = Vec::new();
    let mut end = None;
    for _ in 0..64 {
        let len = *msg.get(pos)?;
        if len == 0 {
            return Some((labels.join("."), end.unwrap_or(pos + 1)));
        }
        if len & 0xC0 == 0xC0 {
            let low = *msg.get(pos + 1)?;
            end.get_or_insert(pos + 2);
            pos = (usize::from(len & 0x3F) << 8) | usize::from(low);
            continue;
        }
        let label = msg.get(pos + 1..pos + 1 + usize::from(len))?;
        labels.push(String::from_utf8_lossy(label).into_owned());
        pos += 1 + usize::from(len);
    }
    None
}

fn u16_at(msg: &[u8], pos: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*msg.get(pos)?, *msg.get(pos + 1)?]))
}

/// The target of the first PTR record among the answers and additional records of a DNS
/// response (pure).
#[must_use]
pub fn ptr_answer(msg: &[u8]) -> Option<String> {
    if msg.len() < 12 || msg[2] & 0x80 == 0 {
        return None;
    }
    let questions = u16_at(msg, 4)?;
    let records = u16_at(msg, 6)?
        .saturating_add(u16_at(msg, 8)?)
        .saturating_add(u16_at(msg, 10)?);
    let mut pos = 12;
    for _ in 0..questions {
        pos = read_name(msg, pos)?.1 + 4;
    }
    for _ in 0..records {
        let (_, after) = read_name(msg, pos)?;
        let kind = u16_at(msg, after)?;
        let len = usize::from(u16_at(msg, after + 8)?);
        let data = after + 10;
        if kind == 12 {
            return read_name(msg, data).map(|(name, _)| name);
        }
        pos = data + len;
    }
    None
}

/// Sends `packet(ip)` to `port` of every address from one socket and collects what `read` makes
/// of the answers, per answering address, until [`WAIT`] is over.
fn ask_each(
    addresses: &[Ipv4Addr],
    port: u16,
    packet: impl Fn(Ipv4Addr) -> Vec<u8>,
    read: impl Fn(&[u8]) -> Option<String>,
) -> HashMap<Ipv4Addr, String> {
    let mut found = HashMap::new();
    let Ok(socket) = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)) else {
        return found;
    };
    for ip in addresses {
        let _ = socket.send_to(&packet(*ip), SocketAddrV4::new(*ip, port));
    }
    let deadline = Instant::now() + WAIT;
    let mut buf = [0_u8; 2048];
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        if left.is_zero() || socket.set_read_timeout(Some(left)).is_err() {
            break;
        }
        match socket.recv_from(&mut buf) {
            Ok((n, SocketAddr::V4(from))) => {
                if let Some(name) = read(&buf[..n]) {
                    found.entry(*from.ip()).or_insert(name);
                }
            }
            Ok(_) => {}
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                break;
            }
            // An ICMP "port unreachable" of one device surfaces here on some systems.
            Err(_) => {}
        }
    }
    found
}

fn ask_mdns(addresses: &[Ipv4Addr]) -> HashMap<Ipv4Addr, String> {
    ask_each(
        addresses,
        5353,
        |ip| ptr_query(0, &reverse_name(ip)),
        |msg| ptr_answer(msg).and_then(|n| clean_host(&n)),
    )
}

// --- NetBIOS ------------------------------------------------------------------------------

/// A NetBIOS node status request (`*`), which Windows and Samba answer with their names.
#[must_use]
pub fn netbios_query(id: u16) -> Vec<u8> {
    let mut msg = Vec::with_capacity(50);
    msg.extend_from_slice(&id.to_be_bytes());
    msg.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    msg.push(32);
    let mut name = [0_u8; 16];
    name[0] = b'*';
    for byte in name {
        msg.push(b'A' + (byte >> 4));
        msg.push(b'A' + (byte & 0x0F));
    }
    msg.push(0);
    msg.extend_from_slice(&0x21_u16.to_be_bytes());
    msg.extend_from_slice(&1_u16.to_be_bytes());
    msg
}

/// The computer name of a node status answer (pure): the first unique name of type `0x00`.
#[must_use]
pub fn netbios_answer(msg: &[u8]) -> Option<String> {
    if msg.len() < 12 || msg[2] & 0x80 == 0 || u16_at(msg, 6)? == 0 {
        return None;
    }
    let (_, after) = read_name(msg, 12)?;
    if u16_at(msg, after)? != 0x21 {
        return None;
    }
    let data = after + 10;
    let count = usize::from(*msg.get(data)?);
    (0..count).find_map(|i| {
        let entry = msg.get(data + 1 + i * 18..data + 1 + (i + 1) * 18)?;
        let group = entry[16] & 0x80 != 0;
        (entry[15] == 0 && !group)
            .then(|| String::from_utf8_lossy(&entry[..15]).trim().to_owned())
            .filter(|n| !n.is_empty() && n.chars().all(|c| !c.is_control()))
    })
}

fn ask_netbios(addresses: &[Ipv4Addr]) -> HashMap<Ipv4Addr, String> {
    ask_each(addresses, 137, |_| netbios_query(0x4757), netbios_answer)
}

// --- UPnP ---------------------------------------------------------------------------------

const SSDP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 1900);

/// The `LOCATION` header of an SSDP answer (pure).
#[must_use]
pub fn ssdp_location(answer: &str) -> Option<String> {
    answer.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim()
            .eq_ignore_ascii_case("location")
            .then(|| value.trim().to_owned())
    })
}

/// Host, port and path of a plain `http://` URL whose host is `ip` (pure); other URLs are not
/// fetched, so an answer cannot send the scan elsewhere.
#[must_use]
pub fn description_url(url: &str, ip: Ipv4Addr) -> Option<(SocketAddrV4, String)> {
    let rest = url.strip_prefix("http://")?;
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (authority, 80),
    };
    (host.parse::<Ipv4Addr>().ok()? == ip)
        .then(|| (SocketAddrV4::new(ip, port), format!("/{path}")))
}

/// The text of the first `<tag>` in `xml` (pure), with the common entities resolved.
#[must_use]
pub fn xml_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = start + xml[start..].find("</")?;
    let text = xml[start..end]
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Name and model from a UPnP device description (pure).
#[must_use]
pub fn upnp_names(xml: &str) -> (Option<String>, Option<String>) {
    let friendly = xml_text(xml, "friendlyName");
    let model = xml_text(xml, "modelName").map(|model| match xml_text(xml, "manufacturer") {
        Some(maker)
            if !model.to_lowercase().contains(&maker.to_lowercase()) && maker.len() <= 24 =>
        {
            format!("{maker} {model}")
        }
        _ => model,
    });
    (friendly, model)
}

/// The body of a plain HTTP GET, at most 64 KiB, within a second and a half.
fn http_get(at: SocketAddrV4, path: &str) -> Option<String> {
    let limit = Duration::from_millis(1500);
    let mut stream = TcpStream::connect_timeout(&SocketAddr::V4(at), limit).ok()?;
    stream.set_read_timeout(Some(limit)).ok()?;
    stream.set_write_timeout(Some(limit)).ok()?;
    write!(
        stream,
        "GET {path} HTTP/1.0\r\nHost: {at}\r\nConnection: close\r\n\r\n"
    )
    .ok()?;
    let mut body = Vec::new();
    let _ = stream.take(64 * 1024).read_to_end(&mut body);
    let text = String::from_utf8_lossy(&body);
    let start = text.find("\r\n\r\n").map_or(0, |i| i + 4);
    Some(text[start..].to_owned())
}

type Upnp = (Option<String>, Option<String>);

fn ask_upnp(addresses: &[Ipv4Addr], from: &[Ipv4Addr]) -> HashMap<Ipv4Addr, Upnp> {
    let search = "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\nST: upnp:rootdevice\r\n\r\n";
    let sockets: Vec<UdpSocket> = from
        .iter()
        .filter_map(|ip| {
            let socket = UdpSocket::bind(SocketAddrV4::new(*ip, 0)).ok()?;
            socket.set_nonblocking(true).ok()?;
            let _ = socket.send_to(search.as_bytes(), SSDP);
            Some(socket)
        })
        .collect();
    let mut locations: HashMap<Ipv4Addr, String> = HashMap::new();
    let deadline = Instant::now() + Duration::from_millis(1500);
    let mut buf = [0_u8; 2048];
    let mut resent = false;
    while Instant::now() < deadline {
        let mut got = false;
        for socket in &sockets {
            while let Ok((n, SocketAddr::V4(at))) = socket.recv_from(&mut buf) {
                got = true;
                let ip = *at.ip();
                if addresses.contains(&ip)
                    && let Some(location) = ssdp_location(&String::from_utf8_lossy(&buf[..n]))
                {
                    locations.entry(ip).or_insert(location);
                }
            }
        }
        // UDP can drop the one search; a second goes out half-way.
        if !resent
            && deadline.saturating_duration_since(Instant::now()) < Duration::from_millis(750)
        {
            resent = true;
            for socket in &sockets {
                let _ = socket.send_to(search.as_bytes(), SSDP);
            }
        }
        if !got {
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    std::thread::scope(|s| {
        let handles: Vec<_> = locations
            .into_iter()
            .filter_map(|(ip, url)| description_url(&url, ip).map(|(at, path)| (ip, at, path)))
            .map(|(ip, at, path)| {
                s.spawn(move || (ip, http_get(at, &path).map(|xml| upnp_names(&xml))))
            })
            .collect();
        handles
            .into_iter()
            .filter_map(|h| h.join().ok())
            .filter_map(|(ip, names)| names.map(|n| (ip, n)))
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_names_lose_the_local_domain() {
        assert_eq!(
            clean_host("Silvios-MacBook-Pro.local."),
            Some("Silvios-MacBook-Pro".into())
        );
        assert_eq!(clean_host("nas.fritz.box"), Some("nas".into()));
        assert_eq!(clean_host("buildbox"), Some("buildbox".into()));
        assert_eq!(clean_host("192.168.50.10"), None);
        assert_eq!(clean_host("10.0.168.192.in-addr.arpa"), None);
        assert_eq!(clean_host("192-168-0-10.example"), None);
        assert_eq!(clean_host(" "), None);
    }

    #[test]
    fn the_best_name_prefers_host_names_and_keeps_the_model_as_detail() {
        let names = Names {
            dns: Some("fritz".into()),
            friendly: Some("FRITZ!Box 7590".into()),
            model: Some("AVM FRITZ!Box 7590".into()),
            ..Names::default()
        };
        assert_eq!(names.best().as_deref(), Some("fritz"));
        assert_eq!(names.detail().as_deref(), Some("FRITZ!Box 7590"));
        let tv = Names {
            friendly: Some("Wohnzimmer TV".into()),
            model: Some("Samsung QE55".into()),
            ..Names::default()
        };
        assert_eq!(tv.best().as_deref(), Some("Wohnzimmer TV"));
        assert_eq!(tv.detail().as_deref(), Some("Samsung QE55"));
        assert_eq!(Names::default().best(), None);
    }

    #[test]
    fn a_ptr_query_and_its_compressed_answer() {
        let name = reverse_name(Ipv4Addr::new(192, 168, 50, 42));
        assert_eq!(name, "42.50.168.192.in-addr.arpa");
        let query = ptr_query(7, &name);
        assert_eq!(&query[..2], &[0, 7]);
        assert_eq!(&query[query.len() - 4..], &[0, 12, 0x80, 1]);
        // The answer repeats the question and points back at it for the record's owner name.
        let mut answer = query.clone();
        answer[2] = 0x84;
        answer[6..8].copy_from_slice(&1_u16.to_be_bytes());
        answer.extend_from_slice(&[0xC0, 12, 0, 12, 0, 1, 0, 0, 0, 120]);
        let target: &[u8] = b"\x0abuild-mini\x05local\x00";
        answer.extend_from_slice(&u16::try_from(target.len()).unwrap().to_be_bytes());
        answer.extend_from_slice(target);
        assert_eq!(ptr_answer(&answer).as_deref(), Some("build-mini.local"));
        assert_eq!(ptr_answer(&query), None, "a query is no answer");
        assert_eq!(ptr_answer(&answer[..20]), None);
    }

    #[test]
    fn a_netbios_status_answer_names_the_computer() {
        let query = netbios_query(1);
        assert_eq!(query.len(), 50);
        assert_eq!(&query[13..15], b"CK");
        let mut answer = query[..12].to_vec();
        answer[2] = 0x84;
        answer[4..8].copy_from_slice(&[0, 0, 0, 1]);
        answer.extend_from_slice(&query[12..46]);
        answer.extend_from_slice(&[0, 0x21, 0, 1, 0, 0, 0, 0]);
        let mut entries = vec![3_u8];
        for (name, suffix, flags) in [
            ("WORKGROUP", 0x00_u8, 0x84_u8),
            ("TESTPC-07", 0x20, 0x04),
            ("TESTPC-07", 0x00, 0x04),
        ] {
            let mut padded = format!("{name:<15}").into_bytes();
            padded.push(suffix);
            padded.extend_from_slice(&[flags, 0]);
            entries.extend_from_slice(&padded);
        }
        answer.extend_from_slice(&u16::try_from(entries.len()).unwrap().to_be_bytes());
        answer.extend_from_slice(&entries);
        assert_eq!(netbios_answer(&answer).as_deref(), Some("TESTPC-07"));
        assert_eq!(netbios_answer(&query), None);
    }

    #[test]
    fn upnp_descriptions_are_read_only_from_the_answering_device() {
        let answer = "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=1800\r\nLocation: http://192.168.50.1:49000/igddesc.xml\r\nST: upnp:rootdevice\r\n\r\n";
        let url = ssdp_location(answer).unwrap();
        let ip = Ipv4Addr::new(192, 168, 50, 1);
        assert_eq!(
            description_url(&url, ip),
            Some((SocketAddrV4::new(ip, 49000), "/igddesc.xml".into()))
        );
        assert_eq!(description_url(&url, Ipv4Addr::new(192, 168, 50, 2)), None);
        assert_eq!(description_url("https://192.168.50.1/x.xml", ip), None);
        assert_eq!(
            description_url("http://192.168.50.1", ip),
            Some((SocketAddrV4::new(ip, 80), "/".into()))
        );
        let xml = "<root><device><friendlyName>Wohnzimmer &amp; K\u{fc}che</friendlyName><manufacturer>AVM</manufacturer><modelName>FRITZ!Box 7590</modelName></device></root>";
        assert_eq!(
            upnp_names(xml),
            (
                Some("Wohnzimmer & K\u{fc}che".into()),
                Some("AVM FRITZ!Box 7590".into())
            )
        );
        let xml = "<friendlyName>NAS</friendlyName><manufacturer>Synology</manufacturer><modelName>Synology DS920+</modelName>";
        assert_eq!(upnp_names(xml).1.as_deref(), Some("Synology DS920+"));
    }
}
