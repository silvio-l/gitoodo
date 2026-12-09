//! Worker machines use this computer's agent sign-in (#1259).
//!
//! A worker machine whose agent is signed out works with the sign-in of the main computer, so the
//! person signs in once, on the computer that runs the dispatcher. What travels is never the
//! main computer's own renewable login: Claude Code and Codex renew it with a refresh token that
//! works once (Codex: for a short window), so a second machine with the same token would end the
//! main computer's login, or the other way round. Instead:
//!
//! - **Claude Code**: the current access token of this computer's own login, read from
//!   Claude Code's store (`claude_oauth::read_live_login`), with when it ends and its account;
//!   never the refresh token. The worker machine puts it into a credential store of its own
//!   (`agent::claude_store`), where running Claude Code workers take each renewed token up;
//!   only without such a store it hands it to them as [`CLAUDE_TOKEN_ENV`].
//!   Only Claude Code here renews the login: when it renewed it, the dispatcher's next usage
//!   round sends the new access token on; shortly before the end, when Claude Code was idle here,
//!   [`claude_grant`] has it renew itself with `claude auth status` (no model call). Gitoodo
//!   never writes Claude Code's store.
//! - **Codex**: the main computer's current access token without its refresh token
//!   ([`codex_worker_auth`]), written into Codex's own login file on the worker machine
//!   (`auth.json` in its Codex home, as Codex documents for machines without a browser). The
//!   worker cannot renew it; the main computer renews its own login when less than a day is left
//!   (`codex_usage::renew`) and sends the new access token on.
//! - **Gemini CLI** (#1408): this computer's Google sign-in from Gemini CLI's own login file
//!   (`oauth_creds.json` in its home, `GEMINI_CLI_HOME/.gemini` else `~/.gemini`, the same on
//!   macOS, Linux and Windows), with its refresh token ([`gemini_worker_creds`]): Google's
//!   refresh tokens are not used up by a renewal, so a second machine with the same one ends
//!   neither login, and Gemini CLI there renews its access token itself (about every hour) and
//!   writes it back into that file. The person decided so in #1408, against #1259, knowing
//!   that a machine that leaks the file holds a renewable sign-in until it is taken back here.
//!   The grant's stamp is that of the refresh token alone: a renewed access token here is
//!   nothing new to send, a new sign-in (another refresh token) is. Written into the worker
//!   machine's own `oauth_creds.json` like Codex (the own file kept beside it, put back on
//!   revoke). Where no sign-in method is chosen there yet, the Google sign-in is chosen in its
//!   `settings.json` as Gemini CLI's own sign-in does ([`gemini_choose_google`]); without it
//!   Gemini CLI shows its method chooser and never reads the file. Taken back on revoke. Gemini
//!   CLI keeping its login encrypted ([`GEMINI_ENCRYPTED_ENV`]) or another method than the
//!   Google sign-in chosen here: nothing to hand on.
//! - **Antigravity**: its Google sign-in from its keyring item, with the refresh token and
//!   without the account address, for the same reason as Gemini CLI's; written into
//!   Antigravity's own keyring item on the worker machine (`agent::antigravity_login`).
//!
//! A worker machine follows this computer's account (#1274): it uses a transferred sign-in while
//! its own sign-in of that agent does not work or belongs to another account than this
//! computer's ([`Grant::fingerprint`] against its own `agent::login::fingerprint`). After an
//! account switch here the next round hands on the new account's sign-in by itself.
//!
//! Every value is [`Secret`]: no `Debug`, no `Display`, wiped on drop, registered with the log
//! redaction. Only a [`stamp`] (the first 12 hex digits of the
//! SHA-256) leaves for comparing.

use std::fmt;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::AgentKind;

/// Keychain accounts (service `gitoodo`) of the long-lived Claude Code tokens the settings made
/// earlier (`claude setup-token`): no longer used, removed by [`forget_setup_tokens`].
const SETUP_TOKEN: &str = "worker-login-claude";
const SETUP_TOKEN_INDEX: &str = "worker-login-claude-accounts";
/// The variable Claude Code reads a long-lived token from.
pub const CLAUDE_TOKEN_ENV: &str = "CLAUDE_CODE_OAUTH_TOKEN";
/// A Codex access token sent to a worker machine has at least this much left; with less the main
/// computer renews its own login first.
pub const CODEX_MIN_LEFT_SECS: i64 = 24 * 60 * 60;
/// Claude Code renews its own login only when less than five minutes are left; with less than
/// this, [`claude_grant`] asks it to (it then renews in that window).
pub const CLAUDE_RENEW_SECS: i64 = 270;
/// A Claude Code access token with less left is not handed on: it would end before it is used.
pub const CLAUDE_MIN_SEND_SECS: i64 = 60;
/// How long [`claude_grant`] waits for Claude Code renewing its login.
const CLAUDE_RENEW_TIMEOUT: Duration = Duration::from_secs(30);
/// At most one renewal request per this time (the usage round runs every 30 s).
const CLAUDE_RENEW_EVERY: Duration = Duration::from_secs(60);
/// File beside Codex's `auth.json` on a worker machine that marks the login as transferred (it
/// holds only the stamp). Without it `auth.json` is the person's own and stays untouched.
pub const CODEX_MARKER: &str = "auth.json.gitoodo";
/// The person's own `auth.json`, kept once before the first transferred login replaces it.
pub const CODEX_BACKUP: &str = "auth.json.before-gitoodo";
/// File beside Gemini CLI's `oauth_creds.json` on a worker machine that marks the login as
/// transferred (it holds only the stamp).
pub const GEMINI_MARKER: &str = "oauth_creds.json.gitoodo";
/// The person's own `oauth_creds.json`, kept once before the first transferred login replaces it.
pub const GEMINI_BACKUP: &str = "oauth_creds.json.before-gitoodo";
/// File beside Gemini CLI's `settings.json` on a worker machine that marks the Google sign-in as
/// chosen there by Gitoodo: `created` (the whole file) or `added` (only the method).
pub const GEMINI_SETTINGS_MARKER: &str = "settings.json.gitoodo";
/// Gemini CLI's name of its Google sign-in method.
const GEMINI_GOOGLE: &str = "oauth-personal";
/// With this variable `true` Gemini CLI keeps its login encrypted (keychain or an encrypted
/// file) instead of `oauth_creds.json`; such a login is not handed on.
pub const GEMINI_ENCRYPTED_ENV: &str = "GEMINI_FORCE_ENCRYPTED_FILE_STORAGE";
/// Largest login file read.
const MAX_FILE: u64 = 256 * 1024;

/// One agent's login file in its home, the marker of a transferred one and the backup of the
/// person's own.
struct LoginFile {
    file: &'static str,
    marker: &'static str,
    backup: &'static str,
    name: &'static str,
}

const CODEX_FILE: LoginFile = LoginFile {
    file: "auth.json",
    marker: CODEX_MARKER,
    backup: CODEX_BACKUP,
    name: "Codex",
};

const GEMINI_FILE: LoginFile = LoginFile {
    file: "oauth_creds.json",
    marker: GEMINI_MARKER,
    backup: GEMINI_BACKUP,
    name: "Gemini CLI",
};

