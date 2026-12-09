//! Compatibility between a phone and a desktop of different builds (`docs/mobile.md`,
//! "Compatibility"). A phone from the App Store or Google Play cannot reload like the page, so
//! for a while after every release the two ends speak different protocol versions. Both ends
//! build on this module: the desktop serves every phone in [`MIN_PEER`]`..=`[`VERSION`] in the
//! shape that version understands, the phone talks to every desktop in that range and hides
//! what the desktop cannot do ([`Capability`]).
//!
//! Every type the phone reads from the desktop is tolerant: unknown fields are ignored and an
//! unknown enum value falls back to an `Unknown` variant, so an additive change on the desktop
//! never breaks an older phone.

use serde::{Deserialize, Serialize};

/// The protocol version this build speaks, on the wire and in the QR code. 2 (#1876): the
/// phone's item actions (`close`, `finish`, `tick`, `snooze`); 3 (#1895): the orchestrator
/// (`repos`, `sessions`, `autopilot`, the `orchestrator` version in `sync`).
/// `src/mobile/protocol.ts` carries the same number.
pub const VERSION: u8 = 3;

/// The oldest version of the other end this build still serves (the desktop) or talks to (the
/// phone). Raise it only as `docs/mobile.md` ("Compatibility", "Retiring a version") says: the
/// store versions of the phone app that speak it must be gone first.
pub const MIN_PEER: u8 = 1;

/// The ops every version since 1 knows, then the ones a [`Capability`] adds.
pub const BASE_OPS: [&str; 4] = ["sync", "questions", "answer", "comment"];

/// Every op a phone may call; the desktop answers anything else with the per-call error
/// `unsupported`, never with a refusal of the whole request.
pub const OPS: [&str; 21] = [
    "sync",
    "questions",
    "answer",
    "comment",
    "close",
    "finish",
    "tick",
    "snooze",
    "unsnooze",
    "repos",
    "sessions",
    "autopilot",
    "item",
    "push",
    "relay",
    "status",
    "releases",
    "overview",
    "feedback",
    "remember",
    "merge_block",
];

/// Why two ends cannot talk at all: the other end is too old for this build, or this build is
/// too old for the other end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mismatch {
    /// The other end speaks a version below [`MIN_PEER`].
    PeerTooOld,
    /// The other end only speaks versions above [`VERSION`].
    PeerTooNew,
}

/// The version two ends talk in: the other end speaks `peer` and, when it says so, as low as
/// `peer_min` (an end that does not say speaks only `peer`).
///
/// # Errors
/// [`Mismatch`] when no version lies in both ranges.
pub const fn negotiate(peer: u8, peer_min: Option<u8>) -> Result<u8, Mismatch> {
    if peer < MIN_PEER {
        return Err(Mismatch::PeerTooOld);
    }
    if peer <= VERSION {
        return Ok(peer);
    }
    let low = match peer_min {
        Some(low) => low,
        None => peer,
    };
    if low <= VERSION {
        Ok(VERSION)
    } else {
        Err(Mismatch::PeerTooNew)
    }
}

/// The range an end speaks, as the desktop names it in `sync` and in a version refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Protocol {
    /// The newest version it speaks.
    pub version: u8,
    /// The oldest version of the other end it still talks to.
    pub min: u8,
}

impl Protocol {
    /// This build's range.
    pub const OURS: Self = Self {
        version: VERSION,
        min: MIN_PEER,
    };
}

/// A feature the desktop offers beyond the [`BASE_OPS`]. The phone shows a feature only when the
/// desktop lists it; an unknown one (a newer desktop's) is [`Capability::Unknown`] and ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// `close`, `finish`, `tick`, `snooze` (#1876, version 2).
    ItemActions,
    /// `repos`, `sessions`, `autopilot` and the `orchestrator` version in `sync` (#1895,
    /// version 3).
    Orchestrator,
    /// `push`: the phone app hands the desktop its push address (#1897). It arrived with the
    /// compatibility window, so only a desktop that lists it has it ([`Capability::LISTED_ONLY`]).
    Push,
    Relay,
    /// `unsnooze` and the `snoozed` list in `sync`: the phone shows the questions put off with
    /// "Later" and brings them back (#2118). Listed only, like [`Capability::Push`].
    Snoozed,
    /// `status`: the desktop's status page in short, its parts, figures and running workers, and
    /// the `status` version in `sync` (#2115). It came after the compatibility window, so only a
    /// desktop that lists it has it ([`Capability::LISTED_ONLY`]).
    Status,
    /// `releases` and `overview`: the current release of every repository with its progress and
    /// issues, and the desktop's overview page in short, with their versions in `sync` (#2060).
    /// Listed only, like [`Capability::Status`].
    Releases,
    /// `item`: the detail page's text and whole history, page by page (#2114). It came after
    /// the compatibility window ([`Capability::LISTED_ONLY`]); without it the phone shows the
    /// list item's latest comments.
    History,
    /// `feedback`: a message or bug report from the phone, sent by the desktop through its own
    /// feedback relay and outbox (#2116). Listed only by a desktop whose build has a feedback
    /// relay ([`Capability::LISTED_ONLY`]).
    Feedback,
    /// `remember` and the `memory` cards in `sync`: the "Remember?" cards under "Asked of me",
    /// the global proposals of the workers' memory with one decision per entry (#2236). Listed
    /// only ([`Capability::LISTED_ONLY`]).
    Memory,
    /// `merge_block` and the `merge_blocks` cards in `sync`: the cards of merges held back (a
    /// repository setting, the repository's promises, a forge error) with "Run the check",
    /// "Merge anyway" and "Try again" (#3032). Listed only ([`Capability::LISTED_ONLY`]).
    MergeBlocks,
    /// A capability of a newer desktop this build does not know.
    #[serde(other)]
    Unknown,
}

