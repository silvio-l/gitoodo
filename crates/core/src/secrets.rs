//! Token storage per account in the OS keychain (macOS Keychain, Windows Credential Manager,
//! Secret Service). The headless daemon also reads systemd credentials and the service
//! environment ([`ServiceEnvStore`], `docs/daemon.md`, "Tokens").
//!
//! Tokens never touch files, logs or error texts: [`Token`] has no `Display`, its `Debug` is
//! redacted, and [`SecretError`] carries only the keychain failure, never a token.
//!
//! macOS: background reads ([`SecretStore::get`]) run with keychain user interaction switched off,
//! so an item whose access list does not cover this build yields [`SecretError::AccessNeeded`]
//! instead of a system prompt nobody asked for. Only [`SecretStore::get_interactive`], started by
//! the user from the in-app hint, may show the prompt. New items go to the data protection
//! keychain, which has no access list; older items migrate on the first read. See
//! `docs/permissions.md` ("Keychain").

use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, MutexGuard};

use serde::Serialize;
use zeroize::Zeroizing;

/// Default keychain service name; entries are keyed by account id below it.
pub const DEFAULT_SERVICE: &str = "gitoodo";

/// An access token. Wiped from memory on drop; use [`Token::expose`] only to build a request header.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(Zeroizing<String>);

impl Token {
    /// Wraps a raw token value and registers it with the log redaction, so it is scrubbed even
    /// if it ever slips into a log field or message.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        let token = Zeroizing::new(value.into());
        crate::logging::register_secret(&token);
        Self(token)
    }

    /// The raw token. Never log or store the result.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(***)")
    }
}

/// Keychain failure. Contains the platform error text, never a token.
///
/// The app tells [`SecretError::AccessNeeded`] and [`SecretError::Denied`] apart by their variant
/// (`FetchError::KeychainAccess`, `CmdError::KeychainLocked`), never by the text (#1088); the
/// activity log (`crate::activity`) still reads the texts, so keep them stable.
#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    /// Reading needs the user's approval (access list or locked keychain); a background read
    /// does not ask. The user starts the interactive read from the in-app hint.
    #[error("keychain access needs approval")]
    AccessNeeded,
    /// The user declined the keychain prompt.
    #[error("keychain access was denied")]
    Denied,
    /// The keychain is unavailable or refused the operation for another reason.
    #[error("keychain error: {0}")]
    Keychain(String),
    /// The in-memory store lock was poisoned by a panicking thread.
    #[error("secret store lock poisoned")]
    Poisoned,
    /// The data protection keychain is not usable (no keychain entitlement). Internal: the store
    /// falls back to the file-based keychain and never returns it.
    #[error("data protection keychain unavailable")]
    ProtectedUnavailable,
}

/// macOS Security status codes that decide the keychain state (`SecBase.h`).
const ERR_SEC_INTERACTION_NOT_ALLOWED: i32 = -25308;
const ERR_SEC_AUTH_FAILED: i32 = -25293;
const ERR_USER_CANCELED: i32 = -128;

/// Maps a macOS Security status code of a failed read to the error the app acts on.
/// `text` is the platform message for all other codes.
#[must_use]
pub fn classify_status(code: i32, text: String) -> SecretError {
    match code {
        ERR_SEC_INTERACTION_NOT_ALLOWED => SecretError::AccessNeeded,
        ERR_USER_CANCELED | ERR_SEC_AUTH_FAILED => SecretError::Denied,
        _ => SecretError::Keychain(text),
    }
}

/// Maps the error of a read without a prompt. No dialog was shown, so the user cannot have
/// declined: a refused access list check reports `errSecAuthFailed` (-25293) instead of
/// `errSecInteractionNotAllowed` (-25308) on current macOS and still only needs approval.
#[must_use]
pub fn background_read_error(error: SecretError) -> SecretError {
    match error {
        SecretError::Denied => SecretError::AccessNeeded,
        other => other,
    }
}

/// What a token read means for the account, as the UI shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TokenState {
    /// The token was read.
    Available,
    /// No token is stored; the user has to enter one.
    Missing,
    /// A token is stored but reading it needs the user's approval.
    AccessNeeded,
    /// The user declined the keychain prompt; a retry may ask again.
    Denied,
    /// The keychain failed for another reason.
    Failed,
}

impl TokenState {
    /// State of a token read result.
    #[must_use]
    pub fn of(result: &Result<Option<Token>, SecretError>) -> Self {
        match result {
            Ok(Some(_)) => Self::Available,
            Ok(None) => Self::Missing,
            Err(SecretError::AccessNeeded) => Self::AccessNeeded,
            Err(SecretError::Denied) => Self::Denied,
            Err(
                SecretError::Keychain(_)
                | SecretError::Poisoned
                | SecretError::ProtectedUnavailable,
            ) => Self::Failed,
        }
    }

    /// Whether a token exists, even if it cannot be read right now. Such an account needs the
    /// keychain approval, not a new token.
    #[must_use]
    pub fn is_stored(self) -> bool {
        matches!(self, Self::Available | Self::AccessNeeded | Self::Denied)
    }
}

/// Whether the background services (classifier, dispatcher) can read an account's token without
/// a keychain prompt (#369). Measured by the service's own store with the prompt suppressed, so
/// it answers for the binary the service runs, not for the app. Carries no token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ServiceTokenAccess {
    /// The service reads the token silently.
    Readable,
    /// A token is stored but the service would trigger a keychain prompt (or be refused); the
    /// background process cannot answer it. Fix: grant the access once.
    NeedsPrompt,
    /// No token is stored for the account.
    Missing,
    /// This build or platform runs no services, so there is nothing to read for.
    Unsupported,
    /// The keychain failed for another reason; the state is unknown.
    Failed,
}

impl ServiceTokenAccess {
    /// State of a service-side, prompt-free read. `supported` is whether services exist here at
    /// all (false in the sandboxed store build). A declined prompt still means "needs a prompt".
    #[must_use]
    pub fn of(supported: bool, result: &Result<Option<Token>, SecretError>) -> Self {
        if !supported {
            return Self::Unsupported;
        }
        match TokenState::of(result) {
            TokenState::Available => Self::Readable,
            TokenState::Missing => Self::Missing,
            TokenState::AccessNeeded | TokenState::Denied => Self::NeedsPrompt,
            TokenState::Failed => Self::Failed,
        }
    }

    /// Stable one-word form printed by `gitoodo token-access` and parsed by the app.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Readable => "readable",
            Self::NeedsPrompt => "needsPrompt",
            Self::Missing => "missing",
            Self::Unsupported => "unsupported",
            Self::Failed => "failed",
        }
    }

    /// Inverse of [`Self::word`]; ignores surrounding whitespace.
    #[must_use]
    pub fn from_word(word: &str) -> Option<Self> {
        [
            Self::Readable,
            Self::NeedsPrompt,
            Self::Missing,
            Self::Unsupported,
            Self::Failed,
        ]
        .into_iter()
        .find(|s| s.word() == word.trim())
    }
}

/// Per-account token storage. `account_id` is the account's stable id.
pub trait SecretStore: Send + Sync {
    /// Returns the stored token, or `None` if the account has none. Never shows a system
    /// prompt; a read that would need one fails with [`SecretError::AccessNeeded`].
    ///
    /// # Errors
    /// Fails when the backing store cannot be read.
    fn get(&self, account_id: &str) -> Result<Option<Token>, SecretError>;

    /// Like [`SecretStore::get`], but the system may ask the user (keychain prompt). Call only
    /// after the user asked for it in the app.
    ///
    /// # Errors
    /// Fails when the backing store cannot be read or the user declined.
    fn get_interactive(&self, account_id: &str) -> Result<Option<Token>, SecretError> {
        self.get(account_id)
    }

    /// Stores or replaces the token.
    ///
    /// # Errors
    /// Fails when the backing store cannot be written.
    fn set(&self, account_id: &str, token: &Token) -> Result<(), SecretError>;

    /// Removes the token; deleting a missing token succeeds.
    ///
    /// # Errors
    /// Fails when the backing store cannot be written.
    fn delete(&self, account_id: &str) -> Result<(), SecretError>;
}

/// OS keychain backed store.
///
/// macOS: builds with the keychain entitlement keep the token in the data protection keychain
/// (access group, no per-app access list, so no prompt between direct and store build) and a
/// shared copy in the file-based keychain, which builds without the entitlement (no profile, dev,
/// ad hoc) read ([`load_token`], #236). Windows and Linux use their credential store only.
#[derive(Debug, Clone)]
pub struct KeyringStore {
    service: String,
}

impl KeyringStore {
    /// Store under the production service name [`DEFAULT_SERVICE`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_service(DEFAULT_SERVICE)
    }

    /// Store under a custom service name (tests and E2E runs must not touch real entries).
    #[must_use]
    pub fn with_service(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    /// The keychain service the entries live under.
    #[must_use]
    pub fn service(&self) -> &str {
        &self.service
    }

    /// Token copy in the data protection keychain, shared copy in the old keychain, and the
    /// mirror marker (data protection keychain, own service).
    fn backends(&self) -> (Protected, Legacy, Protected) {
        (
            Protected {
                service: self.service.clone(),
            },
            Legacy {
                service: self.service.clone(),
            },
            Protected {
                service: format!("{}{MIRROR_SUFFIX}", self.service),
            },
        )
    }
}

