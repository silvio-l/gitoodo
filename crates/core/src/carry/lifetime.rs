//! How long a worker machine keeps what a source computer carried there (#1416).
//!
//! A machine removed from the source's list, or switched off there, while it was unreachable
//! never got the order to drop what it holds. The source keeps that order and delivers it on
//! the next contact ([`super::revoke`]); this side does not rely on it: every contact of the
//! source is noted ([`Root::note_contact`]), and a source that has not been in touch for
//! [`EXPIRY_DAYS`] loses everything it carried here, the credentials included ([`expire`]). A
//! source that is still in use simply carries it again on its next poll.

use super::overlay::{DIR, Root};
use super::vault::{FILE_DIR, Vault};
use std::path::Path;
use std::time::{Duration, SystemTime};

/// Days without contact after which a worker machine drops a source's carried setup by itself
/// (`docs/orchestrator/satellites.md`).
pub const EXPIRY_DAYS: u64 = 7;

/// [`EXPIRY_DAYS`] in seconds.
pub const EXPIRY_SECS: i64 = 7 * 24 * 60 * 60;

/// The file in a source's carried folder that holds its last contact (seconds since the epoch).
pub const CONTACT_FILE: &str = "contact";

/// A contact is written at most this often: every poll of the source is a contact, and the
/// expiry is counted in days.
pub const CONTACT_REFRESH_SECS: i64 = 60 * 60;

/// How often the service looks for expired setups.
pub const CHECK_EVERY: Duration = Duration::from_secs(60 * 60);

/// Seconds since the epoch.
#[must_use]
pub fn now_secs() -> i64 {
    secs_of(SystemTime::now())
}

fn secs_of(at: SystemTime) -> i64 {
    at.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

impl Root {
    fn contact_path(&self) -> std::path::PathBuf {
        self.dir.join(CONTACT_FILE)
    }

    /// Notes that the source was in touch at `now`. Nothing when it holds nothing here (the
    /// folder is not created for it); written at most every [`CONTACT_REFRESH_SECS`].
    pub fn note_contact(&self, now: i64) {
        if !self.dir.is_dir() {
            return;
        }
        let last = std::fs::read_to_string(self.contact_path())
            .ok()
            .and_then(|t| t.trim().parse::<i64>().ok());
        if last.is_some_and(|l| (0..CONTACT_REFRESH_SECS).contains(&(now - l))) {
            return;
        }
        if let Err(err) = std::fs::write(self.contact_path(), now.to_string()) {
            tracing::debug!(event = "carry.contact_failed", error = %err, "the contact of the source was not noted");
        }
    }

    /// The source's last contact: the noted one, else (a setup kept before contacts were noted)
    /// the newest change in its folder; `None` when neither can be read.
    #[must_use]
    pub fn last_contact(&self) -> Option<i64> {
        if let Some(at) = std::fs::read_to_string(self.contact_path())
            .ok()
            .and_then(|t| t.trim().parse::<i64>().ok())
        {
            return Some(at);
        }
        ["", "applied.json", "credentials.json", "plan.json"]
            .iter()
            .filter_map(|name| {
                let path = if name.is_empty() {
                    self.dir.clone()
                } else {
                    self.dir.join(name)
                };
                std::fs::metadata(path).ok()?.modified().ok()
            })
            .map(secs_of)
            .max()
    }
}

/// Drops the carried setup of every source in `state_dir` that has not been in touch for
/// `max_age` seconds at `now`, its credentials (through `vault`, by folder name) included, and
/// the fallback credential file of any source whose folder is gone. A source whose last contact
/// cannot be read starts its count now. Returns the folder names dropped.
pub fn expire(
    state_dir: &Path,
    now: i64,
    max_age: i64,
    vault: &dyn Fn(&str) -> Vault,
) -> Vec<String> {
    let mut dropped = Vec::new();
    let carried = state_dir.join(DIR);
    for entry in std::fs::read_dir(&carried).into_iter().flatten().flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !entry.path().is_dir() {
            continue;
        }
        let root = Root::new(state_dir, &name);
        let due = match root.last_contact() {
            Some(at) => now.saturating_sub(at) >= max_age,
            None if max_age <= 0 => true,
            None => {
                root.note_contact(now);
                false
            }
        };
        if due {
            root.drop_all(&vault(&name));
            dropped.push(name);
        }
    }
    // Credentials kept in the fallback file of a source whose folder is gone (removed by hand,
    // or a drop that ended halfway).
    for entry in std::fs::read_dir(state_dir.join(FILE_DIR))
        .into_iter()
        .flatten()
        .flatten()
    {
        let path = entry.path();
        let Some(name) = path
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_suffix(".json"))
        else {
            continue;
        };
        if !carried.join(name).is_dir() && std::fs::remove_file(&path).is_ok() {
            dropped.push(name.to_owned());
        }
    }
    dropped.sort();
    dropped.dedup();
    dropped
}