impl Capability {
    /// The capabilities this build's desktop offers, with the version each arrived in. A desktop
    /// before the capabilities were sent had exactly those of its version ([`implied`]).
    pub const ALL: [(Self, u8); 11] = [
        (Self::ItemActions, 2),
        (Self::Orchestrator, 3),
        (Self::Push, 3),
        (Self::Relay, 3),
        (Self::Snoozed, 3),
        (Self::Status, 3),
        (Self::Releases, 3),
        (Self::History, 3),
        (Self::Feedback, 3),
        (Self::Memory, 3),
        (Self::MergeBlocks, 3),
    ];

    /// The capabilities that came with or after the compatibility window: a desktop that lists
    /// none never has them, whatever its version ([`implied`]).
    pub const LISTED_ONLY: [Self; 9] = [
        Self::Push,
        Self::Relay,
        Self::Snoozed,
        Self::Status,
        Self::Releases,
        Self::History,
        Self::Feedback,
        Self::Memory,
        Self::MergeBlocks,
    ];

    /// The ops the capability adds.
    #[must_use]
    pub const fn ops(self) -> &'static [&'static str] {
        match self {
            Self::ItemActions => &["close", "finish", "tick", "snooze"],
            Self::Orchestrator => &["repos", "sessions", "autopilot"],
            Self::Relay => &["relay"],
            Self::Push => &["push"],
            Self::Snoozed => &["unsnooze"],
            Self::Status => &["status"],
            Self::Releases => &["releases", "overview"],
            Self::History => &["item"],
            Self::Feedback => &["feedback"],
            Self::Memory => &["remember"],
            Self::MergeBlocks => &["merge_block"],
            Self::Unknown => &[],
        }
    }
}

/// What a desktop of protocol `version` offers that did not list its capabilities yet.
#[must_use]
pub fn implied(version: u8) -> Vec<Capability> {
    Capability::ALL
        .iter()
        .filter(|(cap, since)| *since <= version && !Capability::LISTED_ONLY.contains(cap))
        .map(|(cap, _)| *cap)
        .collect()
}

/// The reply data of `sync` (#1873): the version of the list and the list itself unless the
/// phone has it, since #1895 the version of the orchestrator part, since the compatibility
/// window the desktop's [`Protocol`] range and its capabilities, since #2115 the version of
/// the status and since #2060 those of the releases and the overview. Every field but `version` may
/// be missing from an older desktop; unknown fields of a newer one are ignored.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncReply {
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<serde_json::Value>,
    /// Left out in direct mode, where the phone shows no orchestrator.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orchestrator: Option<String>,
    /// The questions hidden by "Later", each with its `until` (unix seconds) next to the fields
    /// of a list item (#2118); left out when none is. Sent with every reply, never withheld by
    /// `since`, so the phone's section follows the desktop's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed: Option<serde_json::Value>,
    /// The "Remember?" cards (#2236), as `remember` replies them; left out when none waits.
    /// Sent with every reply like [`Self::snoozed`]. Missing from a desktop without the `memory`
    /// capability.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<serde_json::Value>,
    /// The cards of merges held back that wait for a person (#3032), as `merge_block` replies
    /// them; left out when none waits. Sent with every reply like [`Self::memory`]. Missing from
    /// a desktop without the `merge_blocks` capability.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge_blocks: Option<serde_json::Value>,
    /// The version of what `status` shows (#2115): ask it again when it changed. Missing from a
    /// desktop without the `status` capability.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// The version of what `releases` shows (#2060): ask it again when it changed. Missing from a
    /// desktop without the `releases` capability, and in direct mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub releases: Option<String>,
    /// The version of what `overview` shows (#2060), like [`Self::releases`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overview: Option<String>,
    /// The desktop's range; missing from a desktop before the compatibility window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<Protocol>,
    /// The desktop's capabilities; missing from a desktop before the compatibility window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caps: Option<Vec<Capability>>,
}

impl SyncReply {
    /// The capabilities to go by: the listed ones, or those the version `spoken` with the desktop
    /// implies when it lists none.
    #[must_use]
    pub fn capabilities(&self, spoken: u8) -> Vec<Capability> {
        self.caps.as_ref().map_or_else(
            || implied(spoken),
            |caps| {
                caps.iter()
                    .copied()
                    .filter(|cap| *cap != Capability::Unknown)
                    .collect()
            },
        )
    }

    /// Whether the desktop speaks a newer version than this build: the phone then says that a
    /// newer version of the app is available, and keeps working.
    #[must_use]
    pub fn newer_peer(&self) -> bool {
        self.protocol.is_some_and(|p| p.version > VERSION)
    }
}

/// Fills in what a desktop before the compatibility window leaves out of `sync`'s reply: its
/// range (it spoke only `spoken`) and the capabilities that version implies. A reply that is no
/// object stays as it is.
pub fn complete_sync(reply: &mut serde_json::Value, spoken: u8) {
    let Some(object) = reply.as_object_mut() else {
        return;
    };
    if !object
        .get("protocol")
        .is_some_and(serde_json::Value::is_object)
    {
        object.insert(
            "protocol".into(),
            serde_json::json!({ "version": spoken, "min": spoken }),
        );
    }
    if !object.get("caps").is_some_and(serde_json::Value::is_array) {
        let caps = serde_json::to_value(implied(spoken)).unwrap_or_default();
        object.insert("caps".into(), caps);
    }
}

#[cfg(test)]
mod tests;