impl KeyringStore {
    /// Removes every item of this store (tokens, webhook URLs and mirror markers) from the data
    /// protection keychain, for the uninstaller (#562, #594). Needs a binary in the shared access
    /// group (the app or the service helper): anything else gets
    /// [`SecretError::ProtectedUnavailable`] and removes nothing. The file-based copies are left to
    /// the caller (`security delete-generic-password`).
    ///
    /// # Errors
    /// No access group ([`SecretError::ProtectedUnavailable`]) or the keychain refused.
    pub fn purge_protected(&self) -> Result<(), SecretError> {
        for service in [
            self.service.clone(),
            format!("{}{MIRROR_SUFFIX}", self.service),
        ] {
            let result = purge_protected_service(&service);
            log_access("purge", &service, &result);
            result?;
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn purge_protected_service(service: &str) -> Result<(), SecretError> {
    use security_framework::item::{ItemClass, ItemSearchOptions};
    with_prompt(|| {
        match ItemSearchOptions::new()
            .class(ItemClass::generic_password())
            .service(service)
            .ignore_legacy_keychains()
            .delete()
        {
            Ok(()) => Ok(()),
            Err(error) if error.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
            Err(error) => Err(protected_status_error(error.code(), error.to_string())),
        }
    })
}

#[cfg(not(target_os = "macos"))]
fn purge_protected_service(_service: &str) -> Result<(), SecretError> {
    Err(SecretError::ProtectedUnavailable)
}

/// Service name of the mirror marker items that belong to `service` (data protection keychain).
#[must_use]
pub fn mirror_service(service: &str) -> String {
    format!("{service}{MIRROR_SUFFIX}")
}

/// The data protection keychain addressed by explicit access group, for the one-time move of the
/// tokens from the former identifier's group ([`crate::identity_migration`]). Never prompts.
/// Builds without an access group get [`SecretError::ProtectedUnavailable`]; other systems
/// have no such keychain and get the same.
#[derive(Debug, Default, Clone, Copy)]
pub struct AccessGroupKeychain;

#[cfg(target_os = "macos")]
impl AccessGroupKeychain {
    fn options(
        group: &str,
        service: &str,
        account: &str,
    ) -> security_framework::passwords::PasswordOptions {
        let mut options =
            security_framework::passwords::PasswordOptions::new_generic_password(service, account);
        options.use_protected_keychain();
        options.set_access_group(group);
        options
    }
}

#[cfg(target_os = "macos")]
impl crate::identity_migration::GroupKeychain for AccessGroupKeychain {
    fn accounts(&self, group: &str, service: &str) -> Result<Vec<String>, SecretError> {
        use security_framework::item::{ItemClass, ItemSearchOptions, Limit};
        without_prompt(|| {
            match ItemSearchOptions::new()
                .class(ItemClass::generic_password())
                .service(service)
                .access_group(group)
                .ignore_legacy_keychains()
                .load_attributes(true)
                .limit(Limit::All)
                .search()
            {
                Ok(results) => Ok(results
                    .iter()
                    .filter_map(|r| r.simplify_dict()?.remove("acct"))
                    .collect()),
                Err(error) if error.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(Vec::new()),
                Err(error) => Err(protected_status_error(error.code(), error.to_string())),
            }
        })
    }

    fn read(
        &self,
        group: &str,
        service: &str,
        account: &str,
    ) -> Result<Option<Token>, SecretError> {
        use security_framework::passwords::generic_password;
        without_prompt(
            || match generic_password(Self::options(group, service, account)) {
                Ok(bytes) => String::from_utf8(bytes)
                    .map(|value| Some(Token::new(value)))
                    .map_err(|_| SecretError::Keychain("stored token is not text".into())),
                Err(error) if error.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
                Err(error) => Err(protected_status_error(error.code(), error.to_string())),
            },
        )
    }

    fn add(
        &self,
        group: &str,
        service: &str,
        account: &str,
        value: &Token,
    ) -> Result<(), SecretError> {
        use security_framework::passwords::set_generic_password_options;
        without_prompt(|| {
            set_generic_password_options(
                value.expose().as_bytes(),
                Self::options(group, service, account),
            )
            .map_err(|error| protected_status_error(error.code(), error.to_string()))
        })
    }

    fn delete(&self, group: &str, service: &str, account: &str) -> Result<(), SecretError> {
        use security_framework::passwords::delete_generic_password_options;
        without_prompt(|| {
            match delete_generic_password_options(Self::options(group, service, account)) {
                Ok(()) => Ok(()),
                Err(error) if error.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
                Err(error) => Err(protected_status_error(error.code(), error.to_string())),
            }
        })
    }
}

#[cfg(not(target_os = "macos"))]
impl crate::identity_migration::GroupKeychain for AccessGroupKeychain {
    fn accounts(&self, _: &str, _: &str) -> Result<Vec<String>, SecretError> {
        Err(SecretError::ProtectedUnavailable)
    }

    fn read(&self, _: &str, _: &str, _: &str) -> Result<Option<Token>, SecretError> {
        Err(SecretError::ProtectedUnavailable)
    }

    fn add(&self, _: &str, _: &str, _: &str, _: &Token) -> Result<(), SecretError> {
        Err(SecretError::ProtectedUnavailable)
    }

    fn delete(&self, _: &str, _: &str, _: &str) -> Result<(), SecretError> {
        Err(SecretError::ProtectedUnavailable)
    }
}

impl Default for KeyringStore {
    fn default() -> Self {
        Self::new()
    }
}

fn keychain_error(error: keyring::Error) -> SecretError {
    if let Some(code) = platform_status(&error) {
        return classify_status(code, error.to_string());
    }
    SecretError::Keychain(error.to_string())
}

/// The macOS Security status code behind a keyring error, if there is one.
#[cfg(target_os = "macos")]
fn platform_status(error: &keyring::Error) -> Option<i32> {
    match error {
        keyring::Error::PlatformFailure(inner) | keyring::Error::NoStorageAccess(inner) => inner
            .downcast_ref::<security_framework::base::Error>()
            .map(|status| status.code()),
        _ => None,
    }
}

#[cfg(not(target_os = "macos"))]
fn platform_status(_error: &keyring::Error) -> Option<i32> {
    None
}

/// Serializes keychain calls of this process: switching user interaction off is process-wide,
/// so an interactive call must never overlap a background read.
static KEYCHAIN_LOCK: Mutex<()> = Mutex::new(());

fn keychain_lock() -> MutexGuard<'static, ()> {
    KEYCHAIN_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Runs `read` with keychain user interaction switched off (macOS); a read that would prompt
/// fails with `errSecInteractionNotAllowed` instead. Windows Credential Manager never prompts.
#[cfg(target_os = "macos")]
fn without_prompt<T>(read: impl FnOnce() -> Result<T, SecretError>) -> Result<T, SecretError> {
    use security_framework::os::macos::keychain::SecKeychain;
    let _serial = keychain_lock();
    let _quiet = SecKeychain::disable_user_interaction()
        .map_err(|error| classify_status(error.code(), error.to_string()))?;
    read()
}

#[cfg(not(target_os = "macos"))]
fn without_prompt<T>(read: impl FnOnce() -> Result<T, SecretError>) -> Result<T, SecretError> {
    let _serial = keychain_lock();
    read()
}

fn with_prompt<T>(call: impl FnOnce() -> Result<T, SecretError>) -> Result<T, SecretError> {
    let _serial = keychain_lock();
    call()
}

/// One place tokens can live. [`load_token`], [`store_token`] and [`remove_token`] decide which
/// backend answers; they are tested with in-memory backends.
trait Backend {
    /// Reads the token. `interactive` allows a system prompt (file-based keychain only).
    fn read(&self, account_id: &str, interactive: bool) -> Result<Option<Token>, SecretError>;
    fn write(&self, account_id: &str, token: &Token) -> Result<(), SecretError>;
    /// Removes the token; a missing token succeeds. `interactive` allows a system prompt.
    fn remove(&self, account_id: &str, interactive: bool) -> Result<(), SecretError>;
}

/// File-based keychain (macOS), Credential Manager (Windows), Secret Service (Linux).
struct Legacy {
    service: String,
}

impl Legacy {
    fn entry(&self, account_id: &str) -> Result<keyring::Entry, SecretError> {
        keyring::Entry::new(&self.service, account_id).map_err(keychain_error)
    }

    fn get(&self, account_id: &str) -> Result<Option<Token>, SecretError> {
        self.entry(account_id)
            .and_then(|entry| match entry.get_password() {
                Ok(value) => Ok(Some(Token::new(value))),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(error) => Err(keychain_error(error)),
            })
    }
}

/// Reads the token a person keeps in the system store as entry `entry` of `service`, outside
/// Gitoodo's own entries: the token of an approved test run's account (#2083,
/// `crate::orchestration::config::TestAccount::Store`). Never prompts; nothing is copied or
/// migrated.
///
/// # Errors
/// An empty name, or the system store could not read the entry without a prompt.
pub fn external_token(service: &str, entry: &str) -> Result<Option<Token>, SecretError> {
    if service.trim().is_empty() || entry.trim().is_empty() {
        return Ok(None);
    }
    Legacy {
        service: service.to_owned(),
    }
    .read(entry, false)
}

impl Backend for Legacy {
    fn read(&self, account_id: &str, interactive: bool) -> Result<Option<Token>, SecretError> {
        if interactive {
            with_prompt(|| self.get(account_id))
        } else {
            without_prompt(|| self.get(account_id)).map_err(background_read_error)
        }
    }

    fn write(&self, account_id: &str, token: &Token) -> Result<(), SecretError> {
        with_prompt(|| {
            self.entry(account_id)
                .and_then(|entry| entry.set_password(token.expose()).map_err(keychain_error))
        })
    }

    fn remove(&self, account_id: &str, interactive: bool) -> Result<(), SecretError> {
        let remove = || {
            self.entry(account_id)
                .and_then(|entry| match entry.delete_credential() {
                    Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                    Err(error) => Err(keychain_error(error)),
                })
        };
        if interactive {
            with_prompt(remove)
        } else {
            without_prompt(remove)
        }
    }
}

/// macOS data protection keychain. Items go to the app's default keychain access group (the
/// first `keychain-access-groups` entry, shared by direct and store build). Without the
/// entitlement every call fails with [`SecretError::ProtectedUnavailable`]; on other systems
/// the backend does not exist.
struct Protected {
    // Unused where the backend does not exist.
    #[cfg_attr(
        not(target_os = "macos"),
        expect(dead_code, reason = "only used by the macOS backend")
    )]
    service: String,
}

/// `errSecMissingEntitlement`: the binary has no keychain access group (unsigned, ad hoc, or no
/// provisioning profile), so the data protection keychain is not usable.
const ERR_SEC_MISSING_ENTITLEMENT: i32 = -34018;
/// `errSecItemNotFound`.
#[cfg_attr(
    not(target_os = "macos"),
    expect(dead_code, reason = "only used by the macOS backend")
)]
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;

