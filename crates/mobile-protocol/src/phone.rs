//! The phone's half of the protocol (`docs/mobile.md`, "Protocol"), as the native phone app does
//! it: read a scanned pairing code, build the pairing request, keep what the desktop answered,
//! seal calls and open their replies. Every step is plain computation; [`crate::client`] sends the
//! requests. The phone page in a browser does the same in `src/mobile/client.ts`.

use crate::crypto::{self, CryptoError, KEY_LEN, Key, TOKEN_LEN};
use crate::relay::Grant;
use crate::{
    AAD_PAIR, AAD_PAIRED, MIN_PEER, Mismatch, OPS, PairingOffer, Protocol, VERSION, aad_call,
    aad_reply, negotiate,
};
use serde::{Deserialize, Serialize};
use std::net::{Ipv4Addr, SocketAddrV4};
use zeroize::Zeroizing;

/// A step the phone cannot take, named by the category the page explains, as in
/// `src/mobile/client.ts`: `network`, `unpaired`, `clock`, `pairing`, `expired`, `outdated` (this
/// app is too old for the desktop), `desktop_outdated` (the desktop is too old for this app),
/// `unsupported` (the desktop does not know this op), `malformed`, `code` (the scanned code is no
/// Gitoodo pairing code) or a desktop category such as `already_answered` with its `data`. Never carries forge text, keys or message content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error)]
#[error("{category}")]
pub struct Refusal {
    pub category: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

impl Refusal {
    #[must_use]
    pub fn new(category: &str) -> Self {
        Self {
            category: category.to_owned(),
            data: None,
        }
    }
}

impl From<Mismatch> for Refusal {
    fn from(mismatch: Mismatch) -> Self {
        Self::new(match mismatch {
            Mismatch::PeerTooOld => "desktop_outdated",
            Mismatch::PeerTooNew => "outdated",
        })
    }
}

impl From<CryptoError> for Refusal {
    fn from(err: CryptoError) -> Self {
        Self::new(match err {
            CryptoError::Random | CryptoError::Malformed => "malformed",
            CryptoError::Rejected => "unpaired",
        })
    }
}

/// What a scanned pairing code names: where the desktop listens and its one-time offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// `http://<ip>:<port>`, without a trailing slash.
    pub base: String,
    pub offer: PairingOffer,
}

/// Reads the QR code's text, `http://<ip>:<port>/#pair=<base64url(json)>`.
///
/// Only an IPv4 address of the local network or this device counts (the desktop listens nowhere
/// else), so a code that names a host on the internet cannot lead the app's answers there.
///
/// # Errors
/// `code` for anything that is no Gitoodo pairing code, `outdated` for a code of a desktop that
/// no longer serves this app's version, `desktop_outdated` for one older than this app can talk
/// to ([`negotiate`]).
pub fn read_link(text: &str) -> Result<Link, Refusal> {
    let not_a_code = || Refusal::new("code");
    let rest = text.trim().strip_prefix("http://").ok_or_else(not_a_code)?;
    let (authority, fragment) = rest.split_once('#').ok_or_else(not_a_code)?;
    let authority = authority.strip_suffix('/').unwrap_or(authority);
    let address: SocketAddrV4 = authority.parse().map_err(|_| not_a_code())?;
    if !local_address(*address.ip()) || address.port() == 0 {
        return Err(not_a_code());
    }
    let payload = fragment.strip_prefix("pair=").ok_or_else(not_a_code)?;
    let json = crypto::decode(payload).map_err(|_| not_a_code())?;
    let offer: PairingOffer = serde_json::from_slice(&json).map_err(|_| not_a_code())?;
    negotiate(offer.v, offer.m)?;
    let key_ok = crypto::decode(&offer.k).is_ok_and(|k| k.len() == KEY_LEN);
    let token_ok = crypto::decode(&offer.t).is_ok_and(|t| t.len() == TOKEN_LEN);
    if !key_ok || !token_ok {
        return Err(not_a_code());
    }
    Ok(Link {
        base: format!("http://{address}"),
        offer,
    })
}

/// The addresses the desktop's access answers from (`local_peer` in `gitoodo_core`).
const fn local_address(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_loopback() || ip.is_link_local()
}

/// A started pairing: the request for `POST /api/pair` and the device key it agrees on.
pub struct PairStart {
    key: Key,
    pub body: serde_json::Value,
}

impl std::fmt::Debug for PairStart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PairStart(***)")
    }
}

