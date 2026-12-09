//! The way a forge on the local network stays reachable for git on macOS.
//!
//! macOS asks once per app before anything it starts may reach a device on the local network
//! (Local Network privacy). The service itself reaches the forge (its forge requests run in this
//! process), but the `git` children it starts were refused at once ("Failed to connect … after
//! 1 ms") while that question was open or after a new build had to be allowed again: no copy of
//! a repository was made, and no worker started on any machine.
//!
//! Loopback is not the local network. So a token-carrying git call ([`crate::token_git`]) to a
//! forge on the local network goes through a relay of this process on `127.0.0.1`: git uses it
//! as its HTTP proxy, and the relay opens the connection to the forge from here, where it is
//! allowed. One relay per forge address; it connects only there, so it is no open proxy:
//!
//! - It answers only git calls of this process: the proxy login is a random secret of the
//!   process, passed in the git child's environment (not on its command line, which other users
//!   of the machine can read).
//! - `https` goes through `CONNECT`, so TLS still runs between git and the forge; plain `http`
//!   requests go to the forge as they are, without the proxy login.
//!
//! Elsewhere (Linux, Windows), for forges on the internet and when the service has a proxy of
//! its own (`HTTPS_PROXY` and the like), git connects as before.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

/// Longest request head the relay reads before it gives up on a connection.
const MAX_HEAD: usize = 16 * 1024;
/// How long the relay waits for the forge to accept a connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the relay waits for git's first request head.
const HEAD_TIMEOUT: Duration = Duration::from_secs(30);
/// User name of the proxy login (the secret is the password).
const PROXY_USER: &str = "gitoodo";

/// Proxy settings for the git call that reaches `url`, as `(key, value)` pairs for the child's
/// `GIT_CONFIG_*` environment. Empty when git connects by itself (see the module docs).
#[must_use]
pub fn git_proxy_config(url: &str) -> Vec<(String, String)> {
    if !cfg!(target_os = "macos") || service_has_proxy() {
        return Vec::new();
    }
    relay_for(url).map_or_else(Vec::new, |port| proxy_config(port, secret()))
}

/// The `GIT_CONFIG_*` pairs that point git at the relay on `port`.
fn proxy_config(port: u16, secret: &str) -> Vec<(String, String)> {
    vec![
        (
            "http.proxy".to_owned(),
            format!("http://{PROXY_USER}:{secret}@127.0.0.1:{port}"),
        ),
        ("http.proxyAuthMethod".to_owned(), "basic".to_owned()),
    ]
}

/// Sets `pairs` as git configuration in `command`'s environment (`GIT_CONFIG_COUNT`), which
/// git reads after its files and its own children inherit.
pub fn apply(command: &mut std::process::Command, pairs: &[(String, String)]) {
    if pairs.is_empty() {
        return;
    }
    command.env("GIT_CONFIG_COUNT", pairs.len().to_string());
    for (i, (key, value)) in pairs.iter().enumerate() {
        command.env(format!("GIT_CONFIG_KEY_{i}"), key);
        command.env(format!("GIT_CONFIG_VALUE_{i}"), value);
    }
}

/// Whether the service was started with a proxy: then that proxy decides how the forge is
/// reached.
fn service_has_proxy() -> bool {
    [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ]
    .iter()
    .any(|name| std::env::var_os(name).is_some_and(|v| !v.is_empty()))
}

/// The random proxy password of this process.
fn secret() -> &'static str {
    static SECRET: OnceLock<String> = OnceLock::new();
    SECRET.get_or_init(|| {
        let mut bytes = [0u8; 24];
        if getrandom::fill(&mut bytes).is_err() {
            // No randomness: a relay without a usable login answers nobody.
            return String::new();
        }
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    })
}

/// The relay port (or `None`: not on the local network) per forge `(host, port)`.
type Relays = HashMap<(String, u16), Option<u16>>;

