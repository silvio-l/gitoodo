//! The worker machine's store for carried credentials: the system store (macOS keychain,
//! Windows Credential Manager, Secret Service) under the service [`SERVICE`], one item per
//! source computer and credential. Where the system store cannot be written (a locked keychain
//! in an ssh session, Linux without Secret Service) a file readable only by the user takes it,
//! in a folder of its own beside the transferred Claude Code sign-in (`carried-sign-in`), as for
//! that sign-in. The carried tree never holds a value; [`Index`] keeps ids and stamps only.

use super::{HeldCredential, stamp};
use crate::agent::login_transfer::Secret;
use crate::secrets::{KeyringStore, SecretStore, Token};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Keychain service of carried credentials.
pub const SERVICE: &str = "gitoodo-carried";

/// Folder of the fallback files below the state folder.
pub const FILE_DIR: &str = "carried-sign-in";

/// Where a credential went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    System,
    File,
}

impl Kept {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::File => "file",
        }
    }
}

/// The credentials of one source computer on this machine.
pub struct Vault {
    source: String,
    system: Box<dyn SecretStore>,
    file: PathBuf,
}

impl std::fmt::Debug for Vault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vault")
            .field("source", &self.source)
            .finish_non_exhaustive()
    }
}

impl Vault {
    /// The vault of `source` (a [`super::source_dir_name`]) with the system store and the
    /// fallback file in `state_dir`.
    #[must_use]
    pub fn new(source: &str, state_dir: &Path) -> Self {
        Self::with_store(
            source,
            state_dir,
            Box::new(KeyringStore::with_service(SERVICE)),
        )
    }

    /// The vault with another system store (tests).
    #[must_use]
    pub fn with_store(source: &str, state_dir: &Path, system: Box<dyn SecretStore>) -> Self {
        Self {
            source: source.to_owned(),
            system,
            file: state_dir.join(FILE_DIR).join(format!("{source}.json")),
        }
    }

    fn account(&self, id: &str) -> String {
        format!("{}/{id}", self.source)
    }

    fn read_file(&self) -> BTreeMap<String, String> {
        std::fs::read_to_string(&self.file)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn write_file(&self, values: &BTreeMap<String, String>) -> Result<(), String> {
        if values.is_empty() {
            let _ = std::fs::remove_file(&self.file);
            return Ok(());
        }
        let text = zeroize::Zeroizing::new(serde_json::to_string(values).unwrap_or_default());
        let dir = self
            .file
            .parent()
            .ok_or("no folder for carried credentials")?;
        crate::agent::claude_store::write_private_file(dir, &self.file, text.as_bytes())
    }

    /// Stores `value` under `id`: the system store first, else the user-only file.
    ///
    /// # Errors
    /// Neither could be written; the text names no value.
    pub fn put(&self, id: &str, value: &Secret) -> Result<Kept, String> {
        let token = Token::new(value.expose());
        if self.system.set(&self.account(id), &token).is_ok() {
            let mut file = self.read_file();
            if file.remove(id).is_some() {
                self.write_file(&file)?;
            }
            return Ok(Kept::System);
        }
        let mut file = self.read_file();
        file.insert(id.to_owned(), value.expose().to_owned());
        self.write_file(&file)
            .map_err(|_| "cannot keep the carried credential on this machine".to_owned())?;
        Ok(Kept::File)
    }

    /// The value of `id`, registered with the log redaction; `None` when it is not held.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<Secret> {
        if let Ok(Some(token)) = self.system.get(&self.account(id)) {
            return Some(Secret::new(token.expose()));
        }
        self.read_file().get(id).map(|v| Secret::new(v.as_str()))
    }

    /// Removes the fallback file of this source, whatever it still holds.
    pub fn forget_file(&self) {
        let _ = std::fs::remove_file(&self.file);
    }

    /// Removes `id` from both stores.
    pub fn remove(&self, id: &str) {
        let _ = self.system.delete(&self.account(id));
        let mut file = self.read_file();
        if file.remove(id).is_some() {
            let _ = self.write_file(&file);
        }
    }
}

/// The ids and stamps of the credentials held for one source (`credentials.json` in its
/// carried folder): what the main host compares, never a value.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Index {
    pub held: Vec<HeldCredential>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store: Option<String>,
}