/// A secret value: no `Debug` output, no `Display`, wiped on drop. Registered with the log
/// redaction when made or read from the wire, so it is scrubbed even inside an error text.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        let value = Zeroizing::new(value.into());
        crate::logging::register_secret(&value);
        Self(value)
    }

    /// The raw value, only to hand it to the agent.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

impl Serialize for Secret {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Self::new(Zeroizing::new(String::deserialize(d)?).as_str()))
    }
}

/// One sign-in the main computer hands to a worker machine (`Request::Logins`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub agent: AgentKind,
    /// Claude Code: the access token of this computer's login. Codex: the content of
    /// `auth.json` without a refresh token. Gemini CLI: the content of `oauth_creds.json`.
    pub secret: Secret,
    /// [`stamp`] of `secret` (Gemini CLI: of its refresh token), so both sides tell a new grant
    /// from the one held.
    pub stamp: String,
    /// The fingerprint (`agent::login::fingerprint`) of the account the sign-in belongs to: the
    /// worker machine reports it, so its workers count against the same usage limits, and uses
    /// the grant while its own account differs (#1274). `None`: unknown, used only where the
    /// machine's own sign-in does not work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    /// When the sign-in ends (seconds since the epoch), for a Claude Code access token: the
    /// worker machine starts no worker with it shortly before; until the renewed one arrives its
    /// own sign-in stands in only when it is the same account (#1634). `None`: not known (Codex:
    /// it is in the file).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
}

impl Grant {
    #[must_use]
    pub fn new(agent: AgentKind, secret: Secret, fingerprint: Option<String>) -> Self {
        let stamp = stamp(secret.expose());
        Self {
            agent,
            secret,
            stamp,
            fingerprint,
            expires_at: None,
        }
    }

    /// The same grant, ending at `expires_at` (seconds since the epoch).
    #[must_use]
    pub const fn ending(mut self, expires_at: i64) -> Self {
        self.expires_at = Some(expires_at);
        self
    }

    /// Seconds left at `now` (seconds since the epoch); `None` when the end is not known.
    #[must_use]
    pub fn left(&self, now: i64) -> Option<i64> {
        self.expires_at.map(|end| end.saturating_sub(now))
    }
}

/// What a worker machine reports about a transferred sign-in it holds (`Reply::Report`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    pub agent: AgentKind,
    pub stamp: String,
    /// Its workers use it now: the machine's own sign-in of the agent does not work.
    #[serde(default)]
    pub used: bool,
}

/// Which account an agent uses on a machine, for the settings (#1274): only the short
/// [`super::login::tag`] of its fingerprint, never an id or an address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountTag {
    pub agent: AgentKind,
    pub tag: String,
}

/// What the settings show about handing on one agent's sign-in (`DispatcherStatus`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferState {
    pub agent: AgentKind,
    /// Why it cannot be handed on now; `None` when it can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<Unavailable>,
}

/// Why this computer has no sign-in to hand on for an agent. Shown in the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unavailable {
    /// Not signed in here (Claude Code: not with a subscription).
    NoLogin,
    /// Codex is signed in here with an API key, which Gitoodo never passes on.
    ApiKey,
    /// The access token runs out (Codex: within a day; Claude Code: within a minute, or it
    /// ended) and the agent here did not renew it. Worker machines keep their own sign-in.
    ExpiresSoon,
    /// Codex keeps its login in the system keychain here, not in its login file (Gemini CLI:
    /// encrypted, [`GEMINI_ENCRYPTED_ENV`]).
    Keyring,
    /// Sent by builds before #1408, which never handed on Gemini CLI's sign-in.
    Unsupported,
    /// The keychain could not be read without the person's approval.
    Keychain,
}

impl Unavailable {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoLogin => "no_login",
            Self::ApiKey => "api_key",
            Self::ExpiresSoon => "expires_soon",
            Self::Keyring => "keyring",
            Self::Unsupported => "unsupported",
            Self::Keychain => "keychain",
        }
    }
}

/// The first 12 hex digits of the SHA-256 of `secret`: tells two grants apart, reveals nothing.
#[must_use]
pub fn stamp(secret: &str) -> String {
    Sha256::digest(secret.as_bytes())
        .iter()
        .take(6)
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The Codex home of this process (`CODEX_HOME`, else `~/.codex`).
#[must_use]
pub fn codex_home() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CODEX_HOME").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    super::detect::home_dir().map(|h| h.join(".codex"))
}

/// The `exp` claim of a JWT (seconds), read without checking the signature.
fn jwt_exp(token: &str) -> Option<i64> {
    use base64::Engine as _;
    let payload = token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .ok()?;
    let claims: serde_json::Value = serde_json::from_slice(&Zeroizing::new(bytes)).ok()?;
    claims.get("exp")?.as_i64()
}

/// The `auth.json` a worker machine gets from this computer's Codex `auth.json` (`raw`), and when
/// its access token ends: the access and identity tokens and the workspace, an empty refresh
/// token (the worker never renews; Codex then keeps the access token until it ends) and
/// `last_refresh` now. Refused for an API key login, a login without an access token and one
/// whose access token ends within [`CODEX_MIN_LEFT_SECS`].
///
/// # Errors
/// Why there is nothing to hand on.
pub fn codex_worker_auth(raw: &str, now: i64) -> Result<(Secret, i64), Unavailable> {
    let value: serde_json::Value = serde_json::from_str(raw).map_err(|_| Unavailable::NoLogin)?;
    let tokens = value.get("tokens").filter(|t| t.is_object());
    let text = |key: &str| {
        tokens
            .and_then(|t| t.get(key))
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.is_empty())
    };
    let Some(access) = text("access_token") else {
        let api_key = value
            .get("OPENAI_API_KEY")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|k| !k.is_empty());
        return Err(if api_key {
            Unavailable::ApiKey
        } else {
            Unavailable::NoLogin
        });
    };
    let (Some(id_token), Some(account)) = (text("id_token"), text("account_id")) else {
        return Err(Unavailable::NoLogin);
    };
    let expires = jwt_exp(access).ok_or(Unavailable::NoLogin)?;
    if expires.saturating_sub(now) < CODEX_MIN_LEFT_SECS {
        return Err(Unavailable::ExpiresSoon);
    }
    let last_refresh = time::OffsetDateTime::from_unix_timestamp(now)
        .ok()
        .and_then(|t| {
            t.format(&time::format_description::well_known::Rfc3339)
                .ok()
        })
        .unwrap_or_default();
    let auth = Zeroizing::new(
        serde_json::json!({
            "auth_mode": "chatgpt",
            "OPENAI_API_KEY": null,
            "tokens": {
                "id_token": id_token,
                "access_token": access,
                "refresh_token": "",
                "account_id": account,
            },
            "last_refresh": last_refresh,
        })
        .to_string(),
    );
    Ok((Secret::new(auth.as_str()), expires))
}

