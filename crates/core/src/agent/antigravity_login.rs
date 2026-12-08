//! Antigravity's sign-in on this machine and on worker machines (#1259 for Antigravity).
//!
//! Antigravity (`agy`) keeps its Google sign-in in the system keyring, item service `gemini`,
//! account `antigravity`, written by the keyring library it is built with:
//!
//! - macOS: a generic password in the login keychain, written and read through
//!   `/usr/bin/security`, its value `go-keyring-base64:` and the Base64 of the JSON. Gitoodo
//!   reads and writes it through the same program, so the item's access list lets both in
//!   without asking the person.
//! - Windows: a generic credential in the Credential Manager, target `gemini:antigravity`, the
//!   JSON as its bytes.
//! - Linux: a Secret Service item with the attributes `service` and `username`, the JSON as text.
//!
//! The JSON holds the OAuth token (`token`: access token, refresh token, type and end), the
//! sign-in method (`auth_method`) and the account's address (`id_token_email`).
//!
//! What a worker machine gets ([`worker_login`]) follows Gemini CLI's rule of #1408: the token
//! with its refresh token and the method, never the address. Google's refresh tokens are not
//! used up by a renewal, so Antigravity on the worker machine renews its access token itself and
//! writes it back into its own item there; the main computer sends a new grant only for another
//! sign-in (another refresh token, [`super::login_transfer::Grant::stamp`]). The address only
//! goes into the account fingerprint ([`super::login::antigravity_account`]), so a machine
//! follows this computer's account (#1274).
//!
//! Where no keyring answers (a Windows service in session 0 that OpenSSH started with a key has
//! no Credential Manager, a Linux machine without Secret Service, a locked macOS keychain over
//! ssh), Antigravity keeps the same JSON in a file instead: [`TOKEN_FILE`] in its folder, which
//! it reads when the keyring fails and always in an ssh session (#2251). Gitoodo then writes the
//! grant into that file, readable only by the user, the person's own file kept beside it as
//! [`TOKEN_BACKUP`].
//!
//! On the worker machine the grant is written into Antigravity's own item ([`apply`]), the
//! person's own item kept beside it under the account [`BACKUP_ACCOUNT`] (still in the keyring),
//! or into its token file where no keyring answers, and the stamp in the marker file [`MARKER`]
//! in Antigravity's folder. On revoke ([`remove`]) the person's own item or file comes back. A
//! value never leaves this module except as a [`Secret`], into the keyring or into Antigravity's
//! own token file.

use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

use super::AgentKind;
use super::login_transfer::{Grant, Secret, Unavailable, stamp};

/// The keyring service of Antigravity's sign-in.
pub const SERVICE: &str = "gemini";
/// The keyring account of Antigravity's sign-in.
pub const ACCOUNT: &str = "antigravity";
/// The keyring account the person's own sign-in is kept under while a transferred one is in use.
pub const BACKUP_ACCOUNT: &str = "antigravity.before-gitoodo";
/// The marker of a transferred sign-in in Antigravity's folder: its stamp.
pub const MARKER: &str = "credentials.gitoodo";
/// Antigravity's own sign-in file in its folder, which it uses where no keyring answers: the
/// same JSON as the keyring item.
pub const TOKEN_FILE: &str = "antigravity-oauth-token";
/// The person's own [`TOKEN_FILE`] while a transferred one is in use.
pub const TOKEN_BACKUP: &str = "antigravity-oauth-token.before-gitoodo";

/// The prefix the keyring library puts before the Base64 of a value on macOS.
const BASE64_PREFIX: &str = "go-keyring-base64:";

/// Largest sign-in read from the keyring.
const MAX_VALUE: usize = 64 * 1024;

/// Antigravity's folder (`~/.gemini/antigravity-cli`), where the marker lies.
#[must_use]
pub fn home() -> Option<PathBuf> {
    super::detect::home_dir().map(|h| h.join(".gemini").join("antigravity-cli"))
}

/// The keyring value of `account` here, decoded (the JSON); `None` when there is none or it
/// cannot be read without asking the person.
fn read_item(account: &str) -> Option<Zeroizing<String>> {
    let raw = store::get(account).ok()??;
    if raw.len() > MAX_VALUE {
        return None;
    }
    decode(raw.trim())
}