/// Maps the status of a data protection keychain call.
#[cfg_attr(
    all(not(target_os = "macos"), not(test)),
    expect(dead_code, reason = "only used by the macOS backend")
)]
fn protected_status_error(code: i32, text: String) -> SecretError {
    if code == ERR_SEC_MISSING_ENTITLEMENT {
        SecretError::ProtectedUnavailable
    } else {
        classify_status(code, text)
    }
}

#[cfg(target_os = "macos")]
impl Protected {
    fn options(&self, account_id: &str) -> security_framework::passwords::PasswordOptions {
        let mut options = security_framework::passwords::PasswordOptions::new_generic_password(
            &self.service,
            account_id,
        );
        options.use_protected_keychain();
        options
    }
}

#[cfg(target_os = "macos")]
impl Backend for Protected {
    fn read(&self, account_id: &str, _interactive: bool) -> Result<Option<Token>, SecretError> {
        use security_framework::passwords::generic_password;
        let result = without_prompt(|| match generic_password(self.options(account_id)) {
            Ok(bytes) => String::from_utf8(bytes)
                .map(|value| Some(Token::new(value)))
                .map_err(|_| SecretError::Keychain("stored token is not text".into())),
            Err(error) if error.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
            Err(error) => Err(protected_status_error(error.code(), error.to_string())),
        });
        result.map_err(background_read_error)
    }

    fn write(&self, account_id: &str, token: &Token) -> Result<(), SecretError> {
        use security_framework::passwords::set_generic_password_options;
        with_prompt(|| {
            set_generic_password_options(token.expose().as_bytes(), self.options(account_id))
                .map_err(|error| protected_status_error(error.code(), error.to_string()))
        })
    }

    fn remove(&self, account_id: &str, _interactive: bool) -> Result<(), SecretError> {
        use security_framework::passwords::delete_generic_password_options;
        with_prompt(
            || match delete_generic_password_options(self.options(account_id)) {
                Ok(()) => Ok(()),
                Err(error) if error.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
                Err(error) => Err(protected_status_error(error.code(), error.to_string())),
            },
        )
    }
}

#[cfg(not(target_os = "macos"))]
impl Backend for Protected {
    fn read(&self, _: &str, _: bool) -> Result<Option<Token>, SecretError> {
        Err(SecretError::ProtectedUnavailable)
    }

    fn write(&self, _: &str, _: &Token) -> Result<(), SecretError> {
        Err(SecretError::ProtectedUnavailable)
    }

    fn remove(&self, _: &str, _: bool) -> Result<(), SecretError> {
        Err(SecretError::ProtectedUnavailable)
    }
}

/// How a token read was answered; `migration` is the outcome of bringing the copies in line
/// (copy to the data protection keychain, restored shared copy, removal seen from another build).
struct Loaded {
    token: Option<Token>,
    migration: Option<Result<(), SecretError>>,
}

/// Value of the mirror marker. Shorter than the log redaction minimum, so it is never registered
/// as a secret.
const MIRROR_MARK: &str = "1";

/// Service suffix of the mirror marker item in the data protection keychain.
const MIRROR_SUFFIX: &str = ".mirrored";

/// Records that the shared copy in the old keychain exists for this account. A later read that
/// finds the shared copy gone knows another build removed the account (#236).
fn mark_mirrored(marker: &dyn Backend, account_id: &str) -> Result<(), SecretError> {
    if marker.read(account_id, false)?.is_none() {
        marker.write(account_id, &Token::new(MIRROR_MARK))?;
    }
    Ok(())
}

/// Reads a token.
///
/// Without the keychain entitlement only the old keychain exists. With it, the token lives in
/// both keychains (#236): the data protection keychain is this build's prompt-free copy, the old
/// keychain the shared copy every build reads, so builds without the entitlement on the same Mac
/// keep their token. The shared copy wins when the two differ (another build changed the token).
/// A token found only in the old keychain is copied over and stays there. A token found only in
/// the data protection keychain is either a removal by another build (marker present: the copy
/// is removed too, the account reads as missing) or an item moved by an older version (no
/// marker: the shared copy is restored). A shared copy that cannot be read without a prompt
/// leaves this build on its own copy.
fn load_token(
    protected: &dyn Backend,
    legacy: &dyn Backend,
    marker: &dyn Backend,
    account_id: &str,
    interactive: bool,
) -> Result<Loaded, SecretError> {
    let own = match protected.read(account_id, interactive) {
        Ok(own) => own,
        // No entitlement: the old keychain is the only home of the token.
        Err(SecretError::ProtectedUnavailable) => {
            return legacy.read(account_id, interactive).map(|token| Loaded {
                token,
                migration: None,
            });
        }
        Err(error) => return Err(error),
    };
    let Some(own) = own else {
        let Some(token) = legacy.read(account_id, interactive)? else {
            return Ok(Loaded {
                token: None,
                migration: None,
            });
        };
        let migration = protected
            .write(account_id, &token)
            .and_then(|()| mark_mirrored(marker, account_id));
        return Ok(Loaded {
            token: Some(token),
            migration: Some(migration),
        });
    };
    // This build has its own copy, so the shared one is only checked, never with a prompt.
    match legacy.read(account_id, false) {
        Ok(Some(shared)) if shared == own => Ok(Loaded {
            token: Some(own),
            migration: mark_mirrored(marker, account_id).err().map(Err),
        }),
        Ok(Some(shared)) => {
            let migration = protected
                .write(account_id, &shared)
                .and_then(|()| mark_mirrored(marker, account_id));
            Ok(Loaded {
                token: Some(shared),
                migration: Some(migration),
            })
        }
        Ok(None) => {
            if marker.read(account_id, false)?.is_some() {
                // Removed by a build without the entitlement: drop this copy as well.
                protected.remove(account_id, false)?;
                marker.remove(account_id, false)?;
                return Ok(Loaded {
                    token: None,
                    migration: None,
                });
            }
            let migration = legacy
                .write(account_id, &own)
                .and_then(|()| mark_mirrored(marker, account_id));
            Ok(Loaded {
                token: Some(own),
                migration: Some(migration),
            })
        }
        Err(_) => Ok(Loaded {
            token: Some(own),
            migration: None,
        }),
    }
}

/// Stores a token: the shared copy in the old keychain first (every build reads it; if it cannot
/// be written nothing changed), then this build's copy in the data protection keychain when the
/// entitlement allows it.
fn store_token(
    protected: &dyn Backend,
    legacy: &dyn Backend,
    marker: &dyn Backend,
    account_id: &str,
    token: &Token,
) -> Result<(), SecretError> {
    legacy.write(account_id, token)?;
    match protected.write(account_id, token) {
        Ok(()) => {
            // Best effort: without the marker a later removal elsewhere is only seen once the
            // shared copy is read again.
            let _ = mark_mirrored(marker, account_id);
            Ok(())
        }
        Err(SecretError::ProtectedUnavailable) => Ok(()),
        Err(error) => Err(error),
    }
}