/// Reads this computer's Codex login file in `home` (bounded). `Keyring` when Codex keeps its
/// login in the system keychain instead (`cli_auth_credentials_store`).
///
/// # Errors
/// No login file, or the login lives in the keychain.
pub fn read_codex_login(home: &Path) -> Result<Zeroizing<String>, Unavailable> {
    let path = home.join("auth.json");
    match std::fs::metadata(&path) {
        Ok(meta) if meta.len() <= MAX_FILE => std::fs::read_to_string(&path)
            .map(Zeroizing::new)
            .map_err(|_| Unavailable::NoLogin),
        Ok(_) => Err(Unavailable::NoLogin),
        Err(_) if codex_uses_keyring(home) => Err(Unavailable::Keyring),
        Err(_) => Err(Unavailable::NoLogin),
    }
}

/// Whether the ChatGPT sign-in in `home`'s `auth.json` has an access token that ended by `now`
/// (unix seconds). Such a login still reads as signed in to `codex login status`, but Codex can
/// only go on if it renews the token; a copy whose refresh token another computer has rotated
/// since never can, and Codex then waits at its sign-in screen. `false` for no file, an API key
/// login or a token without an end.
#[must_use]
pub fn codex_access_ended(home: &Path, now: i64) -> bool {
    let Ok(raw) = read_codex_login(home) else {
        return false;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return false;
    };
    value
        .get("tokens")
        .and_then(|t| t.get("access_token"))
        .and_then(serde_json::Value::as_str)
        .and_then(jwt_exp)
        .is_some_and(|exp| exp <= now)
}

/// Whether Codex's configuration in `home` keeps the login in the system keychain.
fn codex_uses_keyring(home: &Path) -> bool {
    std::fs::read_to_string(home.join("config.toml"))
        .ok()
        .and_then(|text| toml::from_str::<toml::Value>(&text).ok())
        .and_then(|v| {
            v.get("cli_auth_credentials_store")
                .and_then(toml::Value::as_str)
                .map(|s| s == "keyring")
        })
        .unwrap_or(false)
}

impl LoginFile {
    /// The stamp of the transferred login in `home`, if one is there.
    fn marked(&self, home: &Path) -> Option<String> {
        let text = std::fs::read_to_string(home.join(self.marker)).ok()?;
        let text = text.trim();
        (text.len() == 12 && text.bytes().all(|b| b.is_ascii_hexdigit())).then(|| text.to_owned())
    }

    /// Writes `grant` as the login file in `home` (owner-only), the person's own file kept once
    /// as the backup, the stamp in the marker. `false` when the same login is there already.
    fn apply(&self, home: &Path, grant: &Grant) -> Result<bool, String> {
        let path = home.join(self.file);
        if self.marked(home).as_deref() == Some(grant.stamp.as_str()) && path.is_file() {
            return Ok(false);
        }
        std::fs::create_dir_all(home)
            .map_err(|_| format!("cannot create the {} folder", self.name))?;
        let backup = home.join(self.backup);
        if path.is_file() && self.marked(home).is_none() && !backup.exists() {
            std::fs::rename(&path, &backup)
                .map_err(|_| format!("cannot keep the own {} login", self.name))?;
        }
        write_private(&path, grant.secret.expose().as_bytes())?;
        write_private(&home.join(self.marker), grant.stamp.as_bytes())?;
        Ok(true)
    }

    /// Removes a transferred login from `home` and puts the person's own file back. Leaves a
    /// login file without the marker alone. `true` when something was removed.
    fn remove(&self, home: &Path) -> Result<bool, String> {
        if self.marked(home).is_none() {
            return Ok(false);
        }
        let path = home.join(self.file);
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("cannot remove the transferred {} login", self.name));
            }
            _ => {}
        }
        let backup = home.join(self.backup);
        if backup.is_file() {
            std::fs::rename(&backup, &path)
                .map_err(|_| format!("cannot restore the own {} login", self.name))?;
        }
        let _ = std::fs::remove_file(home.join(self.marker));
        Ok(true)
    }
}

/// Writes a transferred Codex login into the worker machine's Codex home `home`: `auth.json`
/// (owner-only), the person's own file kept once as [`CODEX_BACKUP`], the stamp in
/// [`CODEX_MARKER`]. `false` when the same login is there already.
///
/// # Errors
/// The folder or file cannot be written; the text names no value.
pub fn apply_codex(home: &Path, grant: &Grant) -> Result<bool, String> {
    CODEX_FILE.apply(home, grant)
}

/// Removes a transferred Codex login from `home` and puts the person's own file back. Leaves an
/// `auth.json` without [`CODEX_MARKER`] alone. `true` when something was removed.
///
/// # Errors
/// A file cannot be removed or restored.
pub fn remove_codex(home: &Path) -> Result<bool, String> {
    CODEX_FILE.remove(home)
}

/// The stamp of the transferred Codex login in `home`, if one is there.
#[must_use]
pub fn marked_stamp(home: &Path) -> Option<String> {
    CODEX_FILE.marked(home)
}

/// Writes a transferred Gemini CLI login into the worker machine's Gemini CLI home `home`
/// (`~/.gemini`): `oauth_creds.json` (owner-only), the person's own file kept once as
/// [`GEMINI_BACKUP`], the stamp in [`GEMINI_MARKER`], and the Google sign-in chosen where no
/// method is ([`gemini_choose_google`]). `false` when the same sign-in is there already (also
/// after Gemini CLI there renewed its access token in the file).
///
/// # Errors
/// The folder or file cannot be written; the text names no value.
pub fn apply_gemini(home: &Path, grant: &Grant) -> Result<bool, String> {
    let written = GEMINI_FILE.apply(home, grant)?;
    gemini_choose_google(home)?;
    Ok(written)
}

/// Removes a transferred Gemini CLI login from `home` and puts the person's own file back.
/// Leaves an `oauth_creds.json` without [`GEMINI_MARKER`] alone. `true` when something was
/// removed.
///
/// # Errors
/// A file cannot be removed or restored.
pub fn remove_gemini(home: &Path) -> Result<bool, String> {
    let removed = GEMINI_FILE.remove(home)?;
    if removed {
        gemini_unchoose_google(home);
    }
    Ok(removed)
}

/// The stamp of the transferred Gemini CLI login in `home`, if one is there.
#[must_use]
pub fn gemini_marked_stamp(home: &Path) -> Option<String> {
    GEMINI_FILE.marked(home)
}

/// The Gemini CLI home of this process (`GEMINI_CLI_HOME/.gemini`, else `~/.gemini`).
#[must_use]
pub fn gemini_home() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("GEMINI_CLI_HOME").filter(|d| !d.is_empty()) {
        return Some(PathBuf::from(dir).join(".gemini"));
    }
    super::detect::home_dir().map(|h| h.join(".gemini"))
}

