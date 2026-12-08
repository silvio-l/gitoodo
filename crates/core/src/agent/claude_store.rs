//! A Claude Code credential store of Gitoodo's own on a worker machine, so a worker that is
//! already running picks up the main computer's renewed access token without a restart.
//!
//! Claude Code finds its login through `CLAUDE_SECURESTORAGE_CONFIG_DIR` (otherwise its config
//! folder): on macOS a keychain item named after that folder (`Claude Code-credentials-` and the
//! first eight hex digits of the folder's SHA-256), else `.credentials.json` in it. Before each
//! request it compares that file's modification time with the last one it saw and reads its
//! store again when it changed. A worker started with the variable pointing here
//! ([`ClaudeStore::env`]) therefore follows every token written here, while its settings, its
//! history and the machine's own login stay where they are (checked against Claude Code 2.1.328
//! with a fake API and short-lived fake tokens; `docs/orchestrator/satellites.md`).
//!
//! The store holds only the access token, when it ends and the scope `user:inference` (as Claude
//! Code assumes for a token in `CLAUDE_CODE_OAUTH_TOKEN`), never a refresh token: Claude Code never
//! renews or rewrites it and asks for no profile with it. On macOS the token goes into the keychain
//! item, written through `/usr/bin/security`, which Claude Code reads it with (so no approval
//! prompt), and the file holds `{}` only, as the signal of a change. Linux and Windows have no
//! system store Claude Code reads; there the file holds the token, readable only by the user, in
//! the service's state folder, like Claude Code's own login file there (Unix mode 0600 in a 0700
//! folder; on Windows a protected DACL with one entry for the user, no inherited SYSTEM or
//! administrator entries).

use super::login_transfer::write_private;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

/// The variable that points Claude Code at a credential store.
pub const STORE_ENV: &str = "CLAUDE_SECURESTORAGE_CONFIG_DIR";

/// Claude Code's login file in a store folder.
const FILE: &str = ".credentials.json";

/// The folder's name below the service's state folder.
const DIR: &str = "claude-sign-in";

/// A credential store folder of Gitoodo's own for Claude Code workers.
#[derive(Debug, Clone)]
pub struct ClaudeStore {
    dir: PathBuf,
    /// macOS: the keychain account and service Claude Code reads for this folder.
    keychain: Option<(String, String)>,
}

/// Claude Code's keychain service for a store folder (`dir` as given in [`STORE_ENV`]).
pub(crate) fn service_for(dir: &str) -> String {
    let digest = Sha256::digest(dir.as_bytes());
    let hex: String = digest[..4].iter().map(|b| format!("{b:02x}")).collect();
    format!("Claude Code-credentials-{hex}")
}

/// The keychain account for the user name `user`: Claude Code takes `$USER` when it is a plain
/// name. `None` for any other: the worker then gets the token in the file (Claude Code reads it
/// when the keychain has no item for the folder).
fn account_for(user: Option<&str>) -> Option<String> {
    user.filter(|u| {
        !u.is_empty()
            && u.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    })
    .map(str::to_owned)
}

/// The keychain account Claude Code reads and writes its items under on this machine: the
/// user name (`USER`, else `LOGNAME`) when it is a plain name.
#[must_use]
pub fn keychain_account() -> Option<String> {
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .ok();
    account_for(user.as_deref())
}

/// The store's content: the access token, its end (milliseconds) and the scope, as JSON.
fn payload(token: &str, expires_at: Option<i64>) -> Zeroizing<String> {
    let mut oauth = serde_json::json!({
        "accessToken": token,
        "scopes": ["user:inference"],
    });
    if let Some(end) = expires_at {
        oauth["expiresAt"] = serde_json::json!(end.saturating_mul(1000));
    }
    Zeroizing::new(serde_json::json!({ "claudeAiOauth": oauth }).to_string())
}

impl ClaudeStore {
    /// The store in `dir`. `None` when the folder cannot name a store: not absolute or not
    /// UTF-8, or on macOS not plain ASCII (Claude Code names the keychain item after the
    /// folder's normalized form).
    #[must_use]
    pub fn new(dir: PathBuf) -> Option<Self> {
        let text = dir.to_str()?;
        if !dir.is_absolute() || text.is_empty() {
            return None;
        }
        let keychain = if cfg!(target_os = "macos") {
            if !text.is_ascii() {
                return None;
            }
            // Without a default keychain (a service or test with another HOME) a write would make
            // macOS ask where to keep the item: the user-only file takes the token instead, which
            // Claude Code reads when the keychain has no item for the folder.
            keychain_account()
                .filter(|_| crate::secrets::default_keychain_reachable())
                .map(|account| (account, service_for(text)))
        } else {
            None
        };
        Some(Self { dir, keychain })
    }