/// Removes every copy: the shared one first, so a failure leaves nothing that a read could copy
/// back, then this build's copy and the marker last (it lets a later read finish the removal).
fn remove_token(
    protected: &dyn Backend,
    legacy: &dyn Backend,
    marker: &dyn Backend,
    account_id: &str,
) -> Result<(), SecretError> {
    legacy.remove(account_id, true)?;
    for backend in [protected, marker] {
        match backend.remove(account_id, true) {
            Ok(()) | Err(SecretError::ProtectedUnavailable) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Logs one keychain access: operation, account id and result only, never the content.
/// Failed reads repeat on every poll while the keychain is locked, so they are throttled.
fn log_access<T>(op: &'static str, account_id: &str, result: &Result<T, SecretError>) {
    match result {
        Ok(_) => tracing::debug!(
            event = "keychain_access",
            component = "keychain",
            op,
            account = account_id,
            result = "ok",
            "keychain access"
        ),
        // A build without the data protection keychain cannot keep its own copy of a token it
        // read from the shared keychain (#755): it keeps reading the shared copy, nothing is lost.
        Err(SecretError::ProtectedUnavailable) if op == "migrate" => tracing::debug!(
            event = "keychain_access",
            component = "keychain",
            op,
            account = account_id,
            result = "skipped",
            "data protection keychain unavailable; the shared copy stays in use"
        ),
        Err(error) if op.starts_with("get") || op == "migrate" => {
            let key = format!("keychain:{op}:{account_id}:{error}");
            if let Some(repeats) = crate::logging::throttle::throttle_global(&key) {
                tracing::warn!(
                    event = "keychain_access",
                    component = "keychain",
                    op,
                    account = account_id,
                    result = "error",
                    error = %error,
                    repeats,
                    "keychain read failed"
                );
            }
        }
        Err(error) => tracing::error!(
            event = "keychain_access",
            component = "keychain",
            op,
            account = account_id,
            result = "error",
            error = %error,
            "keychain write failed"
        ),
    }
}

impl KeyringStore {
    fn load(
        &self,
        op: &'static str,
        account_id: &str,
        interactive: bool,
    ) -> Result<Option<Token>, SecretError> {
        let (protected, legacy, marker) = self.backends();
        let result = load_token(&protected, &legacy, &marker, account_id, interactive);
        let result = result.map(|loaded| {
            if let Some(migration) = &loaded.migration {
                log_access("migrate", account_id, migration);
            }
            loaded.token
        });
        log_access(op, account_id, &result);
        result
    }
}

/// Set by every test harness that starts Gitoodo with another `HOME` or state folder: the
/// process then writes no keychain or credential-store item at all (the user-only files take
/// the values), so a test never touches the user's keychain or makes macOS ask for one.
pub const TEST_FAKE_KEYCHAIN_ENV: &str = "GITOODO_TEST_FAKE_KEYCHAIN";

/// Whether this process may write to the system's credential store: never with
/// [`TEST_FAKE_KEYCHAIN_ENV`]; on macOS only with a default keychain; elsewhere always.
///
/// Without a default keychain (a process whose `HOME` is not the user's, e.g. a service or a test with a
/// temporary home), any keychain write makes macOS show "Keychain not found" with "Reset to
/// default". Asked once per `HOME` value with `security default-keychain`, which only reads and
/// never shows anything.
#[must_use]
pub fn default_keychain_reachable() -> bool {
    #[cfg(target_os = "macos")]
    {
        if std::env::var_os(TEST_FAKE_KEYCHAIN_ENV).is_some() {
            return false;
        }
        static SEEN: Mutex<Option<(Option<std::ffi::OsString>, bool)>> = Mutex::new(None);
        let home = std::env::var_os("HOME");
        let mut seen = SEEN
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((known, reachable)) = seen.as_ref()
            && *known == home
        {
            return *reachable;
        }
        let reachable = std::process::Command::new("/usr/bin/security")
            .arg("default-keychain")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !reachable {
            tracing::warn!(
                event = "keychain_unreachable",
                "no default keychain for this process (HOME is not the user's); nothing is written to the keychain"
            );
        }
        *seen = Some((home, reachable));
        reachable
    }
    #[cfg(not(target_os = "macos"))]
    {
        std::env::var_os(TEST_FAKE_KEYCHAIN_ENV).is_none()
    }
}

/// The error of a keychain write without a default keychain ([`default_keychain_reachable`]).
fn unreachable_error() -> SecretError {
    SecretError::Keychain("no default keychain for this process; not written".to_owned())
}

impl SecretStore for KeyringStore {
    fn get(&self, account_id: &str) -> Result<Option<Token>, SecretError> {
        self.load("get", account_id, false)
    }

    fn get_interactive(&self, account_id: &str) -> Result<Option<Token>, SecretError> {
        self.load("get_interactive", account_id, true)
    }

    fn set(&self, account_id: &str, token: &Token) -> Result<(), SecretError> {
        if !default_keychain_reachable() {
            let result = Err(unreachable_error());
            log_access("set", account_id, &result);
            return result;
        }
        let (protected, legacy, marker) = self.backends();
        let result = store_token(&protected, &legacy, &marker, account_id, token);
        log_access("set", account_id, &result);
        result
    }

    fn delete(&self, account_id: &str) -> Result<(), SecretError> {
        let (protected, legacy, marker) = self.backends();
        let result = remove_token(&protected, &legacy, &marker, account_id);
        log_access("delete", account_id, &result);
        result
    }
}

/// In-memory store for tests of this and the sync/forge layers.
#[derive(Debug, Default)]
pub struct MemoryStore {
    tokens: Mutex<HashMap<String, Token>>,
}

impl MemoryStore {
    /// Empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> Result<MutexGuard<'_, HashMap<String, Token>>, SecretError> {
        self.tokens.lock().map_err(|_| SecretError::Poisoned)
    }
}

impl SecretStore for MemoryStore {
    fn get(&self, account_id: &str) -> Result<Option<Token>, SecretError> {
        Ok(self.lock()?.get(account_id).cloned())
    }

    fn set(&self, account_id: &str, token: &Token) -> Result<(), SecretError> {
        self.lock()?.insert(account_id.to_owned(), token.clone());
        Ok(())
    }

    fn delete(&self, account_id: &str) -> Result<(), SecretError> {
        self.lock()?.remove(account_id);
        Ok(())
    }
}

/// Prefix of the environment variable that hands a token to a headless daemon.
pub const SERVICE_TOKEN_ENV_PREFIX: &str = "GITOODO_TOKEN_";

/// Name of the environment variable holding `account_id`'s token for a headless daemon:
/// [`SERVICE_TOKEN_ENV_PREFIX`] plus the id in upper case, every other character than an ASCII
/// letter or digit as `_`.
#[must_use]
pub fn service_token_env(account_id: &str) -> String {
    let id: String = account_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect();
    format!("{SERVICE_TOKEN_ENV_PREFIX}{id}")
}

/// Environment variable of systemd (`LoadCredential=`, `SetCredentialEncrypted=`) naming the
/// read-only directory that holds the service's credentials, one file each.
pub const CREDENTIALS_DIRECTORY_ENV: &str = "CREDENTIALS_DIRECTORY";

/// Prefix of the systemd credential that hands a token to a headless daemon.
pub const SERVICE_CREDENTIAL_PREFIX: &str = "gitoodo-token-";

/// Longest credential name systemd accepts.
const MAX_CREDENTIAL_NAME: usize = 255;

/// Name of the systemd credential holding `account_id`'s token: [`SERVICE_CREDENTIAL_PREFIX`]
/// plus the id in lower case, every other character than an ASCII letter or digit as `-`
/// (`gitea-nas.1` becomes `gitoodo-token-gitea-nas-1`). A credential name allows only letters,
/// digits, `-`, `_` and `.`, so the result is always a valid file name.
#[must_use]
pub fn service_credential_name(account_id: &str) -> String {
    let id: String = account_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let mut name = format!("{SERVICE_CREDENTIAL_PREFIX}{id}");
    name.truncate(MAX_CREDENTIAL_NAME);
    name
}

/// What the headless store reads besides the system keyring: the service manager's environment
/// and credentials directory. A trait so tests need no real environment or files.
pub trait ServiceSources: Send + Sync {
    /// Value of the environment variable `key`.
    fn env(&self, key: &str) -> Option<String>;
    /// Whether any `GITOODO_TOKEN_*` variable is set.
    fn has_env_tokens(&self) -> bool;
    /// Whether the service manager provided a credentials directory.
    fn has_credentials_dir(&self) -> bool;
    /// Content of the credential `name`, `None` without a directory or file.
    fn credential(&self, name: &str) -> Option<String>;
    /// Content of the credential `name` that `gitoodo account add` keeps for the services in
    /// Gitoodo's own credential folder ([`crate::service_credentials`]); read by a process the
    /// service manager did not hand it to, such as the CLI in a terminal (#1208).
    fn own_credential(&self, _name: &str) -> Option<String> {
        None
    }
    /// Whether Gitoodo's own credential folder holds a credential.
    fn has_own_credentials(&self) -> bool {
        false
    }
}

/// The `GITOODO_TOKEN_*` variables the CLI took out of its environment at start
/// ([`hold_service_env_tokens`]); `None` when nothing was handed over (the app, tests).
static HELD_ENV_TOKENS: std::sync::OnceLock<HashMap<String, Zeroizing<String>>> =
    std::sync::OnceLock::new();

/// Keeps the service tokens the CLI removed from its environment at start, so the store still
/// reads them while no child process (git, hooks of a worker's checkout) inherits them. Only the
/// first call counts.
pub fn hold_service_env_tokens(tokens: Vec<(String, String)>) {
    let held = tokens
        .into_iter()
        .map(|(key, value)| (key, Zeroizing::new(value)))
        .collect();
    let _ = HELD_ENV_TOKENS.set(held);
}

/// The real process environment (or the tokens taken out of it) and `$CREDENTIALS_DIRECTORY`.
struct ProcessSources;

impl ServiceSources for ProcessSources {
    fn env(&self, key: &str) -> Option<String> {
        if key.starts_with(SERVICE_TOKEN_ENV_PREFIX)
            && let Some(held) = HELD_ENV_TOKENS.get()
        {
            return held.get(key).map(|value| value.as_str().to_owned());
        }
        std::env::var(key).ok()
    }

    fn has_env_tokens(&self) -> bool {
        if let Some(held) = HELD_ENV_TOKENS.get() {
            return !held.is_empty();
        }
        std::env::vars_os().any(|(key, _)| {
            key.to_str()
                .is_some_and(|key| key.starts_with(SERVICE_TOKEN_ENV_PREFIX))
        })
    }

    fn has_credentials_dir(&self) -> bool {
        std::env::var_os(CREDENTIALS_DIRECTORY_ENV).is_some_and(|dir| !dir.is_empty())
    }

    fn credential(&self, name: &str) -> Option<String> {
        let dir = std::env::var_os(CREDENTIALS_DIRECTORY_ENV).filter(|dir| !dir.is_empty())?;
        std::fs::read_to_string(std::path::Path::new(&dir).join(name)).ok()
    }

    fn own_credential(&self, name: &str) -> Option<String> {
        let folder = crate::service_credentials::folder().ok()?;
        std::fs::read_to_string(folder.join(name)).ok()
    }

    fn has_own_credentials(&self) -> bool {
        crate::service_credentials::folder()
            .ok()
            .and_then(|folder| std::fs::read_dir(folder).ok())
            .is_some_and(|mut entries| {
                entries.any(|e| {
                    e.ok().is_some_and(|e| {
                        e.file_name()
                            .to_str()
                            .is_some_and(|n| n.starts_with(SERVICE_CREDENTIAL_PREFIX))
                    })
                })
            })
    }
}

/// State of the system keyring (Secret Service) as seen without asking the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyringStatus {
    /// Reachable and unlocked, or a platform whose store never needs unlocking by hand.
    Unlocked,
    /// Present but locked (or it did not answer in time): skipped, never prompted for.
    Locked,
    /// No keyring service on this host.
    Unavailable,
}

/// Decides whether the system keyring may be used. A trait so tests need no real keyring.
pub trait KeyringProbe: Send + Sync {
    fn status(&self) -> KeyringStatus;
}

/// How long a keyring answer may take before the keyring counts as locked.
const PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);
/// How long a probe result is reused, so a locked keyring costs one wait per interval.
const PROBE_TTL: std::time::Duration = std::time::Duration::from_secs(60);