/// `(host, port)` of an `http(s)` address.
fn target(url: &str) -> Option<(String, u16)> {
    let url = url::Url::parse(url).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url
        .host_str()?
        .trim_matches(['[', ']'])
        .to_ascii_lowercase();
    Some((host, url.port_or_known_default()?))
}

/// The relay port for the forge of `url`, started on first use; `None` when the forge is not on
/// the local network or no relay could start. Remembered per address, so the name is resolved
/// once per process.
fn relay_for(url: &str) -> Option<u16> {
    static RELAYS: OnceLock<Mutex<Relays>> = OnceLock::new();
    let key = target(url)?;
    let relays = RELAYS.get_or_init(Mutex::default);
    if let Some(known) = relays
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&key)
    {
        return *known;
    }
    // A failed resolve or relay start is not remembered: the next call tries again.
    let addrs = resolve(&key.0, key.1)?;
    let port = if addrs.iter().any(|a| on_local_network(a.ip())) {
        Some(start(addrs, secret().to_owned()).ok()?)
    } else {
        None
    };
    *relays
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(key)
        .or_insert(port)
}

fn resolve(host: &str, port: u16) -> Option<Vec<SocketAddr>> {
    let addrs: Vec<SocketAddr> = (host, port).to_socket_addrs().ok()?.collect();
    (!addrs.is_empty()).then_some(addrs)
}

/// Whether `ip` is on the local network in the sense of macOS: private, link-local or
/// unique-local addresses. Loopback is not, and neither is the internet.
#[must_use]
pub fn on_local_network(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local() || is_shared(v4),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return on_local_network(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    }
}

/// The shared address space of carrier-grade NAT and of many VPNs (100.64.0.0/10).
fn is_shared(ip: std::net::Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (b & 0xc0) == 64
}

/// Starts a relay on `127.0.0.1` that connects to `upstream` and answers only `secret`.
fn start(upstream: Vec<SocketAddr>, secret: String) -> std::io::Result<u16> {
    if secret.is_empty() {
        return Err(std::io::Error::other("no proxy secret"));
    }
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    let expected = expected_login(&secret);
    thread::Builder::new()
        .name("lan-relay".into())
        .spawn(move || {
            for client in listener.incoming().flatten() {
                let upstream = upstream.clone();
                let expected = expected.clone();
                let _ = thread::Builder::new()
                    .name("lan-relay-conn".into())
                    .spawn(move || {
                        let _ = serve(client, &upstream, &expected);
                    });
            }
        })?;
    Ok(port)
}

/// The credentials of git's `Proxy-Authorization: Basic <credentials>` header for `secret`.
fn expected_login(secret: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(format!("{PROXY_USER}:{secret}"))
}

/// What the relay does with the first request head of a connection.
#[derive(Debug, PartialEq, Eq)]
enum Head {
    /// `CONNECT`: answer "established", then pass the bytes on unchanged.
    Tunnel,
    /// A plain `http` request: send this head (without the proxy login) to the forge first.
    Forward(Vec<u8>),
    /// No or a wrong proxy login, or no request: answer `407` and close.
    Refused,
}

/// Reads the request head at the start of `buf` (up to the blank line) and decides.
fn judge(head: &[u8], expected: &str) -> Head {
    let Ok(text) = std::str::from_utf8(head) else {
        return Head::Refused;
    };
    let mut lines = text.split("\r\n");
    let Some(request) = lines.next().filter(|l| !l.is_empty()) else {
        return Head::Refused;
    };
    let mut kept = format!("{request}\r\n");
    let mut login_ok = false;
    for line in lines.filter(|l| !l.is_empty()) {
        match line.split_once(':') {
            Some((name, value)) if name.trim().eq_ignore_ascii_case("proxy-authorization") => {
                login_ok |= value.trim().split_once(' ').is_some_and(|(scheme, login)| {
                    scheme.eq_ignore_ascii_case("basic") && login.trim() == expected
                });
            }
            Some((name, _)) if name.trim().eq_ignore_ascii_case("proxy-connection") => {}
            _ => {
                kept.push_str(line);
                kept.push_str("\r\n");
            }
        }
    }
    if !login_ok {
        return Head::Refused;
    }
    if request.starts_with("CONNECT ") {
        Head::Tunnel
    } else {
        kept.push_str("\r\n");
        Head::Forward(kept.into_bytes())
    }
}