/// Builds the pairing request for `offer` at `now_ms` (unix milliseconds) under the name the
/// desktop lists the phone by, in the version both speak ([`negotiate`]): a desktop before the
/// compatibility window accepts only its own.
///
/// # Errors
/// `expired` when the offer ran out, `code` for an offer whose keys do not fit, `malformed` when
/// the random generator failed, `outdated` or `desktop_outdated` when the versions do not meet.
pub fn start_pairing(offer: &PairingOffer, name: &str, now_ms: i64) -> Result<PairStart, Refusal> {
    let spoken = negotiate(offer.v, offer.m)?;
    if offer.x.saturating_mul(1000) <= now_ms {
        return Err(Refusal::new("expired"));
    }
    let host_public = crypto::decode(&offer.k).map_err(|_| Refusal::new("code"))?;
    let token = Zeroizing::new(crypto::decode(&offer.t).map_err(|_| Refusal::new("code"))?);
    let private = crypto::x25519().map_err(|_| Refusal::new("malformed"))?;
    let public = private.public().to_vec();
    let shared = private
        .agree(&host_public)
        .map_err(|_| Refusal::new("code"))?;
    let key = crypto::device_key(shared.as_ref(), &token, &public, &host_public)?;
    let hello = serde_json::json!({ "name": name, "ts": now_ms }).to_string();
    let body = serde_json::json!({
        "v": spoken,
        "m": MIN_PEER,
        "p": crypto::encode(&public),
        "h": crypto::encode(&crypto::pairing_proof(&token, &public)?),
        "c": crypto::seal(&key, AAD_PAIR, hello.as_bytes())?,
    });
    Ok(PairStart { key, body })
}

/// What the phone keeps after pairing: where the desktop listens, the device id, the desktop's
/// name, the device key and, once the desktop allows remote access, the relay grant (the `relay`
/// op). Stored as a whole in the system's secure store, never in the page.
#[derive(Clone, PartialEq, Eq)]
pub struct Paired {
    pub base: String,
    pub device: String,
    pub host: String,
    pub grant: Option<Grant>,
    key: Key,
}

impl std::fmt::Debug for Paired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Paired")
            .field("base", &self.base)
            .field("device", &self.device)
            .field("host", &self.host)
            .field("grant", &self.grant.as_ref().map(|g| g.expires))
            .finish_non_exhaustive()
    }
}

#[derive(Serialize, Deserialize)]
struct StoredPaired {
    base: String,
    device: String,
    host: String,
    key: String,
    /// Missing in what an app before remote access stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    grant: Option<Grant>,
}

impl Paired {
    /// The form for the secure store, the key included. Never log it.
    #[must_use]
    pub fn to_secret(&self) -> Zeroizing<String> {
        let stored = StoredPaired {
            base: self.base.clone(),
            device: self.device.clone(),
            host: self.host.clone(),
            key: self.key.to_text().to_string(),
            grant: self.grant.clone(),
        };
        Zeroizing::new(serde_json::to_string(&stored).unwrap_or_default())
    }

    /// What the app's push half opens pushes with (iOS notification extension, Android push
    /// service; `docs/mobile.md`, "Push"): `{"device","key"}`, the device id for the associated
    /// data and the device key. Kept apart from the pairing in the secure store; never log it.
    #[must_use]
    pub fn push_secret(&self) -> Zeroizing<String> {
        let secret = serde_json::json!({
            "device": self.device,
            "key": self.key.to_text().as_str(),
        });
        Zeroizing::new(secret.to_string())
    }

    /// Opens a push's sealed content (`c`) for this pairing: the same as the platform halves do,
    /// for the tests and the local trial.
    ///
    /// # Errors
    /// `malformed` when it does not open with the device key or is no JSON.
    pub fn open_push(&self, sealed: &str) -> Result<serde_json::Value, Refusal> {
        let plain = crypto::open(&self.key, &crate::aad_push(&self.device), sealed)
            .map_err(|_| Refusal::new("malformed"))?;
        serde_json::from_slice(&plain).map_err(|_| Refusal::new("malformed"))
    }

    /// Reads what [`Paired::to_secret`] wrote.
    ///
    /// # Errors
    /// Not that form, or the key is not 32 bytes of base64url.
    pub fn from_secret(text: &str) -> Result<Self, CryptoError> {
        let stored: StoredPaired =
            serde_json::from_str(text).map_err(|_| CryptoError::Malformed)?;
        let key = Key::from_text(&Zeroizing::new(stored.key))?;
        Ok(Self {
            base: stored.base,
            device: stored.device,
            host: stored.host,
            grant: stored.grant,
            key,
        })
    }

    /// The bearer the relay takes for calls with the kept grant.
    ///
    /// # Errors
    /// `malformed` when the grant's id or salt do not decode.
    pub fn relay_bearer(&self, grant: &Grant) -> Result<Key, Refusal> {
        Ok(grant.bearer(&self.key)?)
    }
}

/// Opens the desktop's answer to the pairing request (`{"c": sealed welcome}`).
///
/// # Errors
/// `malformed` when it does not open with the agreed key or lacks the device or the host.
pub fn finish_pairing(
    start: PairStart,
    base: &str,
    reply: &serde_json::Value,
) -> Result<Paired, Refusal> {
    #[derive(Deserialize)]
    struct Welcome {
        device: String,
        host: String,
    }
    let sealed = sealed_of(reply)?;
    let plain =
        crypto::open(&start.key, AAD_PAIRED, sealed).map_err(|_| Refusal::new("malformed"))?;
    let welcome: Welcome = serde_json::from_slice(&plain).map_err(|_| Refusal::new("malformed"))?;
    Ok(Paired {
        base: base.to_owned(),
        device: welcome.device,
        host: welcome.host,
        grant: None,
        key: start.key,
    })
}

