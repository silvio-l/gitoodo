//! `mobile.json`: the phones paired for the phone access (`crate::mobile`, #1687) and the port the
//! access listens on. Holds names and times only; each device key lives in the system keychain
//! (`crate::mobile::key_account`). Never exported (see `transfer`), never sent. Since #1897 it also
//! holds each phone's push address (the push token its app got from the system and the relay's
//! grant for it, `crate::mobile::push`) and the relay address; only here, nowhere else.

use super::StoreError;
use super::fsutil::{MigrationStep, load_versioned, write_atomic};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const MOBILE_FILE: &str = "mobile.json";

const STEPS: &[MigrationStep] = &[];

/// One paired phone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedDevice {
    /// Random id (base64url, 16 bytes); names the keychain entry.
    pub id: String,
    /// The name the phone gave itself at pairing (browser and system), shortened.
    pub name: String,
    /// Unix seconds of the pairing.
    pub paired_at: i64,
    /// Unix seconds of the last accepted request; 0 = none yet.
    #[serde(default)]
    pub last_seen: i64,
    /// Where push messages for this phone go (#1897); `None` until its app sent a push token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<PushTarget>,
    /// The user's switch for push messages to this phone (#1897); on unless switched off.
    #[serde(default = "on", skip_serializing_if = "is_on")]
    pub push_enabled: bool,
    /// Whether a push message carries the question (repo, number, title), sealed with the device
    /// key; off = content-free ("new question"). On unless switched off.
    #[serde(default = "on", skip_serializing_if = "is_on")]
    pub push_preview: bool,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if signature"
)]
const fn is_false(value: &bool) -> bool {
    !*value
}

const fn on() -> bool {
    true
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if signature"
)]
const fn is_on(value: &bool) -> bool {
    *value
}

/// The push service a token belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PushPlatform {
    /// Apple Push Notification service (iPhone, iPad).
    Apns,
    /// Firebase Cloud Messaging (Android).
    Fcm,
}

/// APNs environment of a token: development builds of the app get sandbox tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PushEnv {
    #[default]
    Production,
    Sandbox,
}

/// A phone's push address as its app registered it at the relay (`docs/mobile.md`, "Push").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushTarget {
    pub platform: PushPlatform,
    #[serde(default)]
    pub env: PushEnv,
    /// The system's push token for the phone's app.
    pub token: String,
    /// The relay's grant for exactly this token (HMAC of the relay); the relay sends only with it.
    pub grant: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct MobileRegistry {
    /// The port the access listened on last; kept so a phone's saved address stays valid.
    pub port: Option<u16>,
    /// The user's switch for access on the go (#2127): off = local network only. On by default;
    /// the access goes through the relay only while a phone is paired or a pairing is open.
    #[serde(skip_serializing_if = "is_false")]
    pub remote_off: bool,
    /// The remote relay the settings name (#2127); `None` = `crate::mobile::DEFAULT_REMOTE_RELAY`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_relay: Option<String>,
    /// The relay origin the desktop registers at right now; `None` = no remote access.
    pub relay_origin: Option<String>,
    pub cid: Option<String>,
    pub grants: std::collections::BTreeMap<String, StoredGrant>,
    pub replays: std::collections::BTreeMap<String, std::collections::BTreeMap<String, i64>>,
    pub devices: Vec<PairedDevice>,
    /// Address of the push relay (#1897); `None` = the GbR's relay
    /// (`crate::mobile::push::DEFAULT_RELAY`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub push_relay: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredGrant {
    pub grant: gitoodo_mobile_protocol::relay::Grant,
    pub verifier: String,
}

/// Loads the registry; a missing or corrupt file yields an empty one.
///
/// # Errors
/// I/O failure or a file from a newer app version.
pub fn load_mobile(dir: &Path) -> Result<MobileRegistry, StoreError> {
    let (registry, _recovered): (MobileRegistry, bool) =
        load_versioned(&dir.join(MOBILE_FILE), STEPS)?;
    Ok(registry)
}

/// # Errors
/// Encoding or I/O failure.
pub fn save_mobile(dir: &Path, registry: &MobileRegistry) -> Result<(), StoreError> {
    write_atomic(&dir.join(MOBILE_FILE), &serde_json::to_vec(registry)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_empty_and_roundtrips() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_mobile(dir.path()).unwrap(), MobileRegistry::default());
        let registry = MobileRegistry {
            port: Some(47_823),
            devices: vec![PairedDevice {
                id: "abc".into(),
                name: "iPhone".into(),
                paired_at: 10,
                last_seen: 0,
                push: Some(PushTarget {
                    platform: PushPlatform::Apns,
                    env: PushEnv::Sandbox,
                    token: "ab12".into(),
                    grant: "g".into(),
                }),
                push_enabled: false,
                push_preview: true,
            }],
            push_relay: Some("https://push.example".into()),
            ..Default::default()
        };
        save_mobile(dir.path(), &registry).unwrap();
        assert_eq!(load_mobile(dir.path()).unwrap(), registry);
    }

    #[test]
    fn devices_from_before_push_have_it_on_without_target() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(MOBILE_FILE),
            r#"{"port":1,"devices":[{"id":"a","name":"P","paired_at":1,"last_seen":2}]}"#,
        )
        .unwrap();
        let registry = load_mobile(dir.path()).unwrap();
        let device = &registry.devices[0];
        assert!(device.push.is_none());
        assert!(device.push_enabled && device.push_preview);
        assert!(registry.push_relay.is_none());
        // Defaults stay out of the file, so it reads as before.
        let saved = serde_json::to_string(&registry).unwrap();
        assert!(!saved.contains("push"), "{saved}");
    }
}