/// Whether the keyring answers here: it can be read (an absent item counts). `false` in a
/// Windows session without Credential Manager, without Secret Service, or with the macOS
/// keychain out of reach; Antigravity then keeps its sign-in in [`TOKEN_FILE`].
fn keyring_usable() -> bool {
    store::get(ACCOUNT).is_ok()
}

/// The JSON of Antigravity's sign-in file in `dir`, if there is one.
fn read_file(dir: &Path) -> Option<Zeroizing<String>> {
    let path = dir.join(TOKEN_FILE);
    if std::fs::metadata(&path).ok()?.len() > MAX_VALUE as u64 {
        return None;
    }
    let bytes = Zeroizing::new(std::fs::read(path).ok()?);
    let text = std::str::from_utf8(&bytes).ok()?.trim();
    (!text.is_empty()).then(|| Zeroizing::new(text.to_owned()))
}

/// Antigravity's sign-in here, as it finds it: the keyring item, else its file in `dir`.
fn read_login(dir: Option<&Path>) -> Option<Zeroizing<String>> {
    read_item(ACCOUNT).or_else(|| dir.and_then(read_file))
}

/// The JSON of a keyring value as the keyring library writes it (Base64 with its prefix on
/// macOS, plain elsewhere).
fn decode(raw: &str) -> Option<Zeroizing<String>> {
    use base64::Engine as _;
    match raw.strip_prefix(BASE64_PREFIX) {
        Some(b64) => {
            let bytes = Zeroizing::new(
                base64::engine::general_purpose::STANDARD
                    .decode(b64.trim())
                    .ok()?,
            );
            String::from_utf8(bytes.to_vec()).ok().map(Zeroizing::new)
        }
        None => Some(Zeroizing::new(raw.to_owned())),
    }
}

/// `json` as the keyring library on this system writes it.
fn encode(json: &str) -> Zeroizing<String> {
    use base64::Engine as _;
    if cfg!(target_os = "macos") {
        Zeroizing::new(format!(
            "{BASE64_PREFIX}{}",
            base64::engine::general_purpose::STANDARD.encode(json.as_bytes())
        ))
    } else {
        Zeroizing::new(json.to_owned())
    }
}

/// The sign-in a worker machine gets from this computer's (`raw`, the item's JSON), the stamp of
/// its refresh token and the account fingerprint: the token (access token, refresh token, type,
/// end) and the sign-in method, never the address. Refused without a refresh token (the worker
/// could not renew) and for a sign-in with an API key, which Gitoodo never hands on.
///
/// # Errors
/// Why there is nothing to hand on.
pub fn worker_login(raw: &str) -> Result<(Secret, String, Option<String>), Unavailable> {
    let value: serde_json::Value = serde_json::from_str(raw).map_err(|_| Unavailable::NoLogin)?;
    let method = value
        .get("auth_method")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    if method.to_ascii_lowercase().contains("api") {
        return Err(Unavailable::ApiKey);
    }
    let token = value.get("token").ok_or(Unavailable::NoLogin)?;
    let refresh = token
        .get("refresh_token")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(Unavailable::NoLogin)?;
    let mut kept = serde_json::Map::new();
    for key in [
        "access_token",
        "token_type",
        "refresh_token",
        "expiry",
        "expires_in",
    ] {
        if let Some(v) = token.get(key).filter(|v| !v.is_null()) {
            kept.insert(key.to_owned(), v.clone());
        }
    }
    let mut login = serde_json::Map::new();
    login.insert("token".to_owned(), serde_json::Value::Object(kept));
    if let Some(v) = value.get("auth_method").filter(|v| !v.is_null()) {
        login.insert("auth_method".to_owned(), v.clone());
    }
    let text = Zeroizing::new(serde_json::Value::Object(login).to_string());
    Ok((
        Secret::new(text.as_str()),
        stamp(refresh),
        account_of(&value),
    ))
}

/// The account fingerprint of a sign-in's JSON: its address, hashed.
fn account_of(value: &serde_json::Value) -> Option<String> {
    let email = value.get("id_token_email")?.as_str()?;
    super::login::antigravity_account(email)
}

/// This computer's Antigravity sign-in for worker machines.
///
/// # Errors
/// Why there is nothing to hand on.
pub fn grant() -> Result<Grant, Unavailable> {
    let raw = read_login(home().as_deref()).ok_or(Unavailable::NoLogin)?;
    let (secret, stamp, fingerprint) = worker_login(&raw)?;
    let mut grant = Grant::new(AgentKind::Antigravity, secret, fingerprint);
    grant.stamp = stamp;
    Ok(grant)
}