fn sealed_of(reply: &serde_json::Value) -> Result<&str, Refusal> {
    reply
        .get("c")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| Refusal::new("malformed"))
}

/// A fresh call id: 16 random bytes, base64url.
///
/// # Errors
/// `malformed` when the random generator failed.
pub fn call_id() -> Result<String, Refusal> {
    Ok(crypto::encode(&crypto::random(16)?))
}

/// The body of `POST /api/call` for `op` with `args`, under the call id `id` at `now_ms`, in this
/// build's [`VERSION`].
///
/// # Errors
/// `malformed` for an operation outside [`OPS`] or when sealing failed.
pub fn seal_call(
    paired: &Paired,
    id: &str,
    now_ms: i64,
    op: &str,
    args: &serde_json::Value,
) -> Result<serde_json::Value, Refusal> {
    seal_call_as(paired, VERSION, id, now_ms, op, args)
}

/// [`seal_call`] in the protocol version `spoken`, for a desktop that speaks only an older one;
/// the envelope also names the oldest version this build speaks ([`MIN_PEER`]), so a newer
/// desktop may answer in its own.
///
/// # Errors
/// As [`seal_call`].
pub fn seal_call_as(
    paired: &Paired,
    spoken: u8,
    id: &str,
    now_ms: i64,
    op: &str,
    args: &serde_json::Value,
) -> Result<serde_json::Value, Refusal> {
    if !OPS.contains(&op) {
        return Err(Refusal::new("malformed"));
    }
    let call = if args.is_null() {
        serde_json::json!({ "id": id, "ts": now_ms, "op": op })
    } else {
        serde_json::json!({ "id": id, "ts": now_ms, "op": op, "args": args })
    };
    let sealed = crypto::seal(
        &paired.key,
        &aad_call(&paired.device),
        call.to_string().as_bytes(),
    )?;
    Ok(serde_json::json!({ "v": spoken, "m": MIN_PEER, "d": paired.device, "c": sealed }))
}

/// The data of the desktop's reply to the call `id`.
///
/// # Errors
/// `unpaired` when the reply does not open with the device key, `malformed` when it names another
/// call or has the wrong form, and the desktop's category (with its data) for a refused call.
pub fn open_reply(
    paired: &Paired,
    id: &str,
    reply: &serde_json::Value,
) -> Result<serde_json::Value, Refusal> {
    #[derive(Deserialize)]
    struct Reply {
        re: String,
        ok: bool,
        #[serde(default)]
        data: Option<serde_json::Value>,
        #[serde(default)]
        error: Option<String>,
    }
    let sealed = sealed_of(reply)?;
    let plain = crypto::open(&paired.key, &aad_reply(&paired.device), sealed)
        .map_err(|_| Refusal::new("unpaired"))?;
    let reply: Reply = serde_json::from_slice(&plain).map_err(|_| Refusal::new("malformed"))?;
    if reply.re != id {
        return Err(Refusal::new("malformed"));
    }
    if reply.ok {
        Ok(reply.data.unwrap_or(serde_json::Value::Null))
    } else {
        Err(Refusal {
            category: reply.error.unwrap_or_else(|| "malformed".to_owned()),
            data: reply.data,
        })
    }
}

/// The refusal an HTTP error answer carries: `{"error": <category>}`, `network` otherwise. A
/// version refusal of a desktop since the compatibility window names its range
/// (`"protocol": {"version", "min"}`), which the refusal keeps as its data.
#[must_use]
pub fn refusal_of(body: Option<&serde_json::Value>) -> Refusal {
    let Some(category) = body
        .and_then(|b| b.get("error"))
        .and_then(serde_json::Value::as_str)
    else {
        return Refusal::new("network");
    };
    let protocol = body
        .and_then(|b| b.get("protocol"))
        .filter(|p| serde_json::from_value::<Protocol>((*p).clone()).is_ok());
    Refusal {
        category: category.to_owned(),
        data: protocol.map(|p| serde_json::json!({ "protocol": p })),
    }
}

/// What the phone does after a version refusal while it spoke `spoken`: `Some(lower)` to try
/// once more in an older version, `None` when the refusal stands.
///
/// A desktop since the compatibility window names its range with the refusal and serves every
/// version inside it, so its refusal stands. A bare `outdated` comes from a desktop before the
/// window, which served exactly its own version, at most 3 and so older than `spoken`: the phone
/// steps down while it still speaks an older version, and once it speaks none the desktop is the
/// one to update ([`final_refusal`]).
#[must_use]
pub fn step_down(refusal: &Refusal, spoken: u8) -> Option<u8> {
    if refusal.category != "outdated" || refusal.data.is_some() {
        return None;
    }
    (spoken > MIN_PEER).then(|| spoken - 1)
}

/// The refusal the phone shows once it cannot step down any further: a bare `outdated` then means
/// the desktop is older than every version this build speaks.
#[must_use]
pub fn final_refusal(refusal: Refusal) -> Refusal {
    if refusal.category == "outdated" && refusal.data.is_none() {
        Refusal::new("desktop_outdated")
    } else {
        refusal
    }
}

#[cfg(test)]
mod tests;