/// Serves one connection of git.
fn serve(mut client: TcpStream, upstream: &[SocketAddr], expected: &str) -> std::io::Result<()> {
    client.set_read_timeout(Some(HEAD_TIMEOUT))?;
    let mut buf = Vec::with_capacity(4096);
    let end = loop {
        let mut chunk = [0u8; 4096];
        let n = client.read(&mut chunk)?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break end + 4;
        }
        if buf.len() > MAX_HEAD {
            return Ok(());
        }
    };
    let head = judge(&buf[..end], expected);
    if head == Head::Refused {
        client.write_all(
            b"HTTP/1.1 407 Proxy Authentication Required\r\n\
              Proxy-Authenticate: Basic realm=\"gitoodo\"\r\nContent-Length: 0\r\n\
              Connection: close\r\n\r\n",
        )?;
        return Ok(());
    }
    let mut forge = match connect(upstream) {
        Ok(forge) => forge,
        Err(e) => {
            client.write_all(
                b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )?;
            return Err(e);
        }
    };
    client.set_read_timeout(None)?;
    match head {
        Head::Tunnel => client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")?,
        Head::Forward(first) => forge.write_all(&first)?,
        Head::Refused => return Ok(()),
    }
    // Bytes git sent after the head (a body, or the TLS hello of a tunnel).
    forge.write_all(&buf[end..])?;
    pipe(client, forge)
}