/// Drops everything carried to this machine, from every source, credentials included (`gitoodo
/// satellite --drop-carried`). Returns the folder names dropped.
pub fn drop_everything(state_dir: &Path, vault: &dyn Fn(&str) -> Vault) -> Vec<String> {
    expire(state_dir, i64::MAX, 0, vault)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::login_transfer::Secret;
    use crate::carry::{CredentialGrant, stamp};
    use crate::secrets::{MemoryStore, SecretError, SecretStore, Token};
    use std::sync::Arc;

    /// One system store shared by every vault of a test, so a drop can be checked afterwards.
    #[derive(Clone, Default)]
    struct Shared(Arc<MemoryStore>);

    impl SecretStore for Shared {
        fn get(&self, account: &str) -> Result<Option<Token>, SecretError> {
            self.0.get(account)
        }
        fn set(&self, account: &str, token: &Token) -> Result<(), SecretError> {
            self.0.set(account, token)
        }
        fn delete(&self, account: &str) -> Result<(), SecretError> {
            self.0.delete(account)
        }
    }

    fn grant(id: &str, value: &str) -> CredentialGrant {
        CredentialGrant {
            id: id.into(),
            stamp: stamp(value),
            secret: Secret::new(value),
        }
    }

    fn carry_to(state: &Path, store: &Shared, source: &str, value: &str) -> Root {
        let root = Root::new(state, source);
        let vault = Vault::with_store(source, state, Box::new(store.clone()));
        root.credentials(&vault, &[grant("FORGE_TOKEN", value)], &[])
            .unwrap();
        std::fs::create_dir_all(root.home()).unwrap();
        std::fs::write(root.home().join("hook.sh"), "echo hi").unwrap();
        root
    }

    #[test]
    fn a_source_out_of_touch_for_the_expiry_loses_everything_it_carried() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let store = Shared::default();
        let vault = |name: &str| Vault::with_store(name, state, Box::new(store.clone()));
        let now = 1_800_000_000;
        let gone = carry_to(state, &store, "studio-1", "secret-of-studio");
        let kept = carry_to(state, &store, "laptop-2", "secret-of-laptop");
        std::fs::write(gone.dir.join(CONTACT_FILE), (now - EXPIRY_SECS).to_string()).unwrap();
        kept.note_contact(now - EXPIRY_SECS + 60);

        assert_eq!(expire(state, now, EXPIRY_SECS, &vault), vec!["studio-1"]);
        assert!(!gone.dir.exists(), "the carried tree is gone");
        assert!(
            vault("studio-1").get("FORGE_TOKEN").is_none(),
            "the credential is gone"
        );
        assert!(kept.dir.join("home/hook.sh").exists());
        assert_eq!(
            vault("laptop-2").get("FORGE_TOKEN").unwrap().expose(),
            "secret-of-laptop"
        );

        // The source that stayed in touch is dropped too once its time is up.
        assert_eq!(
            expire(state, now + 120, EXPIRY_SECS, &vault),
            vec!["laptop-2"]
        );
        assert!(vault("laptop-2").get("FORGE_TOKEN").is_none());
    }

    #[test]
    fn contacts_are_noted_only_for_a_held_setup_and_not_on_every_poll() {
        let dir = tempfile::tempdir().unwrap();
        let root = Root::new(dir.path(), "studio-1");
        root.note_contact(1000);
        assert!(!root.dir.exists(), "nothing held: no folder is made for it");
        std::fs::create_dir_all(&root.dir).unwrap();
        root.note_contact(1000);
        assert_eq!(root.last_contact(), Some(1000));
        root.note_contact(1000 + CONTACT_REFRESH_SECS - 1);
        assert_eq!(root.last_contact(), Some(1000), "not rewritten every poll");
        root.note_contact(1000 + CONTACT_REFRESH_SECS);
        assert_eq!(root.last_contact(), Some(1000 + CONTACT_REFRESH_SECS));
    }

    #[test]
    fn a_setup_without_a_noted_contact_counts_from_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let store = Shared::default();
        let vault = |name: &str| Vault::with_store(name, dir.path(), Box::new(store.clone()));
        let root = carry_to(dir.path(), &store, "old-build", "secret-old");
        let changed = root.last_contact().expect("the folder's time");
        assert!((changed - now_secs()).abs() < 600);
        assert!(expire(dir.path(), changed + 60, EXPIRY_SECS, &vault).is_empty());
        assert_eq!(
            expire(dir.path(), changed + EXPIRY_SECS, EXPIRY_SECS, &vault),
            vec!["old-build"]
        );
    }

    #[test]
    fn a_left_over_credential_file_goes_and_drop_everything_clears_all() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let store = Shared::default();
        let vault = |name: &str| Vault::with_store(name, state, Box::new(store.clone()));
        std::fs::create_dir_all(state.join(FILE_DIR)).unwrap();
        let stray = state.join(FILE_DIR).join("removed-by-hand.json");
        std::fs::write(&stray, r#"{"FORGE_TOKEN":"secret-stray"}"#).unwrap();
        let root = carry_to(state, &store, "studio-1", "secret-of-studio");
        root.note_contact(now_secs());
        assert_eq!(
            expire(state, now_secs(), EXPIRY_SECS, &vault),
            vec!["removed-by-hand"]
        );
        assert!(!stray.exists());
        assert!(root.dir.exists());
        assert_eq!(drop_everything(state, &vault), vec!["studio-1"]);
        assert!(!root.dir.exists());
        assert!(vault("studio-1").get("FORGE_TOKEN").is_none());
    }
}