/// The sign-in method chosen in Gemini CLI's `settings.json` in `home`, if any
/// (`security.auth.selectedType`, older files `selectedAuthType`).
#[must_use]
pub fn gemini_auth_type(home: &Path) -> Option<String> {
    let path = home.join("settings.json");
    if std::fs::metadata(&path).ok()?.len() > MAX_FILE {
        return None;
    }
    let value: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    value
        .pointer("/security/auth/selectedType")
        .or_else(|| value.get("selectedAuthType"))
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Whether Gemini CLI uses its Google sign-in with the method chosen in its settings
/// (`auth_type`): `oauth-personal`, or none chosen. Another one (an API key, Vertex AI, a
/// gateway) does not read `oauth_creds.json`: then nothing is handed on or replaced.
#[must_use]
pub fn gemini_google_sign_in(auth_type: Option<&str>) -> bool {
    auth_type.is_none_or(|t| t == GEMINI_GOOGLE)
}

/// Chooses the Google sign-in in Gemini CLI's `settings.json` in `home` where no method is
/// chosen (what Gemini CLI's own sign-in writes there, `security.auth.selectedType`), so Gemini
/// CLI reads a transferred `oauth_creds.json` instead of showing its method chooser. Notes it in
/// [`GEMINI_SETTINGS_MARKER`]; a file that is not plain JSON (comments) is left alone. `true`
/// when it was written.
///
/// # Errors
/// The file cannot be written; the text names no value.
pub fn gemini_choose_google(home: &Path) -> Result<bool, String> {
    let path = home.join("settings.json");
    let (mut value, how) = match std::fs::read_to_string(&path) {
        Ok(text) => match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(value) if value.is_object() => (value, "added"),
            _ => return Ok(false),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (serde_json::json!({}), "created"),
        Err(_) => return Ok(false),
    };
    if gemini_auth_type(home).is_some() {
        return Ok(false);
    }
    let Some(root) = value.as_object_mut() else {
        return Ok(false);
    };
    let security = root
        .entry("security")
        .or_insert_with(|| serde_json::json!({}));
    let Some(auth) = security
        .as_object_mut()
        .map(|s| s.entry("auth").or_insert_with(|| serde_json::json!({})))
        .and_then(serde_json::Value::as_object_mut)
    else {
        return Ok(false);
    };
    auth.insert("selectedType".to_owned(), GEMINI_GOOGLE.into());
    std::fs::create_dir_all(home).map_err(|_| "cannot create the Gemini CLI folder".to_owned())?;
    let text = serde_json::to_string_pretty(&value)
        .map_err(|_| "cannot write Gemini CLI's settings".to_owned())?;
    write_private(&home.join(GEMINI_SETTINGS_MARKER), how.as_bytes())?;
    write_private(&path, text.as_bytes())?;
    Ok(true)
}

/// Takes back what [`gemini_choose_google`] chose: the method, while it is still the Google
/// sign-in, and a file it created that holds nothing else.
fn gemini_unchoose_google(home: &Path) {
    let marker = home.join(GEMINI_SETTINGS_MARKER);
    let Ok(how) = std::fs::read_to_string(&marker) else {
        return;
    };
    let path = home.join("settings.json");
    if let Ok(mut value) = std::fs::read_to_string(&path)
        .map_err(|_| ())
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).map_err(|_| ()))
        && value
            .pointer("/security/auth/selectedType")
            .and_then(serde_json::Value::as_str)
            == Some(GEMINI_GOOGLE)
    {
        if let Some(auth) = value
            .pointer_mut("/security/auth")
            .and_then(serde_json::Value::as_object_mut)
        {
            auth.remove("selectedType");
        }
        let only_ours = value == serde_json::json!({"security": {"auth": {}}});
        if how.trim() == "created" && only_ours {
            let _ = std::fs::remove_file(&path);
        } else if let Ok(text) = serde_json::to_string_pretty(&value) {
            let _ = write_private(&path, text.as_bytes());
        }
    }
    let _ = std::fs::remove_file(marker);
}

/// Reads this computer's Gemini CLI login file in `home` (bounded). `Keyring` when Gemini CLI
/// keeps its login encrypted instead (`encrypted`: [`GEMINI_ENCRYPTED_ENV`] is `true`).
///
/// # Errors
/// No login file, or the login is kept encrypted.
pub fn read_gemini_login(home: &Path, encrypted: bool) -> Result<Zeroizing<String>, Unavailable> {
    if encrypted {
        return Err(Unavailable::Keyring);
    }
    let path = home.join(GEMINI_FILE.file);
    match std::fs::metadata(&path) {
        Ok(meta) if meta.len() <= MAX_FILE => std::fs::read_to_string(&path)
            .map(Zeroizing::new)
            .map_err(|_| Unavailable::NoLogin),
        _ => Err(Unavailable::NoLogin),
    }
}

/// The `oauth_creds.json` a worker machine gets from this computer's (`raw`), and the stamp of
/// its refresh token: the access token, when it ends, the refresh token, scope and token type;
/// never the identity token (it names the person) or anything else in the file. Refused for a
/// file without a refresh token (the worker could not renew) and for another sign-in method
/// than the Google sign-in chosen here (`auth_type`, [`gemini_google_sign_in`]).
///
/// # Errors
/// Why there is nothing to hand on.
pub fn gemini_worker_creds(
    raw: &str,
    auth_type: Option<&str>,
) -> Result<(Secret, String), Unavailable> {
    if !gemini_google_sign_in(auth_type) {
        return Err(Unavailable::ApiKey);
    }
    let value: serde_json::Value = serde_json::from_str(raw).map_err(|_| Unavailable::NoLogin)?;
    let refresh = value
        .get("refresh_token")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or(Unavailable::NoLogin)?;
    let mut creds = serde_json::Map::new();
    for key in [
        "access_token",
        "refresh_token",
        "scope",
        "token_type",
        "expiry_date",
    ] {
        if let Some(v) = value.get(key).filter(|v| !v.is_null()) {
            creds.insert(key.to_owned(), v.clone());
        }
    }
    let text = Zeroizing::new(serde_json::Value::Object(creds).to_string());
    Ok((Secret::new(text.as_str()), stamp(refresh)))
}

/// This computer's Gemini CLI sign-in for worker machines, from its home `home`.
///
/// # Errors
/// Why there is nothing to hand on.
pub fn gemini_grant(home: &Path, encrypted: bool) -> Result<Grant, Unavailable> {
    let auth_type = gemini_auth_type(home);
    let raw = read_gemini_login(home, encrypted)?;
    let (secret, stamp) = gemini_worker_creds(&raw, auth_type.as_deref())?;
    let mut grant = Grant::new(AgentKind::Gemini, secret, super::login::gemini(home));
    grant.stamp = stamp;
    Ok(grant)
}

/// This computer's Antigravity sign-in for worker machines, from its keyring item
/// (`agent::antigravity_login`).
///
/// # Errors
/// Why there is nothing to hand on.
pub fn antigravity_grant() -> Result<Grant, Unavailable> {
    super::antigravity_login::grant()
}

/// Writes `bytes` to `path` through a staged file, readable only by the user.
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path
        .parent()
        .ok_or_else(|| "invalid login path".to_owned())?;
    let mut staged =
        tempfile::NamedTempFile::new_in(dir).map_err(|_| "cannot stage the login".to_owned())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        staged
            .as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(|_| "cannot protect the login".to_owned())?;
    }
    // Before the first byte, so the value never sits in a file others can open.
    #[cfg(windows)]
    gitoodo_pipe_security::protect_private_path(staged.path(), false)
        .map_err(|_| "cannot protect the login".to_owned())?;
    staged
        .write_all(bytes)
        .and_then(|()| staged.as_file().sync_all())
        .map_err(|_| "cannot write the login".to_owned())?;
    staged
        .persist(path)
        .map_err(|_| "cannot save the login".to_owned())?;
    Ok(())
}

