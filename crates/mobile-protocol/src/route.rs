//! Which way a phone call takes to the desktop (`docs/mobile.md`, "Choosing the path"): the local
//! address first with a short wait, the relay when the desktop is not in reach. Plain decisions on
//! what the phone keeps; [`crate::client`] and the page (`src/mobile/route.ts`) send the calls.

use crate::relay::{Grant, RENEW_BEFORE};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// The way a call went to the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Route {
    /// The desktop's address in the local network.
    Local,
    /// The relay the grant names.
    Relay,
}

/// How long the phone waits for the desktop's local address to accept a connection when the relay
/// is there to fall back on.
pub const LOCAL_WAIT: Duration = Duration::from_secs(2);
/// How long the phone stays on the relay before it tries the local address first again.
pub const LOCAL_AGAIN: Duration = Duration::from_secs(60);

/// Whether `grant` can carry calls at `now` (unix seconds): not expired, and the relay is an
/// `https` origin (or `http` on this device, as the desktop allows it).
#[must_use]
pub fn usable(grant: &Grant, now: i64) -> bool {
    now < grant.expires && valid_origin(&grant.relay_origin) && !grant.cid.is_empty()
}

/// An origin without path, user, query or fragment: `https://host[:port]`, or `http://` for
/// `localhost`, `127.0.0.1` or `[::1]` (as `remote_address` in `gitoodo_core` accepts them).
#[must_use]
pub fn valid_origin(origin: &str) -> bool {
    let (secure, rest) = if let Some(rest) = origin.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = origin.strip_prefix("http://") {
        (false, rest)
    } else {
        return false;
    };
    if rest.is_empty() || rest.contains(['/', '?', '#', '@', ' ', '\\']) {
        return false;
    }
    let host = if let Some(bracketed) = rest.strip_prefix('[') {
        match bracketed.split_once(']') {
            Some((host, "")) => host,
            Some((host, port)) if port.strip_prefix(':').is_some_and(valid_port) => host,
            _ => return false,
        }
    } else {
        match rest.split_once(':') {
            Some((host, port)) if valid_port(port) => host,
            Some(_) => return false,
            None => rest,
        }
    };
    !host.is_empty() && (secure || matches!(host, "localhost" | "127.0.0.1" | "::1"))
}

fn valid_port(port: &str) -> bool {
    port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok_and(|p| p > 0)
}

/// The ways to try, in order. Without a usable relay only the local address; right after the relay
/// carried a call it goes first for [`LOCAL_AGAIN`], then the local address gets the first try
/// again. `since_local` is the time since the local address last failed, `None` when it has not.
#[must_use]
pub fn order(relay_usable: bool, last: Route, since_local: Option<Duration>) -> Vec<Route> {
    if !relay_usable {
        return vec![Route::Local];
    }
    let local_failed_lately = since_local.is_some_and(|since| since < LOCAL_AGAIN);
    if last == Route::Relay && local_failed_lately {
        vec![Route::Relay, Route::Local]
    } else {
        vec![Route::Local, Route::Relay]
    }
}

/// What the phone does with its grant after a `sync` that listed the desktop's capabilities.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantStep {
    /// The grant is fine as it is.
    Keep,
    /// Ask the desktop for one (the `relay` op): none yet, or it runs out within [`RENEW_BEFORE`].
    Fetch,
    /// The desktop turned remote access off: forget the grant.
    Drop,
}

/// Decides [`GrantStep`] from the `sync` reply's `caps` and the grant the phone keeps.
#[must_use]
pub fn after_sync(grant: Option<&Grant>, caps: &serde_json::Value, now: i64) -> GrantStep {
    let offered = caps
        .as_array()
        .is_some_and(|caps| caps.iter().any(|c| c == "relay"));
    match (offered, grant) {
        (false, None) => GrantStep::Keep,
        (false, Some(_)) => GrantStep::Drop,
        (true, Some(grant)) if grant.expires.saturating_sub(now) > RENEW_BEFORE => GrantStep::Keep,
        (true, _) => GrantStep::Fetch,
    }
}

/// Reads the `relay` op's reply. `None` for anything that is no usable grant at `now`.
#[must_use]
pub fn grant_of(data: &serde_json::Value, now: i64) -> Option<Grant> {
    serde_json::from_value::<Grant>(data.clone())
        .ok()
        .filter(|grant| usable(grant, now))
}

/// The relay's address for calls with `grant`.
#[must_use]
pub fn call_url(grant: &Grant) -> String {
    format!("{}/v1/call/{}", grant.relay_origin, grant.cid)
}

#[cfg(test)]
mod tests;
