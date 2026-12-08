//! The keychain service this build keeps its secrets under (#1192).
//!
//! Release and store builds use the production service [`DEFAULT_SERVICE`]. The test access build
//! (`--features test-access`) uses [`TEST_ACCESS_SERVICE`], so saving, testing or clearing a
//! secret there (chat webhook, remote machine password) never overwrites or deletes the entry of
//! a Gitoodo installation on the same machine and account. Every keychain store of the app comes
//! from [`store`]; nothing else here constructs a `KeyringStore`.

use gitoodo_core::secrets::{DEFAULT_SERVICE, KeyringStore};

/// Keychain service of the test access build; never the production one.
pub const TEST_ACCESS_SERVICE: &str = "gitoodo.testaccess";

/// The keychain service of this build.
#[must_use]
pub const fn service() -> &'static str {
    if cfg!(feature = "test-access") {
        TEST_ACCESS_SERVICE
    } else {
        DEFAULT_SERVICE
    }
}

/// The keychain store of this build, under [`service`].
#[must_use]
pub fn store() -> KeyringStore {
    KeyringStore::with_service(service())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_access_build_keeps_its_own_service() {
        assert_ne!(TEST_ACCESS_SERVICE, DEFAULT_SERVICE);
        if cfg!(feature = "test-access") {
            assert_eq!(store().service(), TEST_ACCESS_SERVICE);
        } else {
            // Release builds keep the entries existing installations already have.
            assert_eq!(store().service(), DEFAULT_SERVICE);
        }
    }

    /// No module builds a keychain store of its own: a `KeyringStore::new()` elsewhere would write
    /// to the production service in the test access build too.
    #[test]
    fn only_this_module_constructs_a_keyring_store() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut offenders = Vec::new();
        for entry in std::fs::read_dir(&dir).expect("src dir") {
            let path = entry.expect("entry").path();
            if path.extension().is_none_or(|e| e != "rs") || path.ends_with("keychain.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("source");
            if text.contains("KeyringStore::new(") || text.contains("KeyringStore::with_service(") {
                offenders.push(path.display().to_string());
            }
        }
        assert!(
            offenders.is_empty(),
            "use crate::keychain::store(): {offenders:?}"
        );
    }
}