/// Removes the long-lived Claude Code tokens the settings made earlier from `store`
/// (`claude setup-token`; workers now use this computer's live login). Claude Code's tokens
/// themselves stay valid until they end; they can be ended in the Claude account settings.
/// Returns how many were removed.
pub fn forget_setup_tokens(store: &dyn crate::secrets::SecretStore) -> usize {
    let mut accounts = vec![SETUP_TOKEN.to_owned()];
    if let Ok(Some(list)) = store.get(SETUP_TOKEN_INDEX) {
        accounts.extend(
            list.expose()
                .split(',')
                .filter(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_hexdigit()))
                .map(|f| format!("{SETUP_TOKEN}-{f}")),
        );
    }
    accounts.push(SETUP_TOKEN_INDEX.to_owned());
    accounts
        .iter()
        .filter(|account| matches!(store.get(account), Ok(Some(_))))
        .filter(|account| store.delete(account).is_ok())
        .count()
}

/// When the last renewal request to Claude Code went out.
static CLAUDE_RENEWED: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// Has Claude Code (`program`) renew its own login here: `claude auth status` makes no model
/// call, and with less than five minutes left Claude Code renews its login before it answers.
/// At most once per [`CLAUDE_RENEW_EVERY`]; `true` when it was asked. Also used by the usage
/// query when the access token it read has ended (#1912).
pub async fn renew_claude(program: &Path) -> bool {
    {
        let mut at = CLAUDE_RENEWED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if at.is_some_and(|t| t.elapsed() < CLAUDE_RENEW_EVERY) {
            return false;
        }
        *at = Some(std::time::Instant::now());
    }
    let mut command = tokio::process::Command::new(program);
    command
        .args(["auth", "status", "--json"])
        // Never the caller's folder (a daemon inherits wherever it was started).
        .current_dir(std::env::temp_dir())
        .env_clear()
        .envs(super::env::from_process())
        .env_remove(CLAUDE_TOKEN_ENV)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    let done = tokio::time::timeout(CLAUDE_RENEW_TIMEOUT, command.status()).await;
    let answered = matches!(done, Ok(Ok(status)) if status.success());
    tracing::info!(
        event = "login_transfer.claude_renew",
        answered,
        "asked Claude Code to renew its sign-in here before it ends"
    );
    true
}

/// This computer's Claude Code sign-in for worker machines: the live login `read` gives
/// (Claude Code's store), at `now` (seconds since the epoch). With less than
/// [`CLAUDE_RENEW_SECS`] left, Claude Code (`program`) is first asked to renew it and the store
/// is read again.
///
/// # Errors
/// Not signed in with a subscription, the store unreadable, or the token ends within
/// [`CLAUDE_MIN_SEND_SECS`] and was not renewed.
pub async fn claude_grant(
    read: impl Fn() -> Result<crate::claude_oauth::LiveLogin, crate::claude_oauth::FetchError>,
    program: Option<&Path>,
    now: impl Fn() -> i64,
) -> Result<Grant, Unavailable> {
    let unavailable = |e: crate::claude_oauth::FetchError| match e {
        crate::claude_oauth::FetchError::NoToken("keychain not readable") => Unavailable::Keychain,
        _ => Unavailable::NoLogin,
    };
    let left = |login: &crate::claude_oauth::LiveLogin| {
        login
            .expires_at_ms
            .map(|ms| ms.div_euclid(1000).saturating_sub(now()))
    };
    let mut login = read().map_err(unavailable)?;
    if left(&login).is_some_and(|l| l < CLAUDE_RENEW_SECS)
        && let Some(program) = program
        && renew_claude(program).await
    {
        login = read().map_err(unavailable)?;
    }
    if left(&login).is_some_and(|l| l < CLAUDE_MIN_SEND_SECS) {
        return Err(Unavailable::ExpiresSoon);
    }
    let fingerprint = login
        .fingerprint
        .clone()
        .or_else(|| super::login::fingerprint(AgentKind::ClaudeCode));
    let grant = Grant::new(
        AgentKind::ClaudeCode,
        Secret::new(login.token.expose()),
        fingerprint,
    );
    Ok(match login.expires_at_ms {
        Some(ms) => grant.ending(ms.div_euclid(1000)),
        None => grant,
    })
}

