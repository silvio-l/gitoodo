//! Phone access (#1687): the desktop app serves a small web app to phones in the same local
//! network, so "Fragen an mich" can be read and answered from the phone. A phone pairs once by
//! scanning a QR code; every request after that is end-to-end encrypted with the device key from
//! that pairing, because a browser gets no trusted HTTPS on a local address. The protocol is in
//! `docs/mobile.md`; the phone side is `src/mobile/`.
//!
//! [`MobileHub`] holds the open pairing, the paired devices and their keys (keychain, cached
//! in memory) and checks every request: device, key, time window and replay. [`server`] is the
//! HTTP side; what a request does is up to the app ([`server::MobileBackend`]).

pub use gitoodo_mobile_protocol::crypto;
pub mod feedback;
pub mod history;
pub mod link;
pub mod orchestrator;
pub mod push;
pub mod qr;
pub mod releases;
mod remote;
pub mod status;
pub use remote::{DEFAULT_REMOTE_RELAY, RelayRegistration, RemoteSettings, remote_address};
pub mod server;

use crate::answer::Answer;
use crate::model::IssueKind;
use crate::secrets::{SecretError, SecretStore, Token};
use crate::store::StoreError;
use crate::store::mobile::{MobileRegistry, PairedDevice, load_mobile, save_mobile};
use crypto::{CryptoError, HostSecret, Key};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use gitoodo_mobile_protocol::{AAD_PAIR, AAD_PAIRED, Mismatch, aad_call, aad_reply, negotiate};

/// Protocol version and range, the pairing offer, the `sync` reply and the labels: one source
/// for both ends (`gitoodo_mobile_protocol`), which the native phone app uses as well. The
/// desktop serves every phone of [`MIN_PEER`]`..=`[`VERSION`] (`docs/mobile.md`,
/// "Compatibility").
pub use gitoodo_mobile_protocol::compat::{Capability, SyncReply};
pub use gitoodo_mobile_protocol::{MIN_PEER, OPS, PairingOffer, Protocol, VERSION};

/// How long a pairing QR code stays valid.
pub const PAIRING_SECS: i64 = 10 * 60;
/// How far a request's time may differ from the desktop's clock.
pub const CLOCK_WINDOW_MS: i64 = 2 * 60 * 1000;
/// Most phones paired at once.
pub const MAX_DEVICES: usize = 10;
/// Longest device name kept.
const MAX_NAME: usize = 60;
/// Port the access tries first; another free one when it is taken.
pub const DEFAULT_PORT: u16 = 47_823;

/// This computer's private IPv4 addresses a phone in the same network can reach, the likeliest
/// home or office network first (`192.168.*`, then `10.*`, then `172.16–31.*`, where container
/// bridges live).
#[must_use]
pub fn lan_addresses() -> Vec<std::net::Ipv4Addr> {
    let mut found: Vec<std::net::Ipv4Addr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|iface| match iface.addr {
            if_addrs::IfAddr::V4(v4) if v4.ip.is_private() => Some(v4.ip),
            _ => None,
        })
        .collect();
    sort_addresses(&mut found);
    found
}

fn sort_addresses(found: &mut Vec<std::net::Ipv4Addr>) {
    let rank = |ip: &std::net::Ipv4Addr| match ip.octets()[0] {
        192 => 0,
        10 => 1,
        _ => 2,
    };
    found.sort_by_key(|ip| (rank(ip), *ip));
    found.dedup();
}

/// The address the phone opens: `http://ip:port/`, with the pairing fragment when given.
#[must_use]
pub fn page_url(ip: std::net::Ipv4Addr, port: u16, offer: Option<&PairingOffer>) -> String {
    offer.map_or_else(
        || format!("http://{ip}:{port}/"),
        |offer| format!("http://{ip}:{port}/#{}", offer.fragment()),
    )
}

/// Keychain account of a device key.
#[must_use]
pub fn key_account(device: &str) -> String {
    format!("mobile-device-{device}")
}

/// `POST /api/pair`.
#[derive(Debug, Clone, Deserialize)]
pub struct PairRequest {
    /// The version the phone speaks.
    pub v: u8,
    /// The oldest version it speaks; missing from a phone before the compatibility window.
    #[serde(default)]
    pub m: Option<u8>,
    /// The phone's X25519 public key.
    pub p: String,
    /// `HMAC-SHA256(token, label || p)`.
    pub h: String,
    /// Sealed [`PairHello`].
    pub c: String,
}