/// The account fingerprint of Antigravity's sign-in here; `None` when nobody is signed in.
#[must_use]
pub fn fingerprint() -> Option<String> {
    let raw = read_login(home().as_deref())?;
    let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
    account_of(&value)
}

/// Whether Antigravity keeps a sign-in here at all (its own or a transferred one), in the
/// keyring or in its file.
#[must_use]
pub fn has_item() -> bool {
    read_login(home().as_deref()).is_some()
}

/// The stamp of the transferred sign-in in Antigravity's folder `dir`, if one is there.
#[must_use]
pub fn marked_stamp(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(MARKER)).ok()?;
    let text = text.trim();
    (text.len() == 12 && text.bytes().all(|b| b.is_ascii_hexdigit())).then(|| text.to_owned())
}

/// Writes a transferred sign-in into Antigravity's own keyring item here: the person's own item
/// kept once under [`BACKUP_ACCOUNT`], the stamp in [`MARKER`] in `dir`. Where no keyring answers
/// ([`keyring_usable`]), into Antigravity's [`TOKEN_FILE`] in `dir` instead (readable only by
/// the user), the person's own file kept once as [`TOKEN_BACKUP`]. `false` when the same sign-in
/// is there already (also after Antigravity renewed its access token in the item or the file).
///
/// # Errors
/// The keyring, the file or the marker cannot be written; the text names no value.
pub fn apply(dir: &Path, grant: &Grant) -> Result<bool, String> {
    apply_in(dir, grant, keyring_usable())
}

fn apply_in(dir: &Path, grant: &Grant, keyring: bool) -> Result<bool, String> {
    let marked = marked_stamp(dir);
    let present = if keyring {
        read_item(ACCOUNT)
    } else {
        read_file(dir)
    };
    if marked.as_deref() == Some(grant.stamp.as_str()) && present.is_some() {
        return Ok(false);
    }
    std::fs::create_dir_all(dir).map_err(|_| "cannot create the Antigravity folder".to_owned())?;
    if keyring {
        if marked.is_none()
            && let Some(own) = present.as_ref()
            && read_item(BACKUP_ACCOUNT).is_none()
        {
            store::set(BACKUP_ACCOUNT, &encode(own))
                .map_err(|_| "cannot keep the own Antigravity sign-in".to_owned())?;
        }
        store::set(ACCOUNT, &encode(grant.secret.expose()))
            .map_err(|_| "the keyring did not take the Antigravity sign-in".to_owned())?;
    } else {
        let path = dir.join(TOKEN_FILE);
        let backup = dir.join(TOKEN_BACKUP);
        if marked.is_none() && path.is_file() && !backup.exists() {
            std::fs::rename(&path, &backup)
                .map_err(|_| "cannot keep the own Antigravity sign-in".to_owned())?;
        }
        super::login_transfer::write_private(&path, grant.secret.expose().as_bytes())?;
    }
    super::login_transfer::write_private(&dir.join(MARKER), grant.stamp.as_bytes())?;
    Ok(true)
}

/// Removes a transferred sign-in and puts the person's own item or file back. Leaves a sign-in
/// without the marker alone. `true` when something was removed.
///
/// # Errors
/// The keyring or the file cannot be written.
pub fn remove(dir: &Path) -> Result<bool, String> {
    if marked_stamp(dir).is_none() {
        return Ok(false);
    }
    let path = dir.join(TOKEN_FILE);
    let backup = dir.join(TOKEN_BACKUP);
    if path.exists() || backup.exists() {
        // Handed over as a file: the person's own file comes back, else none is left.
        if backup.is_file() {
            std::fs::rename(&backup, &path)
                .map_err(|_| "cannot restore the own Antigravity sign-in".to_owned())?;
        } else {
            let _ = std::fs::remove_file(&path);
        }
    } else {
        match read_item(BACKUP_ACCOUNT) {
            Some(own) => {
                store::set(ACCOUNT, &encode(&own))
                    .map_err(|_| "cannot restore the own Antigravity sign-in".to_owned())?;
                store::delete(BACKUP_ACCOUNT);
            }
            None => store::delete(ACCOUNT),
        }
    }
    let _ = std::fs::remove_file(dir.join(MARKER));
    Ok(true)
}

