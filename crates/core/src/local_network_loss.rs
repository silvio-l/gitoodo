//! A session that lost the local network (#2682). On macOS the "Local Network" prompt for the
//! service helper holds or refuses every connection to a device of the local network while it is
//! open or answered with "Don't Allow": git, python and builds get "No route to host" for the
//! NAS, while `curl` and everything outside the local network go on. The agent's log is all that
//! says so; this reads the same lines off the session's screen so the app can name the cause.

use std::net::Ipv4Addr;

/// Whether a session's screen on this computer shows a connection to the local network that
/// failed the way a closed macOS local-network permission does. `mac` is whether the computer
/// runs macOS: only there the permission exists, so nowhere else a hint applies.
///
/// A failure counts only with a target of the local network on the same line (or the line it
/// wraps into): a private or link-local IPv4 address, or a `.local`, `.lan` or `.home.arpa` name.
/// The same error for a public host is the network's, not the permission's.
#[must_use]
pub fn lan_network_lost(mac: bool, screen: &str) -> bool {
    if !mac {
        return false;
    }
    let rows: Vec<&str> = screen.lines().collect();
    rows.iter().enumerate().any(|(i, row)| {
        let wrapped = rows.get(i + 1).map(|next| format!("{row} {next}"));
        [Some((*row).to_owned()), wrapped]
            .into_iter()
            .flatten()
            .any(|text| connection_failure(&text) && names_local_target(&text))
    })
}

fn connection_failure(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    text.contains("no route to host")
        || text.contains("ehostunreach")
        || (text.contains("couldn't connect") && text.contains("after 0 ms"))
}

fn names_local_target(text: &str) -> bool {
    text.split(|c: char| c.is_whitespace() || "'\"/()<>[],@=".contains(c))
        .any(local_target)
}

fn local_target(token: &str) -> bool {
    let token = token.trim_end_matches([':', '.', ';']);
    // `host:port`, not an IPv6 literal.
    let host = match token.split_once(':') {
        Some((host, port)) if !port.contains(':') && port.bytes().all(|b| b.is_ascii_digit()) => {
            host
        }
        _ => token,
    };
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return ip.is_private() || ip.is_link_local();
    }
    let name = host.to_ascii_lowercase();
    [".local", ".lan", ".home.arpa"]
        .iter()
        .any(|suffix| name.len() > suffix.len() && name.ends_with(suffix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_connection_to_the_local_network_is_a_lost_permission_on_a_mac() {
        for screen in [
            "fatal: unable to access 'http://192.168.50.222:3300/o/r.git/': Failed to connect to \
             192.168.50.222 port 3300 after 0 ms: Couldn't connect to server",
            "fatal: unable to access 'http://nas-4800.local:3300/o/r.git/': Failed to \
             connect to nas-4800.local port 3300 after 3 ms: No route to host",
            "OSError: [Errno 65] No route to host (10.0.3.7:5432)",
            "ssh: connect to host 169.254.12.5 port 22: No route to host",
            "ok\nFailed to connect to 172.20.1.9 port 80 after 1 ms: No route\nto host",
        ] {
            assert!(lan_network_lost(true, screen), "{screen}");
        }
    }

    #[test]
    fn a_public_target_or_another_system_gets_no_hint() {
        for screen in [
            "Failed to connect to github.com port 443 after 2 ms: No route to host",
            "connect to 8.8.8.8 port 53: No route to host",
            "connect to 172.32.0.1 port 22: No route to host",
            "Failed to connect to 192.168.50.222 port 3300 after 21003 ms: Couldn't connect to server",
            "connect to 192.168.50.222 port 3300: Connection refused",
            "reading notes about 192.168.50.222 and nothing else",
            "No route to host",
        ] {
            assert!(!lan_network_lost(true, screen), "{screen}");
        }
        let lan = "connect to host nas.local port 22: No route to host";
        assert!(!lan_network_lost(false, lan));
    }
}