/// Maps the outcome of a harmless read on the keyring to its state.
fn probe_status(result: &Result<String, keyring::Error>) -> KeyringStatus {
    match result {
        Ok(_) | Err(keyring::Error::NoEntry) => KeyringStatus::Unlocked,
        Err(keyring::Error::NoStorageAccess(_)) => KeyringStatus::Locked,
        Err(_) => KeyringStatus::Unavailable,
    }
}

/// Runs `probe` on its own thread; no answer within `timeout` (an unlock dialog nobody sees)
/// means [`KeyringStatus::Locked`]. The thread is left to finish on its own.
fn probe_with_timeout(
    timeout: std::time::Duration,
    probe: impl FnOnce() -> KeyringStatus + Send + 'static,
) -> KeyringStatus {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(probe());
    });
    receiver
        .recv_timeout(timeout)
        .unwrap_or(KeyringStatus::Locked)
}

static PROBE_CACHE: Mutex<Option<(std::time::Instant, KeyringStatus)>> = Mutex::new(None);

/// The real keyring. Off Linux it is always [`KeyringStatus::Unlocked`]: macOS and Windows keep
/// their keychain path unchanged. On Linux a read of a probe entry tells whether the Secret
/// Service answers without a dialog; the result is reused for a minute.
struct SystemProbe;

impl KeyringProbe for SystemProbe {
    fn status(&self) -> KeyringStatus {
        if !cfg!(target_os = "linux") {
            return KeyringStatus::Unlocked;
        }
        let mut cache = PROBE_CACHE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((at, status)) = *cache
            && at.elapsed() < PROBE_TTL
        {
            return status;
        }
        let status = probe_with_timeout(PROBE_TIMEOUT, || {
            let result = keyring::Entry::new(DEFAULT_SERVICE, "gitoodo-probe")
                .and_then(|entry| entry.get_password());
            probe_status(&result)
        });
        *cache = Some((std::time::Instant::now(), status));
        status
    }
}

/// One line for `gitoodo doctor`: the sources a token can come from, in the order they are asked.
/// Without any the token lives in memory only (lost on restart).
#[must_use]
pub fn describe_backend(credentials_dir: bool, env_tokens: bool, keyring: KeyringStatus) -> String {
    let mut sources = Vec::new();
    if credentials_dir {
        sources.push("systemd credentials");
    }
    if env_tokens {
        sources.push("service environment");
    }
    if keyring == KeyringStatus::Unlocked {
        sources.push("system keyring");
    }
    let mut text = if sources.is_empty() {
        "memory only (no system store, tokens are lost on restart)".to_owned()
    } else {
        sources.join(", ")
    };
    match keyring {
        KeyringStatus::Unlocked => {}
        KeyringStatus::Locked => text.push_str("; system keyring locked, skipped"),
        KeyringStatus::Unavailable => text.push_str("; no system keyring"),
    }
    text
}

/// Token store of the headless daemon. Reads ask, in this order: the systemd credential
/// ([`service_credential_name`]), the service environment ([`service_token_env`]), tokens kept
/// in memory, then the system keyring the app writes. A locked or missing keyring is skipped
/// without a prompt, so it never blocks startup; writes then stay in memory. Writes go to the
/// keyring when it is usable. Credentials and environment are read only.
pub struct ServiceEnvStore<S> {
    sources: Box<dyn ServiceSources>,
    probe: Box<dyn KeyringProbe>,
    memory: MemoryStore,
    inner: S,
}

impl<S: SecretStore> ServiceEnvStore<S> {
    /// Reads the process environment and credentials directory, then `inner`.
    pub fn new(inner: S) -> Self {
        Self::with_parts(inner, ProcessSources, SystemProbe)
    }

    /// Reads `sources` and `probe` instead of the real ones (tests).
    pub fn with_parts(
        inner: S,
        sources: impl ServiceSources + 'static,
        probe: impl KeyringProbe + 'static,
    ) -> Self {
        Self {
            sources: Box::new(sources),
            probe: Box::new(probe),
            memory: MemoryStore::new(),
            inner,
        }
    }

    /// The active backends as one line (see [`describe_backend`]).
    #[must_use]
    pub fn describe(&self) -> String {
        let text = describe_backend(
            self.sources.has_credentials_dir(),
            self.sources.has_env_tokens(),
            self.probe.status(),
        );
        // A terminal reads the credentials the services get from Gitoodo's own folder.
        if !self.sources.has_credentials_dir() && self.sources.has_own_credentials() {
            format!("Gitoodo credential folder (what the services load); {text}")
        } else {
            text
        }
    }

    fn service_token(&self, account_id: &str) -> Option<Token> {
        let name = service_credential_name(account_id);
        self.sources
            .credential(&name)
            .or_else(|| self.sources.env(&service_token_env(account_id)))
            .or_else(|| self.sources.own_credential(&name))
            .filter(|v| !v.trim().is_empty())
            .map(|v| Token::new(v.trim()))
    }

    /// Whether the system keyring answers without a dialog, so a write lasts beyond this
    /// process. On a Linux server without a desktop session it does not (#1208).
    #[must_use]
    pub fn keyring_usable(&self) -> bool {
        self.probe.status() == KeyringStatus::Unlocked
    }

    fn read(&self, account_id: &str, interactive: bool) -> Result<Option<Token>, SecretError> {
        if let Some(token) = self.service_token(account_id) {
            return Ok(Some(token));
        }
        if let Some(token) = self.memory.get(account_id)? {
            return Ok(Some(token));
        }
        if !self.keyring_usable() {
            return Ok(None);
        }
        if interactive {
            self.inner.get_interactive(account_id)
        } else {
            self.inner.get(account_id)
        }
    }
}

impl<S: SecretStore> SecretStore for ServiceEnvStore<S> {
    fn get(&self, account_id: &str) -> Result<Option<Token>, SecretError> {
        self.read(account_id, false)
    }

    fn get_interactive(&self, account_id: &str) -> Result<Option<Token>, SecretError> {
        self.read(account_id, true)
    }

    fn set(&self, account_id: &str, token: &Token) -> Result<(), SecretError> {
        if self.keyring_usable() {
            self.memory.delete(account_id)?;
            self.inner.set(account_id, token)
        } else {
            self.memory.set(account_id, token)
        }
    }