fn connect(upstream: &[SocketAddr]) -> std::io::Result<TcpStream> {
    let mut last = std::io::Error::other("no address");
    for addr in upstream {
        match TcpStream::connect_timeout(addr, CONNECT_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// Copies both ways until either side closes.
fn pipe(client: TcpStream, forge: TcpStream) -> std::io::Result<()> {
    let (mut client_r, mut forge_w) = (client.try_clone()?, forge.try_clone()?);
    let up = thread::Builder::new()
        .name("lan-relay-up".into())
        .spawn(move || {
            let _ = std::io::copy(&mut client_r, &mut forge_w);
            let _ = forge_w.shutdown(Shutdown::Write);
        })?;
    let (mut forge_r, mut client_w) = (forge, client);
    let _ = std::io::copy(&mut forge_r, &mut client_w);
    let _ = client_w.shutdown(Shutdown::Both);
    let _ = up.join();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_local_network_is_private_link_local_and_unique_local() {
        for local in [
            "192.168.50.222",
            "10.1.2.3",
            "172.16.0.1",
            "169.254.1.1",
            "100.100.1.1",
            "fd00::1",
            "fe80::1",
            "::ffff:192.168.1.5",
        ] {
            assert!(on_local_network(local.parse().unwrap()), "{local}");
        }
        for other in ["127.0.0.1", "::1", "8.8.8.8", "2001:db8::1", "100.128.0.1"] {
            assert!(!on_local_network(other.parse().unwrap()), "{other}");
        }
    }

    #[test]
    fn the_target_is_the_host_and_port_of_an_http_address() {
        assert_eq!(
            target("http://192.168.50.222:3300/o/r.git"),
            Some(("192.168.50.222".into(), 3300))
        );
        assert_eq!(
            target("https://Forge.Example/o/r.git"),
            Some(("forge.example".into(), 443))
        );
        assert_eq!(target("file:///tmp/r.git"), None);
        assert_eq!(target("ssh://git@host/r.git"), None);
    }

    #[test]
    fn an_internet_forge_gets_no_relay() {
        assert!(relay_for("https://127.0.0.1/o/r.git").is_none());
        assert!(relay_for("file:///tmp/r.git").is_none());
    }

    #[test]
    fn only_the_process_login_passes_and_is_not_forwarded() {
        let expected = expected_login("s3cret");
        let login = &expected;
        let head = format!(
            "GET http://h:1/x HTTP/1.1\r\nHost: h:1\r\nProxy-Authorization: Basic {login}\r\n\
             Proxy-Connection: Keep-Alive\r\nAuthorization: Basic forge\r\n\r\n"
        );
        let Head::Forward(sent) = judge(head.as_bytes(), &expected) else {
            panic!("the right login is refused");
        };
        let sent = String::from_utf8(sent).unwrap();
        assert_eq!(
            sent,
            "GET http://h:1/x HTTP/1.1\r\nHost: h:1\r\nAuthorization: Basic forge\r\n\r\n"
        );
        let tunnel =
            format!("CONNECT h:443 HTTP/1.1\r\nProxy-Authorization: Basic {login}\r\n\r\n");
        assert_eq!(judge(tunnel.as_bytes(), &expected), Head::Tunnel);
        for wrong in [
            "CONNECT h:443 HTTP/1.1\r\n\r\n".to_owned(),
            "CONNECT h:443 HTTP/1.1\r\nProxy-Authorization: Basic Z2l0b29kbzp4\r\n\r\n".to_owned(),
            "\r\n\r\n".to_owned(),
        ] {
            assert_eq!(judge(wrong.as_bytes(), &expected), Head::Refused, "{wrong}");
        }
    }

    /// A git fetch through the relay reaches a server the relay connects to, over plain http.
    #[test]
    fn git_reaches_the_forge_through_the_relay() {
        // A tiny forge: answers one request with 200 and the request line it got.
        let forge = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let forge_addr = forge.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut conn, _) = forge.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = conn.read(&mut buf).unwrap();
            let got = String::from_utf8_lossy(&buf[..n]).to_string();
            let line = got.lines().next().unwrap_or_default().to_owned();
            let body = format!("{line}\n");
            let _ = write!(
                conn,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            got
        });
        let port = start(vec![forge_addr], "s3cret".into()).unwrap();
        let mut git = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let login = &expected_login("s3cret");
        write!(
            git,
            "GET http://forge.lan:3300/o/r.git/info/refs HTTP/1.1\r\nHost: forge.lan:3300\r\n\
             Proxy-Authorization: Basic {login}\r\n\r\n"
        )
        .unwrap();
        let mut answer = String::new();
        git.read_to_string(&mut answer).unwrap();
        assert!(answer.starts_with("HTTP/1.1 200 OK"), "{answer}");
        let got = server.join().unwrap();
        assert!(got.contains("Host: forge.lan:3300"), "{got}");
        assert!(
            !got.to_ascii_lowercase().contains("proxy-authorization"),
            "{got}"
        );

        // Without the login the relay never connects anywhere.
        let mut stranger = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stranger
            .write_all(b"CONNECT forge.lan:443 HTTP/1.1\r\n\r\n")
            .unwrap();
        let mut refused = String::new();
        stranger.read_to_string(&mut refused).unwrap();
        assert!(refused.starts_with("HTTP/1.1 407"), "{refused}");
    }

    #[test]
    fn the_proxy_login_goes_into_the_environment_not_the_arguments() {
        let mut command = std::process::Command::new("git");
        apply(&mut command, &proxy_config(4242, "s3cret"));
        assert_eq!(command.get_args().count(), 0);
        let envs: HashMap<_, _> = command
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect();
        assert_eq!(envs["GIT_CONFIG_COUNT"].as_deref(), Some("2"));
        assert_eq!(envs["GIT_CONFIG_KEY_0"].as_deref(), Some("http.proxy"));
        assert_eq!(
            envs["GIT_CONFIG_VALUE_0"].as_deref(),
            Some("http://gitoodo:s3cret@127.0.0.1:4242")
        );
        assert_eq!(envs["GIT_CONFIG_VALUE_1"].as_deref(), Some("basic"));
    }
}