impl Index {
    #[must_use]
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// Saves the index.
    ///
    /// # Errors
    /// The file could not be written.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
    }

    /// Takes `grants` into `vault`, drops `revoke` (and with `all` everything else), and records
    /// the stamps.
    ///
    /// # Errors
    /// A grant could not be stored; the text names no value.
    pub fn apply(
        &mut self,
        vault: &Vault,
        grants: &[super::CredentialGrant],
        revoke: &[String],
        all: bool,
    ) -> Result<(), String> {
        let dropped: Vec<String> = self
            .held
            .iter()
            .filter(|h| all || revoke.contains(&h.id))
            .map(|h| h.id.clone())
            .collect();
        for id in &dropped {
            vault.remove(id);
        }
        self.held.retain(|h| !dropped.contains(&h.id));
        for grant in grants {
            if grant.stamp != stamp(grant.secret.expose()) {
                return Err(format!("the credential {} arrived damaged", grant.id));
            }
            let kept = vault.put(&grant.id, &grant.secret)?;
            self.store = Some(kept.as_str().to_owned());
            self.held.retain(|h| h.id != grant.id);
            self.held.push(HeldCredential {
                id: grant.id.clone(),
                stamp: grant.stamp.clone(),
            });
        }
        self.held.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::carry::CredentialGrant;
    use crate::secrets::{MemoryStore, SecretError};

    struct Refusing;
    impl SecretStore for Refusing {
        fn get(&self, _: &str) -> Result<Option<Token>, SecretError> {
            Ok(None)
        }
        fn set(&self, _: &str, _: &Token) -> Result<(), SecretError> {
            Err(SecretError::Keychain("locked".into()))
        }
        fn delete(&self, _: &str) -> Result<(), SecretError> {
            Ok(())
        }
    }

    fn grant(id: &str, value: &str) -> CredentialGrant {
        CredentialGrant {
            id: id.into(),
            stamp: stamp(value),
            secret: Secret::new(value),
        }
    }

    #[test]
    fn credentials_go_to_the_system_store_and_are_revoked() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::with_store("src", dir.path(), Box::new(MemoryStore::new()));
        let mut index = Index::default();
        index
            .apply(
                &vault,
                &[
                    grant("A_TOKEN", "value-one-1"),
                    grant("B_TOKEN", "value-two-2"),
                ],
                &[],
                false,
            )
            .unwrap();
        assert_eq!(index.store.as_deref(), Some("system"));
        assert_eq!(vault.get("A_TOKEN").unwrap().expose(), "value-one-1");
        assert!(!dir.path().join(FILE_DIR).exists());
        index
            .apply(&vault, &[], &["A_TOKEN".into()], false)
            .unwrap();
        assert!(vault.get("A_TOKEN").is_none());
        assert_eq!(index.held.len(), 1);
        index.apply(&vault, &[], &[], true).unwrap();
        assert!(vault.get("B_TOKEN").is_none() && index.held.is_empty());
        let json = serde_json::to_string(&index).unwrap();
        assert!(!json.contains("value-"));
    }

    #[test]
    fn a_locked_system_store_falls_back_to_a_user_only_file() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::with_store("src", dir.path(), Box::new(Refusing));
        let mut index = Index::default();
        index
            .apply(&vault, &[grant("A_TOKEN", "value-one-1")], &[], false)
            .unwrap();
        assert_eq!(index.store.as_deref(), Some("file"));
        assert_eq!(vault.get("A_TOKEN").unwrap().expose(), "value-one-1");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let file = dir.path().join(FILE_DIR).join("src.json");
            assert_eq!(
                std::fs::metadata(&file).unwrap().permissions().mode() & 0o077,
                0
            );
        }
        #[cfg(windows)]
        {
            let file = dir.path().join(FILE_DIR).join("src.json");
            assert!(gitoodo_pipe_security::admits_only_current_user(&file).unwrap());
        }
        index.apply(&vault, &[], &[], true).unwrap();
        assert!(!dir.path().join(FILE_DIR).join("src.json").exists());
        let bad = CredentialGrant {
            id: "X".into(),
            stamp: "000000000000".into(),
            secret: Secret::new("value-x-123"),
        };
        let err = index.apply(&vault, &[bad], &[], false).unwrap_err();
        assert!(!err.contains("value-x"));
    }
}