#[derive(Debug, Clone, Deserialize)]
struct PairHello {
    name: String,
    ts: i64,
    /// A phone app's push address (#1897); the web page sends none.
    #[serde(default)]
    push: Option<push::PushRegistration>,
}

#[derive(Debug, Clone, Serialize)]
struct PairWelcome<'a> {
    device: &'a str,
    host: &'a str,
}

pub use gitoodo_mobile_protocol::relay::CallRequest;

/// One request of a paired phone, after it was opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    /// Random request id; the reply names it, and it never counts twice.
    pub id: String,
    /// The phone's clock, unix milliseconds.
    pub ts: i64,
    pub op: Op,
}

impl Call {
    /// Reads an opened call. An op this desktop does not know (a newer phone's) is
    /// [`Op::Unsupported`], which the phone is told per call; the request itself stands.
    ///
    /// # Errors
    /// No call, or a known op whose arguments do not fit.
    fn parse(plain: &[u8]) -> Result<Self, MobileError> {
        #[derive(Deserialize)]
        struct Raw {
            id: String,
            ts: i64,
            op: String,
            #[serde(default)]
            args: Option<serde_json::Value>,
        }
        let raw: Raw = serde_json::from_slice(plain).map_err(|_| MobileError::Malformed)?;
        let op = if OPS.contains(&raw.op.as_str()) {
            let tagged = match raw.args {
                Some(args) => serde_json::json!({ "op": raw.op, "args": args }),
                None => serde_json::json!({ "op": raw.op }),
            };
            serde_json::from_value(tagged).map_err(|_| MobileError::Malformed)?
        } else {
            Op::Unsupported
        };
        Ok(Self {
            id: raw.id,
            ts: raw.ts,
            op,
        })
    }
}

/// What a phone asks for. Unknown fields of the arguments are ignored, so a newer phone may add
/// optional ones.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "op", content = "args", rename_all = "lowercase")]
pub enum Op {
    /// The open questions of every account.
    Questions,
    /// The open questions with their list version (#1873); only the version when the phone
    /// already has that one. The phone asks this every few seconds while it is open.
    Sync(SyncArgs),
    /// Answers one question card, as the desktop's card does.
    Answer(AnswerArgs),
    /// Posts a free reply on an item without a card.
    Comment(CommentArgs),
    /// Closes an issue (or a task), posting the optional reason first (#1876).
    Close(CloseArgs),
    /// Finishes a task: done (optionally closed) or back to the orchestrator (#1876).
    Finish(FinishArgs),
    /// Ticks or unticks one item of a task's checklist (#1876).
    Tick(TickArgs),
    /// Hides a question until a time, as the desktop's "Later" (#1876).
    Snooze(SnoozeArgs),
    /// Brings a snoozed question back at once, as the desktop's "Show again" (#2118).
    Unsnooze(UnsnoozeArgs),
    /// The repositories with their autopilot switch (#1895).
    Repos,
    /// The running and the latest sessions of one repository (#1895).
    Sessions(RepoArgs),
    /// Switches the autopilot of one repository on or to paused, as the window's switch (#1895).
    Autopilot(AutopilotArgs),
    /// One page of a listed item's text and history for the detail page (#2114), from the
    /// desktop's list ([`history::item_page`]).
    Item(ItemArgs),
    /// The phone app's push address (#1897), sent again whenever the system renews the token;
    /// `null` stops push messages to this phone. The hub stores it, the app sees no call.
    Relay,
    Push(Option<push::PushRegistration>),
    /// The desktop's status page in short (#2115): its parts, figures and running workers, the
    /// texts in the phone's language. Only read; the window's repair steps stay on the desktop.
    Status(Option<StatusArgs>),
    /// The current release of every repository the phone may see, with its progress and issues
    /// (#2060). Only read.
    Releases,
    /// The desktop's overview page in short (#2060): running workers, the computer's state, the
    /// releases' progress and what they finished; the state's sentence in the phone's language.
    Overview(Option<StatusArgs>),
    /// A message or bug report from the phone (#2116), sent by the app through its feedback
    /// relay and outbox ([`feedback::phone_message`]).
    Feedback(feedback::FeedbackArgs),
    /// A person's decision on one "Remember?" card entry (#2236): remember (optionally with an
    /// edited text), remove (archive) or restore it (Undo), as the desktop's card
    /// ([`crate::memory::inbox`]).
    Remember(RememberArgs),
    /// A person's action on the card of a merge held back (#3032): run the check, merge anyway
    /// or try again, as the desktop's card ([`MergeBlockArgs`]).
    #[serde(rename = "merge_block")]
    MergeBlock(MergeBlockArgs),
    /// An op of a newer phone this desktop does not know: answered with the per-call error
    /// `unsupported`, never handed to the app.
    #[serde(skip)]
    Unsupported,
}