    fn delete(&self, account_id: &str) -> Result<(), SecretError> {
        self.memory.delete(account_id)?;
        if self.keyring_usable() {
            self.inner.delete(account_id)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    /// #755: a build without the data protection keychain logged a warning on every token read.
    #[test]
    fn an_unavailable_protected_keychain_is_no_warning() {
        use crate::logging::{LineSink, LogLevel, subscriber};
        use std::sync::atomic::AtomicU8;
        use std::sync::{Arc, Mutex};
        #[derive(Default)]
        struct Lines(Mutex<Vec<serde_json::Value>>);
        impl LineSink for Lines {
            fn send(&self, line: Vec<u8>) {
                self.0
                    .lock()
                    .unwrap()
                    .push(serde_json::from_slice(&line).unwrap());
            }
        }
        let sink = Arc::new(Lines::default());
        let level = Arc::new(AtomicU8::new(LogLevel::Info as u8));
        tracing::subscriber::with_default(subscriber(sink.clone(), level), || {
            log_access::<()>(
                "migrate",
                "acc-unavailable",
                &Err(SecretError::ProtectedUnavailable),
            );
            log_access::<()>("migrate", "acc-denied", &Err(SecretError::Denied));
        });
        let lines = sink.0.lock().unwrap();
        let accounts: Vec<&str> = lines
            .iter()
            .map(|l| l["ctx"]["account"].as_str().unwrap_or_default())
            .collect();
        assert_eq!(accounts, ["acc-denied"], "{lines:?}");
    }

    #[test]
    fn service_access_maps_a_silent_read_to_a_state() {
        let ok = Ok(Some(Token::new("t")));
        assert_eq!(
            ServiceTokenAccess::of(true, &ok),
            ServiceTokenAccess::Readable
        );
        assert_eq!(
            ServiceTokenAccess::of(true, &Ok(None)),
            ServiceTokenAccess::Missing
        );
        // A refused access list check and a declined prompt both need the one-time grant.
        for error in [SecretError::AccessNeeded, SecretError::Denied] {
            assert_eq!(
                ServiceTokenAccess::of(true, &Err(error)),
                ServiceTokenAccess::NeedsPrompt
            );
        }
        assert_eq!(
            ServiceTokenAccess::of(true, &Err(SecretError::Keychain("x".into()))),
            ServiceTokenAccess::Failed
        );
        // Without services (store build) nothing else matters.
        assert_eq!(
            ServiceTokenAccess::of(false, &ok),
            ServiceTokenAccess::Unsupported
        );
    }

    #[test]
    fn service_access_words_round_trip_and_serialize_camel_case() {
        for state in [
            ServiceTokenAccess::Readable,
            ServiceTokenAccess::NeedsPrompt,
            ServiceTokenAccess::Missing,
            ServiceTokenAccess::Unsupported,
            ServiceTokenAccess::Failed,
        ] {
            assert_eq!(ServiceTokenAccess::from_word(state.word()), Some(state));
            assert_eq!(
                ServiceTokenAccess::from_word(&format!("{}\n", state.word())),
                Some(state)
            );
        }
        assert_eq!(ServiceTokenAccess::from_word("garbage"), None);
        assert_eq!(
            serde_json::to_value(ServiceTokenAccess::NeedsPrompt).unwrap(),
            "needsPrompt"
        );
    }

    #[test]
    fn service_env_name_is_upper_case_and_safe() {
        assert_eq!(
            service_token_env("gitea-nas.1"),
            "GITOODO_TOKEN_GITEA_NAS_1"
        );
    }

    /// Sources double: env variables, credential files and the credentials directory flag.
    #[derive(Default, Clone)]
    struct FakeSources {
        env: Vec<(&'static str, &'static str)>,
        credentials: Option<Vec<(&'static str, &'static str)>>,
    }

    impl ServiceSources for FakeSources {
        fn env(&self, key: &str) -> Option<String> {
            self.env
                .iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| (*v).to_owned())
        }
        fn has_env_tokens(&self) -> bool {
            self.env
                .iter()
                .any(|(k, _)| k.starts_with(SERVICE_TOKEN_ENV_PREFIX))
        }
        fn has_credentials_dir(&self) -> bool {
            self.credentials.is_some()
        }
        fn credential(&self, name: &str) -> Option<String> {
            self.credentials
                .as_ref()?
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| (*v).to_owned())
        }
    }

    struct FakeProbe(KeyringStatus);

    impl KeyringProbe for FakeProbe {
        fn status(&self) -> KeyringStatus {
            self.0
        }
    }

    /// Inner store that fails the test when it is touched.
    struct Untouchable;

    impl SecretStore for Untouchable {
        fn get(&self, _: &str) -> Result<Option<Token>, SecretError> {
            panic!("keyring read although it is locked");
        }
        fn set(&self, _: &str, _: &Token) -> Result<(), SecretError> {
            panic!("keyring write although it is locked");
        }
        fn delete(&self, _: &str) -> Result<(), SecretError> {
            panic!("keyring delete although it is locked");
        }
    }

    #[test]
    fn service_names_are_stable_and_safe() {
        for (id, env, credential) in [
            (
                "gitea-nas.1",
                "GITOODO_TOKEN_GITEA_NAS_1",
                "gitoodo-token-gitea-nas-1",
            ),
            ("NAS", "GITOODO_TOKEN_NAS", "gitoodo-token-nas"),
            ("a/b c", "GITOODO_TOKEN_A_B_C", "gitoodo-token-a-b-c"),
            (
                "9f3a-uuid",
                "GITOODO_TOKEN_9F3A_UUID",
                "gitoodo-token-9f3a-uuid",
            ),
        ] {
            assert_eq!(service_token_env(id), env, "{id}");
            assert_eq!(service_credential_name(id), credential, "{id}");
        }
        let long = service_credential_name(&"x".repeat(400));
        assert_eq!(long.len(), 255);
        assert!(!service_credential_name("../etc/passwd").contains('/'));
    }

    #[test]
    fn describe_backend_table() {
        use KeyringStatus::{Locked, Unavailable, Unlocked};
        for (credentials, env, keyring, expected) in [
            (true, false, Unlocked, "systemd credentials, system keyring"),
            (
                true,
                true,
                Locked,
                "systemd credentials, service environment; system keyring locked, skipped",
            ),
            (
                false,
                true,
                Unavailable,
                "service environment; no system keyring",
            ),
            (false, false, Unlocked, "system keyring"),
            (
                false,
                false,
                Locked,
                "memory only (no system store, tokens are lost on restart); system keyring locked, skipped",
            ),
            (
                false,
                false,
                Unavailable,
                "memory only (no system store, tokens are lost on restart); no system keyring",
            ),
        ] {
            assert_eq!(
                describe_backend(credentials, env, keyring),
                expected,
                "{credentials} {env} {keyring:?}"
            );
        }
    }

    #[test]
    fn token_comes_from_credential_then_env_then_keyring() {
        let inner = MemoryStore::new();
        inner.set("a", &Token::new("from-keyring")).unwrap();
        inner.set("b", &Token::new("from-keyring")).unwrap();
        inner.set("c", &Token::new("from-keyring")).unwrap();
        let sources = FakeSources {
            env: vec![
                ("GITOODO_TOKEN_A", "from-env"),
                ("GITOODO_TOKEN_B", " from-env \n"),
            ],
            credentials: Some(vec![("gitoodo-token-a", "from-credential\n")]),
        };
        let store = ServiceEnvStore::with_parts(inner, sources, FakeProbe(KeyringStatus::Unlocked));
        assert_eq!(store.get("a").unwrap().unwrap().expose(), "from-credential");
        assert_eq!(store.get("b").unwrap().unwrap().expose(), "from-env");
        assert_eq!(store.get("c").unwrap().unwrap().expose(), "from-keyring");
        assert!(store.get("d").unwrap().is_none());
    }

    #[test]
    fn empty_credentials_and_variables_are_ignored() {
        let sources = FakeSources {
            env: vec![("GITOODO_TOKEN_A", "  ")],
            credentials: Some(vec![("gitoodo-token-a", "\n")]),
        };
        let store = ServiceEnvStore::with_parts(
            MemoryStore::new(),
            sources,
            FakeProbe(KeyringStatus::Unlocked),
        );
        assert!(store.get("a").unwrap().is_none());
    }

    /// The system keyring as the app and the services share it.
    struct SharedKeyring(std::sync::Arc<MemoryStore>);

    impl SecretStore for SharedKeyring {
        fn get(&self, id: &str) -> Result<Option<Token>, SecretError> {
            self.0.get(id)
        }
        fn set(&self, id: &str, token: &Token) -> Result<(), SecretError> {
            self.0.set(id, token)
        }
        fn delete(&self, id: &str) -> Result<(), SecretError> {
            self.0.delete(id)
        }
    }

    /// The services build a fresh store every cycle and keep no token between them, so a
    /// token the app replaced in the keyring is used from the next cycle on, without a restart.
    /// A token handed over in the service environment wins over the keyring; it is replaced
    /// where it was set (`docs/daemon.md`).
    #[test]
    fn the_service_uses_a_replaced_keyring_token_from_its_next_cycle() {
        let keyring = std::sync::Arc::new(MemoryStore::new());
        let cycle = |sources: FakeSources| {
            ServiceEnvStore::with_parts(
                SharedKeyring(keyring.clone()),
                sources,
                FakeProbe(KeyringStatus::Unlocked),
            )
        };
        keyring.set("a", &Token::new("old")).unwrap();
        assert_eq!(
            cycle(FakeSources::default())
                .get("a")
                .unwrap()
                .unwrap()
                .expose(),
            "old"
        );

        // The app replaces the token between two cycles.
        keyring.set("a", &Token::new("new")).unwrap();
        assert_eq!(
            cycle(FakeSources::default())
                .get("a")
                .unwrap()
                .unwrap()
                .expose(),
            "new"
        );

        let handed_over = FakeSources {
            env: vec![("GITOODO_TOKEN_A", "from-env")],
            credentials: None,
        };
        assert_eq!(
            cycle(handed_over).get("a").unwrap().unwrap().expose(),
            "from-env"
        );
    }

    #[test]
    fn writes_go_to_an_unlocked_keyring() {
        let store = ServiceEnvStore::with_parts(
            MemoryStore::new(),
            FakeSources::default(),
            FakeProbe(KeyringStatus::Unlocked),
        );
        store.set("a", &Token::new("t1")).unwrap();
        assert_eq!(store.inner.get("a").unwrap().unwrap().expose(), "t1");
        assert!(store.memory.get("a").unwrap().is_none());
        store.delete("a").unwrap();
        assert!(store.get("a").unwrap().is_none());
    }

    #[test]
    fn locked_or_missing_keyring_is_never_touched_and_tokens_stay_in_memory() {
        for status in [KeyringStatus::Locked, KeyringStatus::Unavailable] {
            let store =
                ServiceEnvStore::with_parts(Untouchable, FakeSources::default(), FakeProbe(status));
            assert!(store.get("a").unwrap().is_none(), "{status:?}");
            assert!(store.get_interactive("a").unwrap().is_none(), "{status:?}");
            store.set("a", &Token::new("kept")).unwrap();
            assert_eq!(store.get("a").unwrap().unwrap().expose(), "kept");
            store.delete("a").unwrap();
            assert!(store.get("a").unwrap().is_none());
        }
    }