    /// The store in `dir` with the token in its file on every system (tests; on macOS Claude
    /// Code reads the file when the keychain has no item for the folder).
    #[must_use]
    pub fn file_only(dir: PathBuf) -> Option<Self> {
        let mut store = Self::new(dir)?;
        store.keychain = None;
        Some(store)
    }

    /// The store in the service's state folder.
    #[must_use]
    pub fn in_state_dir() -> Option<Self> {
        Self::new(crate::paths::state_dir().ok()?.join(DIR))
    }

    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The variables a worker gets to use this store: [`STORE_ENV`]; with a keychain item also
    /// `USER`, which names the account Claude Code reads it under.
    #[must_use]
    pub fn env(&self) -> Vec<(String, String)> {
        let mut env = vec![(
            STORE_ENV.to_owned(),
            self.dir.to_string_lossy().into_owned(),
        )];
        if let Some((account, _)) = &self.keychain {
            env.push(("USER".to_owned(), account.clone()));
        }
        env
    }

    /// Puts `token` (ending at `expires_at`, seconds since the epoch) into the store; workers
    /// using it read it before their next request.
    ///
    /// # Errors
    /// The folder, the keychain item or the file could not be written; the text names no value.
    pub fn write(&self, token: &str, expires_at: Option<i64>) -> Result<(), String> {
        create_private_dir(&self.dir)?;
        let content = payload(token, expires_at);
        match &self.keychain {
            Some((account, service)) => {
                keychain_set(account, service, &content)?;
                // After the item: the changed file makes running workers read the item again.
                write_private(&self.dir.join(FILE), b"{}")
            }
            None => write_private(&self.dir.join(FILE), content.as_bytes()),
        }
    }

    /// Empties the store: workers using it are signed out at their next request.
    pub fn clear(&self) {
        if let Some((account, service)) = &self.keychain {
            keychain_delete(account, service);
        }
        let _ = std::fs::remove_file(self.dir.join(FILE));
    }

    /// Whether the store holds a sign-in (its file exists).
    #[must_use]
    pub fn is_set(&self) -> bool {
        self.dir.join(FILE).is_file()
    }
}

/// Writes `bytes` to `file` in `dir`, both readable only by the user (folder 0700, file 0600 on
/// Unix; on Windows a protected DACL that only the user passes), through a staged file. For the carried
/// credentials' fallback file (`carry::vault`), as for this store's file.
///
/// # Errors
/// The folder or the file could not be written; the text names no value.
pub fn write_private_file(dir: &Path, file: &Path, bytes: &[u8]) -> Result<(), String> {
    create_private_dir(dir)?;
    write_private(file, bytes)
}

fn create_private_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|_| "cannot create the sign-in folder".to_owned())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|_| "cannot protect the sign-in folder".to_owned())?;
    }
    #[cfg(windows)]
    gitoodo_pipe_security::protect_private_path(dir, true)
        .map_err(|_| "cannot protect the sign-in folder".to_owned())?;
    Ok(())
}

/// `/usr/bin/security`, the program Claude Code reads its keychain items with.
#[cfg(target_os = "macos")]
const SECURITY: &str = "/usr/bin/security";