/// `status`: the phone's language for the status texts (`de`, `en`, `zh-Hans`, `hi`, `es`,
/// `ar`); missing or unknown is English.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct StatusArgs {
    #[serde(default)]
    pub lang: Option<String>,
}

/// `sessions`: the repository.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RepoArgs {
    pub account: String,
    pub repo: String,
}

/// `item`: the listed item and, for an older page, the oldest comment the phone shows.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ItemArgs {
    pub account: String,
    pub repo: String,
    pub number: u64,
    #[serde(default)]
    pub before: Option<u64>,
}

/// `autopilot`: the repository and the switch: `true` on, `false` paused.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AutopilotArgs {
    pub account: String,
    pub repo: String,
    pub on: bool,
}

/// `close`: the item and the optional reason, posted as a comment before closing.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CloseArgs {
    pub account: String,
    pub repo: String,
    pub number: u64,
    pub kind: IssueKind,
    #[serde(default)]
    pub reason: Option<String>,
}

/// `finish`: the task, how it ends and the person's comment as the desktop's task card writes it
/// (`lead`, the optional `note` under `label`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FinishArgs {
    pub account: String,
    pub repo: String,
    pub number: u64,
    pub kind: IssueKind,
    pub finish: crate::human_task::Finish,
    pub lead: String,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
}

/// `tick`: one checklist item of a task, by its index and text (both must still match).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TickArgs {
    pub account: String,
    pub repo: String,
    pub number: u64,
    pub kind: IssueKind,
    pub index: usize,
    pub text: String,
    pub checked: bool,
}

/// `snooze`: the question and its wake-up time (unix seconds, the phone's choice of preset).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SnoozeArgs {
    pub account: String,
    pub repo: String,
    pub number: u64,
    pub until: i64,
}

/// `remember`: the proposed memory entry and the decision, flattened as the desktop sends it
/// (`{"id": 4, "decision": "remember", "text": "…"}`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RememberArgs {
    pub id: i64,
    #[serde(flatten)]
    pub decision: crate::memory::inbox::Decision,
}

/// `merge_block`: the card's pull request and what the person wants (#3032): `rerun` ("Run the
/// check", for a merge held for promises), `waive` ("Merge anyway", the same) or `retry` ("Try
/// again").
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MergeBlockArgs {
    pub account: String,
    pub repo: String,
    pub pull: u64,
    pub action: MergeBlockAction,
}

/// What a person asks of the card of a merge held back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeBlockAction {
    Rerun,
    Waive,
    Retry,
}

/// `unsnooze`: the question to wake.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct UnsnoozeArgs {
    pub account: String,
    pub repo: String,
    pub number: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AnswerArgs {
    pub account: String,
    pub repo: String,
    pub number: u64,
    pub kind: IssueKind,
    pub block: String,
    pub answers: Vec<Answer>,
    #[serde(default)]
    pub note: Option<String>,
}

/// `sync`: the list version the phone shows, if any.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct SyncArgs {
    #[serde(default)]
    pub since: Option<String>,
}