    #[test]
    fn credentials_and_env_work_with_a_locked_keyring() {
        let sources = FakeSources {
            env: vec![("GITOODO_TOKEN_B", "env-token")],
            credentials: Some(vec![("gitoodo-token-a", "cred-token")]),
        };
        let store =
            ServiceEnvStore::with_parts(Untouchable, sources, FakeProbe(KeyringStatus::Locked));
        assert_eq!(store.get("a").unwrap().unwrap().expose(), "cred-token");
        assert_eq!(store.get("b").unwrap().unwrap().expose(), "env-token");
        assert_eq!(
            store.describe(),
            "systemd credentials, service environment; system keyring locked, skipped"
        );
    }

    /// The terminal reads the credential `gitoodo account add` keeps for the services (#1208),
    /// after the service manager's credential and the environment.
    #[test]
    fn a_terminal_reads_the_own_credential_folder_last() {
        struct Own(Vec<(&'static str, &'static str)>);
        impl ServiceSources for Own {
            fn env(&self, key: &str) -> Option<String> {
                (key == "GITOODO_TOKEN_B").then(|| "env-token".to_owned())
            }
            fn has_env_tokens(&self) -> bool {
                false
            }
            fn has_credentials_dir(&self) -> bool {
                false
            }
            fn credential(&self, _: &str) -> Option<String> {
                None
            }
            fn own_credential(&self, name: &str) -> Option<String> {
                self.0
                    .iter()
                    .find(|(n, _)| *n == name)
                    .map(|(_, v)| (*v).to_owned())
            }
            fn has_own_credentials(&self) -> bool {
                !self.0.is_empty()
            }
        }
        let own = Own(vec![
            ("gitoodo-token-a", "own-token\n"),
            ("gitoodo-token-b", "own-b"),
        ]);
        let store =
            ServiceEnvStore::with_parts(Untouchable, own, FakeProbe(KeyringStatus::Unavailable));
        assert_eq!(store.get("a").unwrap().unwrap().expose(), "own-token");
        assert_eq!(store.get("b").unwrap().unwrap().expose(), "env-token");
        assert!(!store.keyring_usable());
        assert_eq!(
            store.describe(),
            "Gitoodo credential folder (what the services load); memory only (no system store, \
             tokens are lost on restart); no system keyring"
        );
    }

    #[test]
    fn keyring_read_results_map_to_a_status() {
        assert_eq!(probe_status(&Ok("x".into())), KeyringStatus::Unlocked);
        assert_eq!(
            probe_status(&Err(keyring::Error::NoEntry)),
            KeyringStatus::Unlocked
        );
        assert_eq!(
            probe_status(&Err(keyring::Error::NoStorageAccess("locked".into()))),
            KeyringStatus::Locked
        );
        assert_eq!(
            probe_status(&Err(keyring::Error::PlatformFailure("no bus".into()))),
            KeyringStatus::Unavailable
        );
    }

    #[test]
    fn a_probe_that_does_not_answer_counts_as_locked() {
        let slow = probe_with_timeout(std::time::Duration::from_millis(50), || {
            std::thread::sleep(std::time::Duration::from_millis(500));
            KeyringStatus::Unlocked
        });
        assert_eq!(slow, KeyringStatus::Locked);
        let fast = probe_with_timeout(std::time::Duration::from_secs(5), || {
            KeyringStatus::Unavailable
        });
        assert_eq!(fast, KeyringStatus::Unavailable);
    }

    use super::*;

    #[test]
    fn debug_is_redacted() {
        let token = Token::new("ghp_secret");
        assert_eq!(format!("{token:?}"), "Token(***)");
        assert!(!format!("{:?}", Some(&token)).contains("ghp_secret"));
        assert_eq!(token.expose(), "ghp_secret");
    }

    #[test]
    fn memory_store_roundtrip() {
        let store = MemoryStore::new();
        assert!(store.get("a").unwrap().is_none());
        store.set("a", &Token::new("one")).unwrap();
        store.set("b", &Token::new("two")).unwrap();
        store.set("a", &Token::new("three")).unwrap();
        assert_eq!(store.get("a").unwrap().unwrap().expose(), "three");
        assert_eq!(store.get("b").unwrap().unwrap().expose(), "two");
        store.delete("a").unwrap();
        assert!(store.get("a").unwrap().is_none());
        store.delete("a").unwrap();
    }

    #[test]
    fn store_is_usable_as_trait_object() {
        let store: Box<dyn SecretStore> = Box::new(MemoryStore::new());
        store.set("x", &Token::new("t")).unwrap();
        assert!(store.get("x").unwrap().is_some());
    }

    #[test]
    fn status_codes_map_to_keychain_states() {
        assert!(matches!(
            classify_status(-25308, String::new()),
            SecretError::AccessNeeded
        ));
        assert!(matches!(
            classify_status(-128, String::new()),
            SecretError::Denied
        ));
        assert!(matches!(
            classify_status(-25293, String::new()),
            SecretError::Denied
        ));
        assert!(matches!(
            classify_status(-25291, "not available".into()),
            SecretError::Keychain(text) if text == "not available"
        ));
    }

    /// A background read never showed a dialog, so a refusal there still only needs approval.
    #[test]
    fn background_read_refusal_needs_approval_not_denied() {
        assert!(matches!(
            background_read_error(classify_status(-25293, String::new())),
            SecretError::AccessNeeded
        ));
        assert!(matches!(
            background_read_error(classify_status(-25308, String::new())),
            SecretError::AccessNeeded
        ));
        assert!(matches!(
            background_read_error(SecretError::Keychain("x".into())),
            SecretError::Keychain(text) if text == "x"
        ));
    }

    #[test]
    fn token_state_of_read_results() {
        assert_eq!(
            TokenState::of(&Ok(Some(Token::new("t")))),
            TokenState::Available
        );
        assert_eq!(TokenState::of(&Ok(None)), TokenState::Missing);
        assert_eq!(
            TokenState::of(&Err(SecretError::AccessNeeded)),
            TokenState::AccessNeeded
        );
        assert_eq!(
            TokenState::of(&Err(SecretError::Denied)),
            TokenState::Denied
        );
        assert_eq!(
            TokenState::of(&Err(SecretError::Keychain("x".into()))),
            TokenState::Failed
        );
    }

    #[test]
    fn unreadable_but_stored_tokens_are_not_missing() {
        assert!(TokenState::Available.is_stored());
        assert!(TokenState::AccessNeeded.is_stored());
        assert!(TokenState::Denied.is_stored());
        assert!(!TokenState::Missing.is_stored());
        assert!(!TokenState::Failed.is_stored());
    }

    #[test]
    fn keychain_state_texts_stay_stable_for_the_frontend() {
        assert_eq!(
            SecretError::AccessNeeded.to_string(),
            "keychain access needs approval"
        );
        assert_eq!(
            SecretError::Denied.to_string(),
            "keychain access was denied"
        );
    }

    /// Backend double: optional stored token, optional forced error per operation.
    #[derive(Default)]
    struct Fake {
        token: Mutex<Option<String>>,
        read_error: Mutex<Option<fn() -> SecretError>>,
        write_error: Mutex<Option<fn() -> SecretError>>,
        reads: Mutex<u32>,
    }

    impl Fake {
        fn with(token: &str) -> Self {
            let fake = Self::default();
            *fake.token.lock().unwrap() = Some(token.to_owned());
            fake
        }
        fn failing_reads(self, error: fn() -> SecretError) -> Self {
            *self.read_error.lock().unwrap() = Some(error);
            self
        }
        fn failing_writes(self, error: fn() -> SecretError) -> Self {
            *self.write_error.lock().unwrap() = Some(error);
            self
        }
        fn held(&self) -> Option<String> {
            self.token.lock().unwrap().clone()
        }
        fn read_count(&self) -> u32 {
            *self.reads.lock().unwrap()
        }
    }

    impl Backend for Fake {
        fn read(&self, _: &str, _: bool) -> Result<Option<Token>, SecretError> {
            *self.reads.lock().unwrap() += 1;
            if let Some(error) = *self.read_error.lock().unwrap() {
                return Err(error());
            }
            Ok(self.held().map(Token::new))
        }
        fn write(&self, _: &str, token: &Token) -> Result<(), SecretError> {
            if let Some(error) = *self.write_error.lock().unwrap() {
                return Err(error());
            }
            *self.token.lock().unwrap() = Some(token.expose().to_owned());
            Ok(())
        }
        fn remove(&self, _: &str, _: bool) -> Result<(), SecretError> {
            if let Some(error) = *self.write_error.lock().unwrap() {
                return Err(error());
            }
            *self.token.lock().unwrap() = None;
            Ok(())
        }
    }

    fn unavailable() -> SecretError {
        SecretError::ProtectedUnavailable
    }
    fn access_needed() -> SecretError {
        SecretError::AccessNeeded
    }
    fn denied() -> SecretError {
        SecretError::Denied
    }
    fn failed() -> SecretError {
        SecretError::Keychain("boom".into())
    }

    /// Data protection keychain of a build without the keychain entitlement.
    fn no_entitlement() -> Fake {
        Fake::default()
            .failing_reads(unavailable)
            .failing_writes(unavailable)
    }

    fn read(protected: &Fake, legacy: &Fake, marker: &Fake) -> Option<String> {
        load_token(protected, legacy, marker, "a", false)
            .unwrap()
            .token
            .map(|token| token.expose().to_owned())
    }

    #[test]
    fn migration_copies_the_token_and_keeps_the_shared_copy() {
        let (new, old, mark) = (Fake::default(), Fake::with("tok"), Fake::default());
        let loaded = load_token(&new, &old, &mark, "a", false).unwrap();
        assert_eq!(loaded.token.unwrap().expose(), "tok");
        assert!(matches!(loaded.migration, Some(Ok(()))));
        assert_eq!(new.held().as_deref(), Some("tok"));
        assert_eq!(old.held().as_deref(), Some("tok"));
        assert!(mark.held().is_some());
    }