#[cfg(target_os = "macos")]
mod store {
    //! Through `/usr/bin/security`, the program Antigravity's keyring library uses: the item's
    //! access list lets it in without asking, and a value goes in on stdin, never in the
    //! process list.
    use zeroize::Zeroizing;

    /// `Err` when the keychain is out of reach, `Ok(None)` when it holds no such item.
    pub fn get(account: &str) -> Result<Option<Zeroizing<String>>, ()> {
        if !crate::secrets::default_keychain_reachable() {
            return Err(());
        }
        let Ok(out) = std::process::Command::new("/usr/bin/security")
            .args([
                "find-generic-password",
                "-s",
                super::SERVICE,
                "-a",
                account,
                "-w",
            ])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
        else {
            return Err(());
        };
        let bytes = Zeroizing::new(out.stdout);
        match out.status.code() {
            Some(0) => Ok(String::from_utf8(bytes.to_vec()).ok().map(Zeroizing::new)),
            // errSecItemNotFound: the keychain answers, the item is not there.
            Some(44) => Ok(None),
            // Locked or not allowed without asking (36, 51, …): out of reach for Antigravity too.
            _ => Err(()),
        }
    }

    pub fn set(account: &str, value: &str) -> Result<(), String> {
        crate::agent::claude_store::keychain_set(account, super::SERVICE, value)
    }

    pub fn delete(account: &str) {
        crate::agent::claude_store::keychain_delete(account, super::SERVICE);
    }
}

#[cfg(windows)]
mod store {
    //! The Credential Manager under the target name the keyring library gives the item
    //! (`<service>:<account>`), the JSON as the credential's bytes.
    use zeroize::Zeroizing;

    fn entry(account: &str) -> Option<keyring_core::Entry> {
        if keyring::Entry::store_status().is_err() {
            return None;
        }
        let target = format!("{}:{account}", super::SERVICE);
        let modifiers = std::collections::HashMap::from([("target", target.as_str())]);
        keyring_core::Entry::new_with_modifiers(super::SERVICE, account, &modifiers).ok()
    }

    /// `Err` when the Credential Manager does not answer (a service in session 0 started by
    /// OpenSSH with a key has none), `Ok(None)` when it holds no such credential.
    pub fn get(account: &str) -> Result<Option<Zeroizing<String>>, ()> {
        match entry(account).ok_or(())?.get_secret() {
            Ok(bytes) => {
                let bytes = Zeroizing::new(bytes);
                Ok(String::from_utf8(bytes.to_vec()).ok().map(Zeroizing::new))
            }
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(_) => Err(()),
        }
    }

    pub fn set(account: &str, value: &str) -> Result<(), String> {
        entry(account)
            .ok_or_else(|| "no credential store".to_owned())?
            .set_secret(value.as_bytes())
            .map_err(|_| "the credential store did not take the value".to_owned())
    }