/// The version of a phone list (#1873): a fingerprint of exactly what the phone would show, so
/// every change counts (a new poll, an answer from any client, a snooze running out, a repo
/// switched off) without bookkeeping at each place that changes the list.
#[must_use]
pub fn list_version(items: &serde_json::Value) -> String {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(items.to_string().as_bytes());
    digest[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// The `sync` reply for a phone that shows `since`: the list only when its version differs, with
/// this desktop's range and capabilities. The app adds the orchestrator's version
/// ([`orchestrator::orchestrator_version`]) in orchestrator mode: the phone asks `repos` and
/// `sessions` again when it changed.
#[must_use]
pub fn sync_reply(items: serde_json::Value, since: Option<&str>) -> SyncReply {
    let version = list_version(&items);
    let unchanged = since == Some(version.as_str());
    SyncReply {
        version,
        items: (!unchanged).then_some(items),
        orchestrator: None,
        snoozed: None,
        memory: None,
        merge_blocks: None,
        status: None,
        releases: None,
        overview: None,
        protocol: Some(Protocol::OURS),
        caps: Some(
            Capability::ALL
                .iter()
                // The relay and feedback depend on the app's settings and build: it adds them.
                .filter(|(cap, _)| !matches!(cap, Capability::Relay | Capability::Feedback))
                .map(|(cap, _)| *cap)
                .collect(),
        ),
    }
}

/// The reply `data` of the op named `op` in the shape a phone of protocol `version` reads
/// (`docs/mobile.md`, "Compatibility"). Every change so far was additive, which an older phone
/// ignores; what an older phone cannot use is left out anyway, so it never acts on it. A future
/// change of an op's shape converts back here for the versions before it, as long as they are
/// served.
#[must_use]
pub fn shape_reply(op: &str, version: u8, mut data: serde_json::Value) -> serde_json::Value {
    if op == "sync"
        && version < 3
        && let Some(object) = data.as_object_mut()
    {
        // The orchestrator's version arrived with version 3 (#1895).
        object.remove("orchestrator");
    }
    data
}

/// A refused call: the category the phone shows and, for some, what it needs to say more
/// (`already_answered` names where the answer came from, #1873). Never forge text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallError {
    pub category: String,
    pub data: Option<serde_json::Value>,
}

impl From<String> for CallError {
    fn from(category: String) -> Self {
        Self {
            category,
            data: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CommentArgs {
    pub account: String,
    pub repo: String,
    pub number: u64,
    pub kind: IssueKind,
    pub body: String,
}

/// The reply to a [`Call`], sealed for the phone.
#[derive(Debug, Clone, Serialize)]
pub struct Reply {
    pub re: String,
    pub ok: bool,
    /// The result; on a refusal, what the category needs (`already_answered`: `{"by": …}`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
    /// Error category, never a forge text with details.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Why a request was refused. The phone learns the category only.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MobileError {
    #[error("malformed request")]
    Malformed,
    /// A phone of a protocol version older than [`MIN_PEER`]: the page reloads to get the
    /// desktop's page, the app needs an update from its store.
    #[error("phone of an older protocol version")]
    Outdated,
    /// A phone that speaks only versions newer than [`VERSION`]: Gitoodo on this computer needs
    /// an update.
    #[error("phone of a newer protocol version")]
    DesktopOutdated,
    /// Unknown device, or a message that does not open with its key.
    #[error("device not paired")]
    Unpaired,
    #[error("phone clock differs too much")]
    Clock,
    #[error("request already seen")]
    Replay,
    /// No pairing open, or it expired.
    #[error("no pairing open")]
    NoPairing,
    #[error("too many paired devices")]
    Full,
    #[error("keychain: {0}")]
    Keychain(String),
    #[error("state file: {0}")]
    Store(String),
    #[error("random generator failed")]
    Random,
}

impl MobileError {
    /// The category the phone and the log see.
    #[must_use]
    pub const fn category(&self) -> &'static str {
        match self {
            Self::Malformed => "malformed",
            Self::Outdated => "outdated",
            Self::DesktopOutdated => "desktop_outdated",
            Self::Unpaired => "unpaired",
            Self::Clock => "clock",
            Self::Replay => "replay",
            Self::NoPairing => "pairing",
            Self::Full => "full",
            Self::Keychain(_) => "keychain",
            Self::Store(_) => "store",
            Self::Random => "random",
        }
    }
}

impl From<Mismatch> for MobileError {
    fn from(mismatch: Mismatch) -> Self {
        match mismatch {
            Mismatch::PeerTooOld => Self::Outdated,
            Mismatch::PeerTooNew => Self::DesktopOutdated,
        }
    }
}

impl From<CryptoError> for MobileError {
    fn from(err: CryptoError) -> Self {
        match err {
            CryptoError::Random => Self::Random,
            CryptoError::Malformed => Self::Malformed,
            CryptoError::Rejected => Self::Unpaired,
        }
    }
}

impl From<SecretError> for MobileError {
    fn from(err: SecretError) -> Self {
        Self::Keychain(err.to_string())
    }
}

impl From<StoreError> for MobileError {
    fn from(err: StoreError) -> Self {
        Self::Store(err.to_string())
    }
}

struct Pending {
    secret: HostSecret,
    expires_at: i64,
}

/// A device whose request opened: its id and key, for sealing the reply, and the protocol
/// version its reply is shaped for ([`shape_reply`]).
#[derive(Debug, Clone)]
pub struct Session {
    pub device: PairedDevice,
    pub version: u8,
    key: Key,
}

#[derive(Default)]
struct State {
    pending: Option<Pending>,
    registry: MobileRegistry,
    keys: HashMap<String, Key>,
    /// Request ids per device inside the clock window, oldest first.
    seen: HashMap<String, VecDeque<(i64, String)>>,
    /// Devices whose first request of this run was saved as `last_seen`.
    noted: Vec<String>,
}

/// Managed state of the phone access: open pairing, paired devices and their keys.
pub struct MobileHub {
    dir: PathBuf,
    secrets: Arc<dyn SecretStore>,
    state: Mutex<State>,
    /// Counts the registry's writes, so the relay link publishes a changed verifier set at once
    /// and follows the switch (`link`).
    changes: tokio::sync::watch::Sender<u64>,
}

impl std::fmt::Debug for MobileHub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MobileHub")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

/// Keeps the printable part of a phone's self-chosen name, at most [`MAX_NAME`] characters.
fn clean_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Phone".to_owned()
    } else {
        trimmed.to_owned()
    }
}

impl MobileHub {
    /// # Errors
    /// Unreadable `mobile.json` from a newer app version.
    pub fn load(dir: PathBuf, secrets: Arc<dyn SecretStore>) -> Result<Self, StoreError> {
        let registry = load_mobile(&dir)?;
        Ok(Self {
            dir,
            secrets,
            state: Mutex::new(State {
                registry,
                ..State::default()
            }),
            changes: tokio::sync::watch::Sender::new(0),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn save(&self, registry: &MobileRegistry) -> Result<(), MobileError> {
        save_mobile(&self.dir, registry).map_err(MobileError::from)?;
        self.changes
            .send_modify(|count| *count = count.wrapping_add(1));
        Ok(())
    }

    /// Changes with every write of the registry: pairings, grants, the remote switch.
    #[must_use]
    pub fn subscribe(&self) -> tokio::sync::watch::Receiver<u64> {
        self.changes.subscribe()
    }

    #[must_use]
    pub fn devices(&self) -> Vec<PairedDevice> {
        self.lock().registry.devices.clone()
    }

    #[must_use]
    pub fn port(&self) -> Option<u16> {
        self.lock().registry.port
    }

    /// Remembers the port the access listens on.
    ///
    /// # Errors
    /// The registry could not be saved.
    pub fn set_port(&self, port: u16) -> Result<(), MobileError> {
        let mut state = self.lock();
        if state.registry.port == Some(port) {
            return Ok(());
        }
        state.registry.port = Some(port);
        self.save(&state.registry)
    }

    /// Whether the access should listen: a pairing is open or a phone is paired.
    #[must_use]
    pub fn wanted(&self, now_secs: i64) -> bool {
        self.pairing_expires(now_secs).is_some() || !self.lock().registry.devices.is_empty()
    }

    /// Opens a new pairing (an older one is dropped) and returns its QR payload.
    ///
    /// # Errors
    /// Too many paired devices, or the random generator failed.
    pub fn start_pairing(&self, now_secs: i64) -> Result<PairingOffer, MobileError> {
        let mut state = self.lock();
        if state.registry.devices.len() >= MAX_DEVICES {
            return Err(MobileError::Full);
        }
        let secret = HostSecret::generate()?;
        let expires_at = now_secs + PAIRING_SECS;
        let offer = PairingOffer {
            v: VERSION,
            m: Some(MIN_PEER),
            k: crypto::encode(secret.public()),
            t: crypto::encode(secret.token()),
            x: expires_at,
            relay_origin: state.registry.relay_origin.clone(),
            cid: state.registry.cid.clone(),
            r: Some(Self::relay_of(&state)),
        };
        state.pending = Some(Pending { secret, expires_at });
        Ok(offer)
    }

    pub fn cancel_pairing(&self) {
        self.lock().pending = None;
    }

    /// When the open pairing expires; `None` when none is open (an expired one is dropped).
    #[must_use]
    pub fn pairing_expires(&self, now_secs: i64) -> Option<i64> {
        let mut state = self.lock();
        match &state.pending {
            Some(p) if p.expires_at > now_secs => Some(p.expires_at),
            Some(_) => {
                state.pending = None;
                None
            }
            None => None,
        }
    }

    /// Completes the open pairing with a phone's request and returns the sealed welcome and
    /// the new device. A request without the pairing token leaves the pairing open.
    ///
    /// # Errors
    /// No open pairing, malformed request, wrong token, or the key could not be stored.
    pub fn pair(
        &self,
        request: &PairRequest,
        now_ms: i64,
        host_name: &str,
    ) -> Result<(String, PairedDevice), MobileError> {
        negotiate(request.v, request.m)?;
        let phone_public = crypto::decode(&request.p)?;
        let proof = crypto::decode(&request.h)?;
        let now_secs = now_ms.div_euclid(1000);
        let mut state = self.lock();
        let pending = match state.pending.take() {
            Some(p) if p.expires_at > now_secs => p,
            _ => return Err(MobileError::NoPairing),
        };
        if !pending.secret.verify_proof(&phone_public, &proof) {
            state.pending = Some(pending);
            return Err(MobileError::Unpaired);
        }
        // From here on the token is proven: the pairing is used up whatever follows.
        let key = pending.secret.agree(&phone_public)?;
        let hello: PairHello = serde_json::from_slice(&crypto::open(&key, AAD_PAIR, &request.c)?)
            .map_err(|_| MobileError::Malformed)?;
        if (hello.ts - now_ms).abs() > CLOCK_WINDOW_MS {
            return Err(MobileError::Clock);
        }
        if state.registry.devices.len() >= MAX_DEVICES {
            return Err(MobileError::Full);
        }
        let id = crypto::encode(&crypto::random(16)?);
        let grant = Self::new_grant(&state.registry, &key, now_secs)?;
        self.secrets
            .set(&key_account(&id), &Token::new(key.to_text().as_str()))?;
        let device = PairedDevice {
            id: id.clone(),
            name: clean_name(&hello.name),
            paired_at: now_secs,
            last_seen: now_secs,
            push: hello.push.and_then(push::PushRegistration::target),
            push_enabled: true,
            push_preview: true,
        };
        if let Some(grant) = grant {
            state.registry.grants.insert(id.clone(), grant);
        }
        state.registry.devices.push(device.clone());
        if let Err(err) = self.save(&state.registry) {
            state.registry.grants.remove(&id);
            state.registry.devices.retain(|d| d.id != id);
            let _ = self.secrets.delete(&key_account(&id));
            return Err(err);
        }
        state.keys.insert(id.clone(), key.clone());
        state.noted.push(id.clone());
        let welcome = serde_json::to_vec(&PairWelcome {
            device: &id,
            host: host_name,
        })
        .map_err(|_| MobileError::Malformed)?;
        Ok((crypto::seal(&key, AAD_PAIRED, &welcome)?, device))
    }

    fn key_of(&self, state: &mut State, device: &str) -> Result<Key, MobileError> {
        if let Some(key) = state.keys.get(device) {
            return Ok(key.clone());
        }
        let token = self
            .secrets
            .get(&key_account(device))?
            .ok_or(MobileError::Unpaired)?;
        let key = Key::from_text(token.expose())?;
        state.keys.insert(device.to_owned(), key.clone());
        Ok(key)
    }

    /// Opens a paired phone's request: known device, its key, the time window and no replay.
    ///
    /// # Errors
    /// See [`MobileError`]; an unknown device or a foreign key is [`MobileError::Unpaired`].
    pub fn open_call(
        &self,
        request: &CallRequest,
        now_ms: i64,
    ) -> Result<(Session, Call), MobileError> {
        let version = negotiate(request.v, request.m)?;
        let mut state = self.lock();
        let Some(index) = state
            .registry
            .devices
            .iter()
            .position(|d| d.id == request.d)
        else {
            return Err(MobileError::Unpaired);
        };
        let key = self.key_of(&mut state, &request.d)?;
        let plain = crypto::open(&key, &aad_call(&request.d), &request.c)?;
        let call = Call::parse(&plain)?;
        if call.id.is_empty() || call.id.len() > 64 {
            return Err(MobileError::Malformed);
        }
        if call.ts.abs_diff(now_ms) > CLOCK_WINDOW_MS.unsigned_abs() {
            return Err(MobileError::Clock);
        }
        self.admit_call(&mut state, &request.d, &call, now_ms)?;
        let now_secs = now_ms.div_euclid(1000);
        state.registry.devices[index].last_seen = now_secs;
        let device = state.registry.devices[index].clone();
        if !state.noted.contains(&device.id) {
            state.noted.push(device.id.clone());
            // Saved once per run, so the list shows a sensible "last active" after a restart;
            // a failed save only loses that time.
            if let Err(err) = self.save(&state.registry) {
                tracing::warn!(event = "mobile_save_failed", component = "mobile", error = %err);
            }
        }
        Ok((
            Session {
                device,
                version,
                key,
            },
            call,
        ))
    }

    fn admit_call(
        &self,
        state: &mut State,
        device: &str,
        call: &Call,
        now_ms: i64,
    ) -> Result<(), MobileError> {
        let seen = state.seen.entry(device.to_owned()).or_default();
        while seen
            .front()
            .is_some_and(|(at, _)| now_ms.saturating_sub(*at) > 2 * CLOCK_WINDOW_MS)
        {
            seen.pop_front();
        }
        if seen.iter().any(|(_, id)| *id == call.id) {
            return Err(MobileError::Replay);
        }
        if state
            .registry
            .replays
            .get(device)
            .and_then(|ids| ids.get(&call.id))
            .is_some_and(|expires| *expires >= now_ms)
        {
            return Err(MobileError::Replay);
        }
        if state.registry.relay_origin.is_some() {
            let mut registry = state.registry.clone();
            let ids = registry.replays.entry(device.to_owned()).or_default();
            ids.retain(|_, expires| *expires >= now_ms);
            ids.insert(call.id.clone(), call.ts.saturating_add(CLOCK_WINDOW_MS));
            self.save(&registry)?;
            state.registry = registry;
        }
        seen.push_back((now_ms, call.id.clone()));
        Ok(())
    }

    /// Seals the reply to `session`'s request.
    ///
    /// # Errors
    /// The random generator failed.
    pub fn seal_reply(session: &Session, reply: &Reply) -> Result<String, MobileError> {
        let json = serde_json::to_vec(reply).map_err(|_| MobileError::Malformed)?;
        Ok(crypto::seal(
            &session.key,
            &aad_reply(&session.device.id),
            &json,
        )?)
    }

    /// Stores (or with `None` clears) the push address a paired phone's app sent (#1897).
    ///
    /// # Errors
    /// Unknown device, a token or grant of the wrong form, or the registry could not be saved.
    pub fn set_push(
        &self,
        id: &str,
        registration: Option<push::PushRegistration>,
    ) -> Result<(), MobileError> {
        let target = match registration {
            Some(registration) => Some(registration.target().ok_or(MobileError::Malformed)?),
            None => None,
        };
        self.update_device(id, |device| device.push = target)
    }

    /// The user's switches for push messages to a phone: on/off and with or without content.
    ///
    /// # Errors
    /// Unknown device, or the registry could not be saved.
    pub fn set_push_options(
        &self,
        id: &str,
        enabled: bool,
        preview: bool,
    ) -> Result<(), MobileError> {
        self.update_device(id, |device| {
            device.push_enabled = enabled;
            device.push_preview = preview;
        })
    }

    fn update_device(
        &self,
        id: &str,
        change: impl FnOnce(&mut PairedDevice),
    ) -> Result<(), MobileError> {
        let mut state = self.lock();
        let before = state.registry.clone();
        let device = state
            .registry
            .devices
            .iter_mut()
            .find(|d| d.id == id)
            .ok_or(MobileError::Unpaired)?;
        change(device);
        if state.registry == before {
            return Ok(());
        }
        if let Err(err) = self.save(&state.registry) {
            state.registry = before;
            return Err(err);
        }
        Ok(())
    }

    fn relay_of(state: &State) -> String {
        state
            .registry
            .push_relay
            .clone()
            .unwrap_or_else(|| push::DEFAULT_RELAY.to_owned())
    }

    /// The relay pushes go through: the settings' address or [`push::DEFAULT_RELAY`].
    #[must_use]
    pub fn relay(&self) -> String {
        Self::relay_of(&self.lock())
    }

    /// The relay address the settings name; `None` = [`push::DEFAULT_RELAY`].
    #[must_use]
    pub fn push_relay(&self) -> Option<String> {
        self.lock().registry.push_relay.clone()
    }

    /// Sets the relay address; empty or the default one go back to the default.
    ///
    /// # Errors
    /// No https address (http only on this machine), or the registry could not be saved.
    pub fn set_push_relay(&self, address: Option<&str>) -> Result<(), push::PushError> {
        let address = match address.map(str::trim) {
            None | Some("") => None,
            Some(text) => {
                let url = push::relay_address(text)?;
                let text = url.as_str().trim_end_matches('/').to_owned();
                (text != push::DEFAULT_RELAY).then_some(text)
            }
        };
        let mut state = self.lock();
        if state.registry.push_relay == address {
            return Ok(());
        }
        let before = std::mem::replace(&mut state.registry.push_relay, address);
        if self.save(&state.registry).is_err() {
            state.registry.push_relay = before;
            return Err(push::PushError::Store);
        }
        Ok(())
    }

    /// The pushes `notice` makes: one per phone with a push address and push switched on,
    /// sealed with its device key unless the phone gets content-free pushes. A phone whose key
    /// cannot be read is left out (logged by category).
    #[must_use]
    pub fn push_jobs(&self, notice: &push::PushNotice, now_secs: i64) -> Vec<push::PushJob> {
        let mut state = self.lock();
        let devices: Vec<PairedDevice> = state
            .registry
            .devices
            .iter()
            .filter(|d| d.push_enabled && d.push.is_some())
            .cloned()
            .collect();
        let content = push::PushContent::of(notice, now_secs);
        devices
            .into_iter()
            .filter_map(|device| {
                let target = device.push?;
                let sealed = if device.push_preview {
                    let sealed = self
                        .key_of(&mut state, &device.id)
                        .map_err(|e| e.category())
                        .and_then(|key| {
                            push::seal_content(&key, &device.id, &content)
                                .map_err(|e| MobileError::from(e).category())
                        });
                    match sealed {
                        Ok(sealed) => Some(sealed),
                        Err(category) => {
                            tracing::warn!(event = "mobile_push_skipped", component = "mobile", device = %device.id, category);
                            return None;
                        }
                    }
                } else {
                    None
                };
                Some(push::PushJob {
                    device: device.id,
                    target,
                    kind: notice.kind,
                    sealed,
                })
            })
            .collect()
    }

    /// Drops a phone's push address after the relay called it useless, unless the phone sent a
    /// new one meanwhile.
    pub fn forget_push(&self, id: &str, token: &str) {
        let result = self.update_device(id, |device| {
            if device.push.as_ref().is_some_and(|t| t.token == token) {
                device.push = None;
            }
        });
        if let Err(err) = result {
            tracing::warn!(event = "mobile_save_failed", component = "mobile", error = %err);
        }
    }

    /// Unpairs a phone: its key leaves the keychain and the memory, its requests fail from now.
    ///
    /// # Errors
    /// The keychain or the registry could not be written.
    pub fn remove_device(&self, id: &str) -> Result<(), MobileError> {
        let mut state = self.lock();
        let mut registry = state.registry.clone();
        registry.grants.remove(id);
        registry.replays.remove(id);
        registry.devices.retain(|d| d.id != id);
        self.save(&registry)?;
        state.registry = registry;
        state.keys.remove(id);
        state.seen.remove(id);
        self.secrets.delete(&key_account(id))?;
        Ok(())
    }
}

#[cfg(test)]
mod compat_tests;
#[cfg(test)]
mod tests;
