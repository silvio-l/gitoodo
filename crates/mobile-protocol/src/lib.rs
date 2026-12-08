//! The phone access protocol (`docs/mobile.md`, "Protocol") shared by both of its ends: the
//! desktop's half lives in `gitoodo_core::mobile` (pairing offers, the hub, the server), the
//! native phone app (`src-mobile`) pairs and calls through [`phone`] and, with the `client`
//! feature, [`client`]. The phone page in a browser does the same in `src/mobile/crypto.ts`.
//! Everything here is plain computation without the desktop's state, so both ends build on it.

pub mod compat;
pub mod crypto;
pub mod phone;
pub mod relay;
pub mod route;

#[cfg(feature = "client")]
pub mod client;

use serde::{Deserialize, Serialize};

pub use compat::{MIN_PEER, Mismatch, OPS, Protocol, VERSION, negotiate};

/// Associated data of the phone's sealed hello in `POST /api/pair`.
pub const AAD_PAIR: &[u8] = b"gitoodo-mobile-v1 pair";
/// Associated data of the desktop's sealed welcome that answers it.
pub const AAD_PAIRED: &[u8] = b"gitoodo-mobile-v1 paired";

/// Associated data of a call of `device`.
#[must_use]
pub fn aad_call(device: &str) -> Vec<u8> {
    format!("gitoodo-mobile-v1 call {device}").into_bytes()
}

/// Associated data of the desktop's reply to a call of `device`.
#[must_use]
pub fn aad_reply(device: &str) -> Vec<u8> {
    format!("gitoodo-mobile-v1 reply {device}").into_bytes()
}

/// Associated data of a push's content sealed for `device` (`docs/mobile.md`, "Push"); the app's
/// notification extension (iOS) and push service (Android) open it with the same words.
#[must_use]
pub fn aad_push(device: &str) -> Vec<u8> {
    format!("gitoodo-mobile-v1 push {device}").into_bytes()
}

/// The GbR's push relay: a desktop whose settings name no other offers it, and the app takes it
/// for a pairing from before the offer named one.
pub const DEFAULT_RELAY: &str = "https://push.gitoodo.com";

/// A relay address the app registers at: `https://`, or `http://` on the phone itself (a trial
/// relay through `adb reverse` or the simulator's host). Without a trailing slash; `None` for
/// anything else, also for user info, a query or a fragment.
#[must_use]
pub fn relay_address(text: &str) -> Option<String> {
    let text = text.trim().trim_end_matches('/');
    let lower = text.to_ascii_lowercase();
    let rest = lower.strip_prefix("https://").or_else(|| {
        let rest = lower.strip_prefix("http://")?;
        ["127.0.0.1", "localhost", "[::1]"]
            .iter()
            .any(|host| {
                rest.strip_prefix(host)
                    .is_some_and(|after| after.is_empty() || after.starts_with([':', '/']))
            })
            .then_some(rest)
    })?;
    let host = rest.split(['/', ':']).next().unwrap_or_default();
    if host.is_empty() || rest.contains(['@', '?', '#']) || rest.contains(char::is_whitespace) {
        return None;
    }
    Some(text.to_owned())
}

/// What the QR code carries after `#pair=` (base64url JSON).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingOffer {
    /// The protocol version the desktop speaks.
    pub v: u8,
    /// The oldest phone version it serves ([`MIN_PEER`]); missing from a desktop before the
    /// compatibility window, which served `v` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub m: Option<u8>,
    /// The desktop's one-time X25519 public key.
    pub k: String,
    /// The pairing token.
    pub t: String,
    /// Unix seconds when the offer expires.
    pub x: i64,
    /// The push relay a phone app registers its push token at (#1897); the web page ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cid: Option<String>,
}

impl PairingOffer {
    /// The fragment the phone reads: `pair=<base64url(json)>`.
    #[must_use]
    pub fn fragment(&self) -> String {
        let json = serde_json::to_vec(self).unwrap_or_default();
        format!("pair={}", crypto::encode(&json))
    }
}

#[cfg(test)]
mod relay_tests {
    use super::relay_address;

    #[test]
    fn takes_https_and_local_http_only() {
        assert_eq!(
            relay_address("https://push.gitoodo.com/").as_deref(),
            Some("https://push.gitoodo.com")
        );
        assert_eq!(
            relay_address("http://127.0.0.1:8788").as_deref(),
            Some("http://127.0.0.1:8788")
        );
        assert!(relay_address("http://localhost").is_some());
        assert!(relay_address("http://push.example.org").is_none());
        assert!(relay_address("http://127.0.0.1.example.org").is_none());
        assert!(relay_address("https://user@relay.example.org").is_none());
        assert!(relay_address("https://relay.example.org/?a=1").is_none());
        assert!(relay_address("https://").is_none());
        assert!(relay_address("ftp://relay.example.org").is_none());
    }
}