/// What this computer can hand to worker machines for `agent` now (`program`: the agent's CLI
/// here). Codex: when its access token ends within a day, Codex is first asked to renew its own
/// login here; Claude Code: see [`claude_grant`].
///
/// # Errors
/// Why there is nothing to hand on.
pub async fn grant(agent: AgentKind, program: Option<&Path>) -> Result<Grant, Unavailable> {
    match agent {
        AgentKind::Gemini => {
            let encrypted = std::env::var(GEMINI_ENCRYPTED_ENV).is_ok_and(|v| v == "true");
            gemini_grant(&gemini_home().ok_or(Unavailable::NoLogin)?, encrypted)
        }
        AgentKind::ClaudeCode => {
            claude_grant(crate::claude_oauth::read_live_login, program, || {
                time::OffsetDateTime::now_utc().unix_timestamp()
            })
            .await
        }
        AgentKind::Antigravity => antigravity_grant(),
        // Their logins stay on each machine (#1821): nothing is handed on.
        AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp => Err(Unavailable::Unsupported),
        AgentKind::Codex => {
            let home = codex_home().ok_or(Unavailable::NoLogin)?;
            let now = time::OffsetDateTime::now_utc().unix_timestamp();
            let first = codex_worker_auth(&read_codex_login(&home)?, now);
            let (secret, _) = match (first, program) {
                (Err(Unavailable::ExpiresSoon), Some(program)) => {
                    if !crate::codex_usage::renew(program).await {
                        return Err(Unavailable::ExpiresSoon);
                    }
                    codex_worker_auth(&read_codex_login(&home)?, now)?
                }
                (other, _) => other?,
            };
            Ok(Grant::new(agent, secret, super::login::fingerprint(agent)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jwt(exp: i64) -> String {
        use base64::Engine as _;
        let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(serde_json::json!({"exp": exp}).to_string());
        format!("eyJhbGciOiJub25lIn0.{payload}.sig")
    }

    fn main_auth(exp: i64) -> String {
        serde_json::json!({
            "auth_mode": "chatgpt",
            "OPENAI_API_KEY": null,
            "tokens": {
                "id_token": jwt(exp),
                "access_token": jwt(exp),
                "refresh_token": "rt-main-only-secret",
                "account_id": "ws-1",
            },
            "last_refresh": "2026-11-01T00:00:00Z",
        })
        .to_string()
    }

    /// #1045: a stale copy of this computer's ChatGPT login (refresh token rotated here since,
    /// access token ended) still reads as signed in to Codex, yet Codex waits at its sign-in
    /// screen. Its ended access token tells it apart.
    #[test]
    fn an_ended_codex_access_token_is_seen() {
        let now = 1_800_000_000;
        let home = tempfile::tempdir().unwrap();
        assert!(!codex_access_ended(home.path(), now), "no file");
        std::fs::write(home.path().join("auth.json"), main_auth(now - 60)).unwrap();
        assert!(codex_access_ended(home.path(), now));
        std::fs::write(home.path().join("auth.json"), main_auth(now + 3600)).unwrap();
        assert!(!codex_access_ended(home.path(), now));
        let key = r#"{"auth_mode":"apikey","OPENAI_API_KEY":"sk-x","tokens":null}"#;
        std::fs::write(home.path().join("auth.json"), key).unwrap();
        assert!(
            !codex_access_ended(home.path(), now),
            "an API key does not end"
        );
    }

    /// The worker copy never carries the main computer's refresh token: the worker can never
    /// renew, so it can never end the main computer's login (rotation safety).
    #[test]
    fn the_codex_copy_has_no_refresh_token() {
        let now = 1_800_000_000;
        let (secret, expires) = codex_worker_auth(&main_auth(now + 5 * 86_400), now).unwrap();
        assert_eq!(expires, now + 5 * 86_400);
        assert!(!secret.expose().contains("rt-main-only-secret"));
        let value: serde_json::Value = serde_json::from_str(secret.expose()).unwrap();
        assert_eq!(value["tokens"]["refresh_token"], "");
        assert_eq!(value["tokens"]["account_id"], "ws-1");
        assert_eq!(value["auth_mode"], "chatgpt");
        assert!(value["OPENAI_API_KEY"].is_null());
        assert!(
            value["last_refresh"]
                .as_str()
                .unwrap()
                .starts_with("2027-01-15")
        );
    }

    #[test]
    fn a_short_lived_api_key_or_missing_codex_login_is_refused() {
        let now = 1_800_000_000;
        assert_eq!(
            codex_worker_auth(&main_auth(now + 3600), now).unwrap_err(),
            Unavailable::ExpiresSoon
        );
        assert_eq!(
            codex_worker_auth(r#"{"OPENAI_API_KEY":"sk-proj-secret"}"#, now).unwrap_err(),
            Unavailable::ApiKey
        );
        assert_eq!(
            codex_worker_auth("{}", now).unwrap_err(),
            Unavailable::NoLogin
        );
        assert_eq!(
            codex_worker_auth("not json", now).unwrap_err(),
            Unavailable::NoLogin
        );
    }

    #[test]
    fn secrets_never_show_in_debug_and_are_redacted_in_logs() {
        let token = concat!(
            "sk",
            "-ant-oat01-abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG"
        );
        let grant = Grant::new(AgentKind::ClaudeCode, Secret::new(token), None);
        let debug = format!("{grant:?}");
        assert!(!debug.contains("abcdefghij"), "{debug}");
        assert_eq!(grant.stamp.len(), 12);
        assert!(!token.contains(&grant.stamp));
        let line = crate::logging::redact::scrub(&format!("sent {token} to the worker"));
        assert!(!line.contains("abcdefghij"), "{line}");
        // On the wire the value travels (encrypted by SSH) and is registered again when read.
        let wire = serde_json::to_string(&grant).unwrap();
        let back: Grant = serde_json::from_str(&wire).unwrap();
        assert_eq!(back, grant);
    }

    #[test]
    fn the_codex_login_is_written_marked_and_removed_with_the_own_one_back() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        std::fs::write(home.join("auth.json"), "own").unwrap();
        let grant = Grant::new(AgentKind::Codex, Secret::new("{\"tokens\":1}"), None);
        assert!(apply_codex(home, &grant).unwrap());
        assert_eq!(
            std::fs::read_to_string(home.join("auth.json")).unwrap(),
            "{\"tokens\":1}"
        );
        assert_eq!(
            std::fs::read_to_string(home.join(CODEX_BACKUP)).unwrap(),
            "own"
        );
        assert_eq!(marked_stamp(home), Some(grant.stamp.clone()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(home.join("auth.json"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // The same grant again changes nothing; a new one replaces it but keeps the backup.
        assert!(!apply_codex(home, &grant).unwrap());
        let next = Grant::new(AgentKind::Codex, Secret::new("{\"tokens\":2}"), None);
        assert!(apply_codex(home, &next).unwrap());
        assert_eq!(
            std::fs::read_to_string(home.join(CODEX_BACKUP)).unwrap(),
            "own"
        );
        assert!(remove_codex(home).unwrap());
        assert_eq!(
            std::fs::read_to_string(home.join("auth.json")).unwrap(),
            "own"
        );
        assert!(marked_stamp(home).is_none());
        // The person's own login is never removed.
        assert!(!remove_codex(home).unwrap());
        assert!(home.join("auth.json").is_file());
    }

    #[test]
    fn a_keyring_codex_login_is_named() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            read_codex_login(dir.path()).unwrap_err(),
            Unavailable::NoLogin
        );
        std::fs::write(
            dir.path().join("config.toml"),
            "cli_auth_credentials_store = \"keyring\"\n",
        )
        .unwrap();
        assert_eq!(
            read_codex_login(dir.path()).unwrap_err(),
            Unavailable::Keyring
        );
    }

    /// Gemini CLI's `oauth_creds.json` as it keeps a Google sign-in, with fake values.
    fn gemini_creds(access: &str, refresh: &str, expiry_ms: i64) -> String {
        serde_json::json!({
            "access_token": access,
            "refresh_token": refresh,
            "scope": "https://www.googleapis.com/auth/cloud-platform openid",
            "token_type": "Bearer",
            "id_token": "eyJ.person-at-example.sig",
            "expiry_date": expiry_ms,
        })
        .to_string()
    }

    /// #1408: the copy carries what Gemini CLI needs to go on and renew by itself (access and
    /// refresh token, end, scope), never the identity token; its stamp is the refresh token's,
    /// so a renewed access token here is nothing new, another sign-in is.
    #[test]
    fn the_gemini_copy_renews_itself_and_names_nobody() {
        let raw = gemini_creds("ya29.access-one", "1//refresh-one", 1_800_000_000_000);
        let (secret, stamp) = gemini_worker_creds(&raw, None).unwrap();
        let value: serde_json::Value = serde_json::from_str(secret.expose()).unwrap();
        assert_eq!(value["refresh_token"], "1//refresh-one");
        assert_eq!(value["access_token"], "ya29.access-one");
        assert_eq!(value["expiry_date"], 1_800_000_000_000_i64);
        assert_eq!(value["token_type"], "Bearer");
        assert!(value.get("id_token").is_none(), "{value}");
        assert!(!secret.expose().contains("person-at-example"));
        assert_eq!(stamp, super::stamp("1//refresh-one"));
        let renewed = gemini_creds("ya29.access-two", "1//refresh-one", 1_800_003_600_000);
        assert_eq!(gemini_worker_creds(&renewed, None).unwrap().1, stamp);
        let again = gemini_creds("ya29.access-three", "1//refresh-two", 1_800_003_600_000);
        assert_ne!(gemini_worker_creds(&again, None).unwrap().1, stamp);
        assert!(
            gemini_worker_creds(&raw, Some("oauth-personal")).is_ok(),
            "the Google sign-in chosen"
        );
    }

    /// No refresh token, an API key, Vertex AI or an encrypted login here: nothing to hand on.
    #[test]
    fn a_gemini_login_without_refresh_token_or_on_a_key_is_refused() {
        let raw = gemini_creds("ya29.a", "1//r", 0);
        for keyed in ["gemini-api-key", "vertex-ai", "gateway"] {
            assert_eq!(
                gemini_worker_creds(&raw, Some(keyed)).unwrap_err(),
                Unavailable::ApiKey
            );
        }
        assert_eq!(
            gemini_worker_creds(r#"{"access_token":"ya29.a"}"#, None).unwrap_err(),
            Unavailable::NoLogin
        );
        assert_eq!(
            gemini_worker_creds(r#"{"access_token":"ya29.a","refresh_token":""}"#, None)
                .unwrap_err(),
            Unavailable::NoLogin
        );
        assert_eq!(
            gemini_worker_creds("not json", None).unwrap_err(),
            Unavailable::NoLogin
        );
        let home = tempfile::tempdir().unwrap();
        assert_eq!(
            gemini_grant(home.path(), false).unwrap_err(),
            Unavailable::NoLogin
        );
        std::fs::write(home.path().join("oauth_creds.json"), &raw).unwrap();
        assert_eq!(
            gemini_grant(home.path(), true).unwrap_err(),
            Unavailable::Keyring
        );
        let grant = gemini_grant(home.path(), false).unwrap();
        assert_eq!(grant.agent, AgentKind::Gemini);
        assert_eq!(grant.stamp, super::stamp("1//r"));
        assert_eq!(grant.fingerprint, None, "no google_accounts.json here");
        std::fs::write(
            home.path().join("google_accounts.json"),
            r#"{"active":"someone@example.com","old":[]}"#,
        )
        .unwrap();
        std::fs::write(
            home.path().join("settings.json"),
            r#"{"security":{"auth":{"selectedType":"gemini-api-key"}}}"#,
        )
        .unwrap();
        assert_eq!(
            gemini_grant(home.path(), false).unwrap_err(),
            Unavailable::ApiKey
        );
        std::fs::write(
            home.path().join("settings.json"),
            r#"{"security":{"auth":{"selectedType":"oauth-personal"}}}"#,
        )
        .unwrap();
        let grant = gemini_grant(home.path(), false).unwrap();
        assert_eq!(
            grant.fingerprint,
            crate::agent::login::gemini(home.path()),
            "the account, only as its fingerprint"
        );
        assert!(!serde_json::to_string(&grant).unwrap().contains("someone@"));
    }

    /// Written like Codex's: owner-only, the person's own file kept and put back on revoke; the
    /// same sign-in is not written again, also after Gemini CLI renewed its access token there.
    #[test]
    fn the_gemini_login_is_written_marked_and_removed_with_the_own_one_back() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join(".gemini");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("oauth_creds.json"), "own").unwrap();
        let raw = gemini_creds("ya29.a", "1//r", 0);
        let (secret, stamp) = gemini_worker_creds(&raw, None).unwrap();
        let mut grant = Grant::new(AgentKind::Gemini, secret, None);
        grant.stamp = stamp;
        assert!(apply_gemini(&home, &grant).unwrap());
        assert_eq!(
            std::fs::read_to_string(home.join(GEMINI_BACKUP)).unwrap(),
            "own"
        );
        assert_eq!(gemini_marked_stamp(&home), Some(grant.stamp.clone()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(home.join("oauth_creds.json"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        // Gemini CLI renewed its access token in the file: left as it is.
        let renewed = gemini_creds("ya29.b", "1//r", 3_600_000);
        std::fs::write(home.join("oauth_creds.json"), &renewed).unwrap();
        assert!(!apply_gemini(&home, &grant).unwrap());
        assert_eq!(
            std::fs::read_to_string(home.join("oauth_creds.json")).unwrap(),
            renewed
        );
        assert!(marked_stamp(&home).is_none(), "not Codex's marker");
        assert!(remove_gemini(&home).unwrap());
        assert_eq!(
            std::fs::read_to_string(home.join("oauth_creds.json")).unwrap(),
            "own"
        );
        assert!(gemini_marked_stamp(&home).is_none());
        assert!(!remove_gemini(&home).unwrap(), "the own login stays");
        assert!(home.join("oauth_creds.json").is_file());
        // A machine that never signed in: the Google sign-in is chosen there too (Gemini CLI
        // shows its method chooser otherwise), and on revoke nothing is left.
        let fresh = dir.path().join("fresh").join(".gemini");
        assert!(apply_gemini(&fresh, &grant).unwrap());
        assert_eq!(gemini_auth_type(&fresh).as_deref(), Some("oauth-personal"));
        assert!(remove_gemini(&fresh).unwrap());
        for gone in [
            "oauth_creds.json",
            GEMINI_MARKER,
            "settings.json",
            GEMINI_SETTINGS_MARKER,
        ] {
            assert!(!fresh.join(gone).exists(), "{gone}");
        }
    }

    /// The method is chosen only where none is, beside the person's other settings, and taken
    /// back on revoke without them; a file with comments or another method stays as it is.
    #[test]
    fn the_google_sign_in_is_chosen_only_where_no_method_is() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        std::fs::write(home.join("settings.json"), r#"{"ui":{"theme":"Dracula"}}"#).unwrap();
        assert!(gemini_choose_google(home).unwrap());
        assert!(!gemini_choose_google(home).unwrap(), "chosen already");
        let value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(home.join("settings.json")).unwrap())
                .unwrap();
        assert_eq!(value["ui"]["theme"], "Dracula");
        assert_eq!(value["security"]["auth"]["selectedType"], "oauth-personal");
        let grant = Grant::new(AgentKind::Gemini, Secret::new("{}"), None);
        assert!(apply_gemini(home, &grant).unwrap());
        assert!(remove_gemini(home).unwrap());
        let value: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(home.join("settings.json")).unwrap())
                .unwrap();
        assert_eq!(value["ui"]["theme"], "Dracula");
        assert_eq!(gemini_auth_type(home), None);
        assert!(!home.join(GEMINI_SETTINGS_MARKER).exists());
        for kept in [
            r#"{"security":{"auth":{"selectedType":"gemini-api-key"}}}"#,
            "// comment\n{}",
        ] {
            std::fs::write(home.join("settings.json"), kept).unwrap();
            assert!(!gemini_choose_google(home).unwrap());
            assert_eq!(
                std::fs::read_to_string(home.join("settings.json")).unwrap(),
                kept
            );
        }
    }

    #[test]
    fn gemini_reads_its_chosen_sign_in_method() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(gemini_auth_type(dir.path()), None);
        std::fs::write(
            dir.path().join("settings.json"),
            r#"{"selectedAuthType":"vertex-ai"}"#,
        )
        .unwrap();
        assert_eq!(gemini_auth_type(dir.path()).as_deref(), Some("vertex-ai"));
        assert!(!gemini_google_sign_in(Some("vertex-ai")));
        assert!(gemini_google_sign_in(Some("oauth-personal")));
        assert!(gemini_google_sign_in(None));
    }

    /// Claude Code's store as it keeps a subscription login, with fake values.
    fn claude_store(access: &str, account: &str, expires_ms: i64) -> String {
        serde_json::json!({
            "claudeAiOauth": {
                "accessToken": access,
                "refreshToken": format!("sk-ant-ort01-{}", "r".repeat(60)),
                "expiresAt": expires_ms,
                "scopes": ["user:inference", "user:profile"],
                "subscriptionType": "max",
                "accountUuid": account,
                "organizationUuid": "org-1",
            },
            "mcpOAuth": {"server": {"accessToken": format!("mcp-{}", "m".repeat(40))}},
        })
        .to_string()
    }

    fn access(n: char) -> String {
        format!("sk-ant-oat01-{}", n.to_string().repeat(60))
    }

    const NOW: i64 = 1_800_000_000;

    async fn grant_of(json: &str, program: Option<&Path>) -> Result<Grant, Unavailable> {
        claude_grant(
            || crate::claude_oauth::live_login_from(json),
            program,
            || NOW,
        )
        .await
    }

    /// Only the access token travels, with when it ends and its account; never the
    /// refresh token or another part of Claude Code's store, and not in Debug or a log either.
    #[tokio::test]
    async fn the_claude_grant_is_the_live_access_token_only() {
        let json = claude_store(&access('a'), "acc-1", (NOW + 3600) * 1000);
        let grant = grant_of(&json, None).await.unwrap();
        assert_eq!(grant.agent, AgentKind::ClaudeCode);
        assert_eq!(grant.secret.expose(), access('a'));
        assert_eq!(grant.expires_at, Some(NOW + 3600));
        assert_eq!(grant.left(NOW), Some(3600));
        assert_eq!(
            grant.fingerprint,
            crate::agent::login::claude_account("acc-1", "org-1"),
            "the same fingerprint the worker machine makes from its .claude.json"
        );
        let wire = serde_json::to_string(&grant).unwrap();
        for never in [
            "sk-ant-ort01",
            "rrrrrrrr",
            "mcp-",
            "mmmmmmmm",
            "acc-1",
            "org-1",
        ] {
            assert!(!wire.contains(never), "{never} must not travel");
        }
        let debug = format!("{grant:?}");
        assert!(!debug.contains("aaaaaaaa"), "{debug}");
        let line = crate::logging::redact::scrub(&format!("sent {} on", access('a')));
        assert!(!line.contains("aaaaaaaa"), "{line}");
    }

    /// Claude Code renewed its login here: the new token has another stamp, so the
    /// machines that use it get it again; another account another fingerprint.
    #[tokio::test]
    async fn a_renewed_token_or_another_account_makes_a_new_grant() {
        let first = grant_of(
            &claude_store(&access('a'), "acc-1", (NOW + 3600) * 1000),
            None,
        )
        .await
        .unwrap();
        let renewed = grant_of(
            &claude_store(&access('b'), "acc-1", (NOW + 28800) * 1000),
            None,
        )
        .await
        .unwrap();
        assert_ne!(first.stamp, renewed.stamp);
        assert_eq!(first.fingerprint, renewed.fingerprint);
        let switched = grant_of(
            &claude_store(&access('c'), "acc-2", (NOW + 28800) * 1000),
            None,
        )
        .await
        .unwrap();
        assert_ne!(switched.fingerprint, first.fingerprint);
    }

    /// A token about to end is not handed on (machines keep their own sign-in); no
    /// subscription login, nothing to hand on.
    #[tokio::test]
    async fn an_ending_or_missing_claude_login_is_not_handed_on() {
        let ending = claude_store(&access('a'), "acc-1", (NOW + 30) * 1000);
        assert_eq!(
            grant_of(&ending, None).await.unwrap_err(),
            Unavailable::ExpiresSoon
        );
        let ended = claude_store(&access('a'), "acc-1", (NOW - 30) * 1000);
        assert_eq!(
            grant_of(&ended, None).await.unwrap_err(),
            Unavailable::ExpiresSoon
        );
        // Within Claude Code's own renewal window but still usable: handed on.
        let soon = claude_store(&access('a'), "acc-1", (NOW + 200) * 1000);
        assert!(grant_of(&soon, None).await.is_ok());
        assert_eq!(
            grant_of(r#"{"mcpOAuth":{}}"#, None).await.unwrap_err(),
            Unavailable::NoLogin
        );
        assert_eq!(
            grant_of("not json", None).await.unwrap_err(),
            Unavailable::NoLogin
        );
    }

    /// Shortly before the end Claude Code is asked to renew its own login (a fake
    /// `claude` here) and the store is read again; Gitoodo writes nothing itself.
    #[cfg(unix)]
    #[tokio::test]
    async fn claude_code_is_asked_to_renew_before_the_end() {
        use std::os::unix::fs::PermissionsExt as _;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("claude");
        let asked = dir.path().join("asked");
        std::fs::write(
            &program,
            format!("#!/bin/sh\necho \"$@\" > '{}'\n", asked.display()),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let reads = AtomicUsize::new(0);
        let old = claude_store(&access('a'), "acc-1", (NOW + 120) * 1000);
        let new = claude_store(&access('b'), "acc-1", (NOW + 28800) * 1000);
        let grant = claude_grant(
            || {
                let json = if reads.fetch_add(1, Ordering::SeqCst) == 0 {
                    &old
                } else {
                    &new
                };
                crate::claude_oauth::live_login_from(json)
            },
            Some(&program),
            || NOW,
        )
        .await
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(&asked).unwrap().trim(),
            "auth status --json"
        );
        assert_eq!(reads.load(Ordering::SeqCst), 2);
        assert_eq!(grant.secret.expose(), access('b'));
        assert_eq!(grant.expires_at, Some(NOW + 28800));
    }

    /// The tokens of the former setup are removed, the person's other entries stay.
    #[test]
    fn the_former_setup_tokens_are_removed() {
        use crate::secrets::SecretStore as _;
        let store = crate::secrets::MemoryStore::new();
        let token = crate::secrets::Token::new(access('a'));
        for account in [
            "worker-login-claude",
            "worker-login-claude-abcdef012345",
            "worker-login-claude-0123456789ab",
            "github-1",
        ] {
            store.set(account, &token).unwrap();
        }
        store
            .set(
                "worker-login-claude-accounts",
                &crate::secrets::Token::new("abcdef012345,0123456789ab"),
            )
            .unwrap();
        assert_eq!(forget_setup_tokens(&store), 4);
        for gone in [
            "worker-login-claude",
            "worker-login-claude-abcdef012345",
            "worker-login-claude-0123456789ab",
            "worker-login-claude-accounts",
        ] {
            assert!(store.get(gone).unwrap().is_none(), "{gone}");
        }
        assert!(store.get("github-1").unwrap().is_some());
        assert_eq!(forget_setup_tokens(&store), 0);
    }
}