    /// #236: the entitlement build migrates, a build without it on the same Mac still reads.
    #[test]
    fn mixed_builds_entitlement_build_migrates_and_the_other_build_still_reads() {
        let (shared, new, mark) = (Fake::with("tok"), Fake::default(), Fake::default());
        assert_eq!(read(&new, &shared, &mark).as_deref(), Some("tok"));
        let (none, none_mark) = (no_entitlement(), no_entitlement());
        assert_eq!(read(&none, &shared, &none_mark).as_deref(), Some("tok"));
    }

    #[test]
    fn mixed_builds_see_each_others_token_changes() {
        let (shared, new, mark) = (Fake::with("one"), Fake::default(), Fake::default());
        let (none, none_mark) = (no_entitlement(), no_entitlement());
        assert_eq!(read(&new, &shared, &mark).as_deref(), Some("one"));

        store_token(&none, &shared, &none_mark, "a", &Token::new("two")).unwrap();
        assert_eq!(read(&new, &shared, &mark).as_deref(), Some("two"));
        assert_eq!(new.held().as_deref(), Some("two"));

        store_token(&new, &shared, &mark, "a", &Token::new("three")).unwrap();
        assert_eq!(read(&none, &shared, &none_mark).as_deref(), Some("three"));
    }

    #[test]
    fn mixed_builds_removal_without_entitlement_is_not_undone() {
        let (shared, new, mark) = (Fake::with("tok"), Fake::default(), Fake::default());
        let (none, none_mark) = (no_entitlement(), no_entitlement());
        assert_eq!(read(&new, &shared, &mark).as_deref(), Some("tok"));

        remove_token(&none, &shared, &none_mark, "a").unwrap();
        assert_eq!(read(&new, &shared, &mark), None);
        assert_eq!((new.held(), shared.held(), mark.held()), (None, None, None));
        assert_eq!(read(&none, &shared, &none_mark), None);
    }

    /// Older versions removed the shared copy after the move; the next read restores it.
    #[test]
    fn token_moved_by_an_older_version_restores_the_shared_copy() {
        let (new, old, mark) = (Fake::with("tok"), Fake::default(), Fake::default());
        let loaded = load_token(&new, &old, &mark, "a", false).unwrap();
        assert_eq!(loaded.token.unwrap().expose(), "tok");
        assert!(matches!(loaded.migration, Some(Ok(()))));
        assert_eq!(old.held().as_deref(), Some("tok"));
        assert!(mark.held().is_some());
    }

    #[test]
    fn unreadable_shared_copy_leaves_the_own_copy_in_use() {
        let (new, old, mark) = (
            Fake::with("tok"),
            Fake::with("other").failing_reads(access_needed),
            Fake::default(),
        );
        assert_eq!(read(&new, &old, &mark).as_deref(), Some("tok"));
        assert_eq!(old.held().as_deref(), Some("other"));
    }

    #[test]
    fn migration_missing_token_is_missing() {
        let (new, old, mark) = (Fake::default(), Fake::default(), Fake::default());
        let loaded = load_token(&new, &old, &mark, "a", false).unwrap();
        assert!(loaded.token.is_none());
        assert!(loaded.migration.is_none());
        assert!(mark.held().is_none());
    }

    #[test]
    fn migration_needing_approval_reports_the_state_and_changes_nothing() {
        let (new, old, mark) = (
            Fake::default(),
            Fake::with("tok").failing_reads(access_needed),
            Fake::default(),
        );
        assert!(matches!(
            load_token(&new, &old, &mark, "a", false),
            Err(SecretError::AccessNeeded)
        ));
        assert_eq!(new.held(), None);
        assert_eq!(old.held().as_deref(), Some("tok"));
    }

    #[test]
    fn migration_denied_by_the_user_keeps_the_old_item() {
        let (new, old, mark) = (
            Fake::default(),
            Fake::with("tok").failing_reads(denied),
            Fake::default(),
        );
        assert!(matches!(
            load_token(&new, &old, &mark, "a", true),
            Err(SecretError::Denied)
        ));
        assert_eq!(old.held().as_deref(), Some("tok"));
    }

    #[test]
    fn failed_copy_keeps_the_old_item_and_still_returns_the_token() {
        let (new, old, mark) = (
            Fake::default().failing_writes(failed),
            Fake::with("tok"),
            Fake::default(),
        );
        let loaded = load_token(&new, &old, &mark, "a", false).unwrap();
        assert_eq!(loaded.token.unwrap().expose(), "tok");
        assert!(matches!(
            loaded.migration,
            Some(Err(SecretError::Keychain(_)))
        ));
        assert_eq!(old.held().as_deref(), Some("tok"));
        assert!(mark.held().is_none());
    }

    #[test]
    fn without_entitlement_the_old_keychain_stays_in_use() {
        let (new, mark) = (no_entitlement(), no_entitlement());
        let old = Fake::with("tok");
        let loaded = load_token(&new, &old, &mark, "a", false).unwrap();
        assert_eq!(loaded.token.unwrap().expose(), "tok");
        assert!(loaded.migration.is_none());
        assert_eq!(old.held().as_deref(), Some("tok"));

        store_token(&new, &old, &mark, "a", &Token::new("next")).unwrap();
        assert_eq!(old.held().as_deref(), Some("next"));
    }

    #[test]
    fn locked_new_keychain_is_reported_not_bypassed() {
        let (new, old, mark) = (
            Fake::default().failing_reads(failed),
            Fake::with("tok"),
            Fake::default(),
        );
        assert!(matches!(
            load_token(&new, &old, &mark, "a", false),
            Err(SecretError::Keychain(_))
        ));
        assert_eq!(old.read_count(), 0);
    }

    #[test]
    fn set_writes_both_keychains() {
        let (new, old, mark) = (Fake::default(), Fake::with("stale"), Fake::default());
        store_token(&new, &old, &mark, "a", &Token::new("fresh")).unwrap();
        assert_eq!(new.held().as_deref(), Some("fresh"));
        assert_eq!(old.held().as_deref(), Some("fresh"));
        assert!(mark.held().is_some());
    }

    /// The app replaces a token in place; the services read it on their next cycle, the
    /// service helper from the shared access group, a plain CLI copy from the old keychain.
    #[test]
    fn a_replaced_token_reaches_both_kinds_of_service_on_the_next_read() {
        let (own, shared, mark) = (Fake::default(), Fake::default(), Fake::default());
        store_token(&own, &shared, &mark, "a", &Token::new("old")).unwrap();
        let (cli, cli_mark) = (no_entitlement(), no_entitlement());
        assert_eq!(read(&own, &shared, &mark).as_deref(), Some("old"));
        assert_eq!(read(&cli, &shared, &cli_mark).as_deref(), Some("old"));

        store_token(&own, &shared, &mark, "a", &Token::new("new")).unwrap();
        // The helper shares the app's access group, so it reads the app's own copy.
        assert_eq!(read(&own, &shared, &mark).as_deref(), Some("new"));
        assert_eq!(read(&cli, &shared, &cli_mark).as_deref(), Some("new"));
    }

    #[test]
    fn set_failing_on_the_shared_copy_changes_nothing() {
        let (new, old, mark) = (
            Fake::with("tok"),
            Fake::with("tok").failing_writes(denied),
            Fake::default(),
        );
        assert!(matches!(
            store_token(&new, &old, &mark, "a", &Token::new("fresh")),
            Err(SecretError::Denied)
        ));
        assert_eq!(new.held().as_deref(), Some("tok"));
    }

    #[test]
    fn delete_clears_both_keychains_and_the_marker() {
        let (new, old, mark) = (Fake::with("a"), Fake::with("b"), Fake::with("1"));
        remove_token(&new, &old, &mark, "a").unwrap();
        assert_eq!((new.held(), old.held(), mark.held()), (None, None, None));
    }

    #[test]
    fn failed_delete_of_the_shared_copy_keeps_the_rest() {
        let (new, old, mark) = (
            Fake::with("tok"),
            Fake::with("tok").failing_writes(denied),
            Fake::with("1"),
        );
        assert!(remove_token(&new, &old, &mark, "a").is_err());
        assert_eq!(read(&new, &old, &mark).as_deref(), Some("tok"));
    }

    #[test]
    fn missing_entitlement_status_selects_the_fallback() {
        assert!(matches!(
            protected_status_error(-34018, String::new()),
            SecretError::ProtectedUnavailable
        ));
        assert!(matches!(
            protected_status_error(-25308, String::new()),
            SecretError::AccessNeeded
        ));
    }

    #[test]
    #[ignore = "touches the real OS keychain; run with --ignored on a desktop session"]
    fn keyring_roundtrip() {
        // Fresh service per run: an item left by an earlier (differently signed) test binary
        // would need a keychain prompt.
        let store = KeyringStore::with_service(format!("gitoodo-test-{}", std::process::id()));
        let id = "secrets-roundtrip";
        store.delete(id).unwrap();
        assert!(store.get(id).unwrap().is_none());
        store.set(id, &Token::new("tok-1")).unwrap();
        assert_eq!(store.get(id).unwrap().unwrap().expose(), "tok-1");
        store.set(id, &Token::new("tok-2")).unwrap();
        assert_eq!(store.get(id).unwrap().unwrap().expose(), "tok-2");
        store.delete(id).unwrap();
        assert!(store.get(id).unwrap().is_none());
    }
}