    pub fn delete(account: &str) {
        if let Some(entry) = entry(account) {
            let _ = entry.delete_credential();
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod store {
    //! The Secret Service, by the attributes `service` and `username` the keyring library sets.
    use zeroize::Zeroizing;

    /// `Err` when no Secret Service answers, `Ok(None)` when it holds no such item.
    pub fn get(account: &str) -> Result<Option<Zeroizing<String>>, ()> {
        match keyring::Entry::new(super::SERVICE, account)
            .map_err(|_| ())?
            .get_password()
        {
            Ok(value) => Ok(Some(Zeroizing::new(value))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(()),
        }
    }

    pub fn set(account: &str, value: &str) -> Result<(), String> {
        keyring::Entry::new(super::SERVICE, account)
            .map_err(|_| "no credential store".to_owned())?
            .set_password(value)
            .map_err(|_| "the credential store did not take the value".to_owned())
    }

    pub fn delete(account: &str) {
        if let Ok(entry) = keyring::Entry::new(super::SERVICE, account) {
            let _ = entry.delete_credential();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOGIN: &str = r#"{"token":{"access_token":"ya29.fake-access","token_type":"Bearer","refresh_token":"1//fake-refresh","expiry":"2026-11-25T10:00:00Z","expires_in":3599},"auth_method":"oauth","id_token_email":"someone@example.com"}"#;

    #[test]
    fn a_worker_gets_the_token_and_method_but_never_the_address() {
        let (secret, stamp, account) = worker_login(LOGIN).unwrap();
        let value: serde_json::Value = serde_json::from_str(secret.expose()).unwrap();
        assert_eq!(value["token"]["refresh_token"], "1//fake-refresh");
        assert_eq!(value["token"]["access_token"], "ya29.fake-access");
        assert_eq!(value["auth_method"], "oauth");
        assert!(value.get("id_token_email").is_none());
        assert!(!secret.expose().contains("someone@example.com"));
        assert_eq!(
            stamp,
            super::super::login_transfer::stamp("1//fake-refresh")
        );
        assert_eq!(
            account,
            super::super::login::antigravity_account("someone@example.com")
        );
    }

    #[test]
    fn no_refresh_token_or_an_api_key_is_never_handed_on() {
        let no_refresh = r#"{"token":{"access_token":"a"},"auth_method":"oauth"}"#;
        assert_eq!(worker_login(no_refresh).unwrap_err(), Unavailable::NoLogin);
        let api = r#"{"token":{"refresh_token":"r"},"auth_method":"api_key"}"#;
        assert_eq!(worker_login(api).unwrap_err(), Unavailable::ApiKey);
        assert_eq!(worker_login("not json").unwrap_err(), Unavailable::NoLogin);
    }

    #[test]
    fn the_keyring_value_round_trips_as_the_keyring_library_writes_it() {
        let encoded = encode(LOGIN);
        assert_eq!(decode(&encoded).unwrap().as_str(), LOGIN);
        assert_eq!(decode(LOGIN).unwrap().as_str(), LOGIN);
        if cfg!(target_os = "macos") {
            assert!(encoded.starts_with(BASE64_PREFIX));
        }
    }

    #[test]
    fn without_a_keyring_the_grant_goes_into_the_token_file_and_the_own_file_comes_back() {
        let dir = tempfile::tempdir().unwrap();
        let own = r#"{"token":{"refresh_token":"own"},"auth_method":"consumer"}"#;
        std::fs::write(dir.path().join(TOKEN_FILE), own).unwrap();
        let (secret, stamp, _) = worker_login(LOGIN).unwrap();
        let mut grant = Grant::new(AgentKind::Antigravity, secret, None);
        grant.stamp = stamp.clone();

        assert!(apply_in(dir.path(), &grant, false).unwrap());
        let written = std::fs::read_to_string(dir.path().join(TOKEN_FILE)).unwrap();
        let value: serde_json::Value = serde_json::from_str(&written).unwrap();
        assert_eq!(value["token"]["refresh_token"], "1//fake-refresh");
        assert!(value.get("id_token_email").is_none());
        assert_eq!(
            std::fs::read_to_string(dir.path().join(TOKEN_BACKUP)).unwrap(),
            own
        );
        assert_eq!(marked_stamp(dir.path()).as_deref(), Some(stamp.as_str()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join(TOKEN_FILE))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o077, 0, "the token file is the user's alone");
        }

        // The same grant again changes nothing, also after Antigravity renewed the file.
        assert!(!apply_in(dir.path(), &grant, false).unwrap());

        assert!(remove(dir.path()).unwrap());
        assert_eq!(
            std::fs::read_to_string(dir.path().join(TOKEN_FILE)).unwrap(),
            own
        );
        assert!(!dir.path().join(TOKEN_BACKUP).exists());
        assert!(marked_stamp(dir.path()).is_none());
        assert!(!remove(dir.path()).unwrap());
    }

    #[test]
    fn a_file_grant_without_an_own_file_leaves_no_file_on_revoke() {
        let dir = tempfile::tempdir().unwrap();
        let (secret, stamp, _) = worker_login(LOGIN).unwrap();
        let mut grant = Grant::new(AgentKind::Antigravity, secret, None);
        grant.stamp = stamp;
        assert!(apply_in(dir.path(), &grant, false).unwrap());
        assert!(read_file(dir.path()).is_some());
        assert!(remove(dir.path()).unwrap());
        assert!(!dir.path().join(TOKEN_FILE).exists());
        assert!(read_file(dir.path()).is_none());
    }

    #[test]
    fn a_marker_holds_only_a_stamp() {
        let dir = tempfile::tempdir().unwrap();
        assert!(marked_stamp(dir.path()).is_none());
        std::fs::write(dir.path().join(MARKER), "0123456789ab\n").unwrap();
        assert_eq!(marked_stamp(dir.path()).as_deref(), Some("0123456789ab"));
        std::fs::write(dir.path().join(MARKER), "secret value").unwrap();
        assert!(marked_stamp(dir.path()).is_none());
    }
}