/// Writes the keychain item through `security -i` (commands on stdin, so the value never shows
/// in a process list), the same way Claude Code writes its own.
#[cfg(target_os = "macos")]
pub(crate) fn keychain_set(account: &str, service: &str, content: &str) -> Result<(), String> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    if !crate::secrets::default_keychain_reachable() {
        return Err("no default keychain for this process".to_owned());
    }
    let hex: Zeroizing<String> = Zeroizing::new(
        content
            .as_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    );
    let line = Zeroizing::new(format!(
        "add-generic-password -U -a \"{account}\" -s \"{service}\" -X \"{}\"\n",
        hex.as_str()
    ));
    let mut child = Command::new(SECURITY)
        .arg("-i")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "cannot reach the keychain".to_owned())?;
    let written = child
        .stdin
        .take()
        .is_some_and(|mut stdin| stdin.write_all(line.as_bytes()).is_ok());
    let ok = child.wait().is_ok_and(|s| s.success());
    if written && ok {
        Ok(())
    } else {
        Err("the keychain did not take the sign-in".to_owned())
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn keychain_delete(account: &str, service: &str) {
    let _ = std::process::Command::new(SECURITY)
        .args(["delete-generic-password", "-a", account, "-s", service])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn keychain_set(_: &str, _: &str, _: &str) -> Result<(), String> {
    Err("no keychain on this system".to_owned())
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn keychain_delete(_: &str, _: &str) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keychain_item_is_named_after_the_folder_as_claude_code_does() {
        // sha256("/tmp/cc-probe/rotate/cfg") starts with 6aece31d (checked against Claude Code).
        assert_eq!(
            service_for("/tmp/cc-probe/rotate/cfg"),
            "Claude Code-credentials-6aece31d"
        );
        assert_eq!(account_for(Some("someone")), Some("someone".to_owned()));
        assert_eq!(account_for(Some("a b")), None);
        assert_eq!(account_for(Some("")), None);
        assert_eq!(account_for(None), None);
    }

    #[test]
    fn the_store_holds_the_access_token_and_its_end_only() {
        let text = payload("sk-ant-oat01-FAKE", Some(1_800_000_000));
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let oauth = &value["claudeAiOauth"];
        assert_eq!(oauth["accessToken"], "sk-ant-oat01-FAKE");
        assert_eq!(oauth["expiresAt"], 1_800_000_000_000_i64);
        assert_eq!(oauth["scopes"], serde_json::json!(["user:inference"]));
        let keys: Vec<_> = oauth.as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys.len(), 3, "no refresh token, no account data: {keys:?}");
        assert!(!text.contains("refresh"));
    }

    /// For a manual check against the installed Claude Code: writes (or with
    /// `GITOODO_PROBE_CLEAR` clears) the store in `GITOODO_PROBE_STORE` with the fake token in
    /// `GITOODO_PROBE_TOKEN`, ending in an hour.
    #[test]
    #[ignore = "manual probe; writes a keychain item on macOS"]
    fn probe_store() {
        let dir = std::env::var("GITOODO_PROBE_STORE").unwrap();
        let store = ClaudeStore::new(PathBuf::from(dir)).unwrap();
        if std::env::var_os("GITOODO_PROBE_CLEAR").is_some() {
            store.clear();
            return;
        }
        let token = std::env::var("GITOODO_PROBE_TOKEN").unwrap();
        assert!(token.contains("FAKE"), "fake tokens only");
        let end = time::OffsetDateTime::now_utc().unix_timestamp() + 3600;
        store.write(&token, Some(end)).unwrap();
    }

    /// Every system gets a store: the keychain item on macOS, the user-only file elsewhere, so
    /// running workers follow each renewed token on Linux and Windows too.
    #[test]
    fn every_system_gets_a_store_and_only_macos_a_keychain_item() {
        let tmp = tempfile::tempdir().unwrap();
        let store = ClaudeStore::new(tmp.path().join(DIR)).unwrap();
        if !cfg!(target_os = "macos") {
            assert!(store.keychain.is_none());
            assert_eq!(store.env().len(), 1);
        }
    }

    #[test]
    fn a_store_needs_an_absolute_folder() {
        assert!(ClaudeStore::new(PathBuf::from("relative/dir")).is_none());
        assert!(ClaudeStore::new(PathBuf::new()).is_none());
    }

    /// Without a keychain the file holds the token (user-only), each write replaces it, and
    /// `clear` removes it; the worker gets only the folder.
    #[test]
    fn a_renewed_token_replaces_the_file_and_clear_removes_it() {
        let tmp = tempfile::tempdir().unwrap();
        let store = ClaudeStore::file_only(tmp.path().join(DIR)).unwrap();
        store.write("sk-ant-oat01-FAKE-A", Some(100)).unwrap();
        store.write("sk-ant-oat01-FAKE-B", Some(200)).unwrap();
        let text = std::fs::read_to_string(store.dir().join(FILE)).unwrap();
        assert!(text.contains("FAKE-B") && !text.contains("FAKE-A"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(store.dir().join(FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        #[cfg(windows)]
        for path in [store.dir().to_path_buf(), store.dir().join(FILE)] {
            assert!(gitoodo_pipe_security::admits_only_current_user(&path).unwrap());
        }
        let env = store.env();
        assert_eq!(env.len(), 1);
        assert_eq!(env[0].0, STORE_ENV);
        assert!(!env[0].1.contains("FAKE"));
        assert!(store.is_set());
        store.clear();
        assert!(!store.is_set());
    }
}
