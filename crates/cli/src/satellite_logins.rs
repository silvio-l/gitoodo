//! The main computer's agent sign-ins on this worker machine (#1259, `agent::login_transfer`),
//! and the sign-in check before each worker start.
//!
//! A grant is used while this machine's own sign-in of the agent does not work, or belongs to
//! another account than the grant (#1274: the machine follows the main computer's account; the
//! main host sends a grant only where the person did not switch that off):
//! - Claude Code: the main computer's current access token goes into a credential store of this
//!   service's own (`agent::claude_store`: on macOS a keychain item, on Linux and Windows a file
//!   readable only by the user), never into Claude Code's own login; the worker gets only the
//!   store's folder. Each renewed token the main computer sends replaces it there, and running
//!   workers take it up before their next request, so a worker outlives the token it started
//!   with. Only when the store could not be written the token goes to the worker as
//!   `CLAUDE_CODE_OAUTH_TOKEN`, which Claude Code reads once. Own sign-in dead means Claude Code says nobody is signed in,
//!   or its server refused the stored login in the last usage query; its account is
//!   `oauthAccount` in `.claude.json` (`agent::login::claude`). A worker starts with the token
//!   while at least [`CLAUDE_STORE_START_SECS`] are left (it takes the renewed one up from the
//!   store), without a store only while [`CLAUDE_START_SECS`] are left. With less, this
//!   machine's own sign-in stands in only when it is the main computer's account or the grant
//!   names none; a login of another account is never used for it (#1634): the start is refused
//!   until the renewed token arrives, and the main host lets it wait for that instead of
//!   counting a failed attempt (`SIGN_IN_RENEWING`, #1673).
//! - Codex: written into Codex's own `auth.json` when Codex says nobody is signed in here or the
//!   file there names another account (the own file is kept beside it and put back on revoke).
//!   Codex then reads it as its own login and cannot renew it (no refresh token).
//! - Gemini CLI (#1408): written into Gemini CLI's own `oauth_creds.json` when Gemini CLI shows
//!   its sign-in screen here (none, expired or revoked) or its active Google account is another
//!   than the grant's, and the Google sign-in is the method chosen here (or none is); the own
//!   file is kept beside it and put back on revoke. Gemini CLI renews the access token in it
//!   itself with the refresh token that came along; the main computer sends a new grant only for
//!   another sign-in there. Where no sign-in method was ever chosen there, the Google sign-in is
//!   chosen in its `settings.json` (`login_transfer::gemini_choose_google`), taken back on revoke.
//! - Antigravity: written into Antigravity's own keyring item here
//!   (`agent::antigravity_login::apply`) when no item is here, Antigravity says nobody is signed
//!   in, or the item names another account than the grant; the own item is kept beside it in
//!   the keyring and put back on revoke. Antigravity renews the access token in it itself with
//!   the refresh token that came along, as Gemini CLI does.
//!
//! Before a worker starts, its agent's sign-in is checked (cached for [`CHECK_TTL`]): a worker
//! that would only stop at a sign-in screen is refused with a reason the main host sorts as a
//! sign-in fault, so the issue goes to another machine at once.

use gitoodo_core::agent::AgentKind;
use gitoodo_core::agent::antigravity_login as antigravity;
use gitoodo_core::agent::claude_store::ClaudeStore;
use gitoodo_core::agent::login_transfer::{self as transfer, Grant, Held};
use gitoodo_core::orchestration::dispatch::satellite::SIGN_IN_RENEWING;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a sign-in check before a start stays valid.
pub const CHECK_TTL: Duration = Duration::from_secs(60);

/// A Claude Code worker starts with the main computer's access token only while this much is
/// left: the main computer renews it in the last five minutes and sends it on.
pub const CLAUDE_START_SECS: i64 = 600;

/// With the credential store a Claude Code worker starts with the main computer's access token
/// while this much is left: the renewed one replaces it in the store, and the running worker
/// takes it up before its next request (#1634).
pub const CLAUDE_STORE_START_SECS: i64 = 2 * transfer::CLAUDE_MIN_SEND_SECS;

/// Seconds since the epoch.
fn now_secs() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

#[derive(Default)]
struct Inner {
    claude: Option<Grant>,
    codex: Option<Grant>,
    gemini: Option<Grant>,
    antigravity: Option<Grant>,
    /// This machine's own Claude Code sign-in does not work (last word: usage query or check).
    claude_own_dead: bool,
    /// Last start check per agent: when, and whether it was signed out.
    checked: [Option<(Instant, bool)>; AgentKind::ALL.len()],
}

pub struct Logins {
    inner: Mutex<Inner>,
    /// Codex home (`CODEX_HOME`, else `~/.codex`); `None` without a home folder.
    codex_home: Option<PathBuf>,
    /// Gemini CLI home (`GEMINI_CLI_HOME/.gemini`, else `~/.gemini`); `None` without a home
    /// folder.
    gemini_home: Option<PathBuf>,
    /// Antigravity's folder (`~/.gemini/antigravity-cli`), where the marker of a transferred
    /// sign-in lies; `None` without a home folder.
    antigravity_home: Option<PathBuf>,
    /// Claude Code's `.claude.json`, which names its account; `None` without a home folder.
    claude_config: Option<PathBuf>,
    /// Where Claude Code workers read the main computer's token (`None`: no state folder;
    /// workers then get it in their environment).
    claude_store: Option<ClaudeStore>,
}

impl Default for Logins {
    fn default() -> Self {
        let mut logins = Self::new(transfer::codex_home());
        logins.claude_config = gitoodo_core::agent::claude_trust::config_file();
        logins.claude_store = ClaudeStore::in_state_dir();
        logins.gemini_home = transfer::gemini_home();
        logins.antigravity_home = antigravity::home();
        logins
    }
}

/// The place of `agent`'s last sign-in check in `Inner::checked`.
const fn slot(agent: AgentKind) -> usize {
    match agent {
        AgentKind::ClaudeCode => 0,
        AgentKind::Codex => 1,
        AgentKind::Gemini => 2,
        AgentKind::OpenCode => 3,
        AgentKind::Pi => 4,
        AgentKind::Acp => 5,
        AgentKind::Antigravity => 6,
    }
}

/// The reason a start is refused for: the main host sorts it as a sign-in fault
/// (`FaultKind::of`).
#[must_use]
pub fn signed_out_reason(agent: AgentKind) -> String {
    let (name, login) = match agent {
        AgentKind::ClaudeCode => ("Claude Code", "claude"),
        AgentKind::Codex => ("Codex", "codex login"),
        AgentKind::Gemini => ("Gemini CLI", "gemini"),
        AgentKind::OpenCode => ("OpenCode", "opencode auth login"),
        AgentKind::Pi => ("Pi", "pi"),
        AgentKind::Acp => ("The ACP agent", "its own login"),
        AgentKind::Antigravity => ("Antigravity", "agy"),
    };
    format!(
        "{name} is not signed in on this machine; transfer this computer's sign-in in Settings → \
         Worker machines, or sign in there with `{login}`."
    )
}

/// The reason a Claude Code start is refused for while the main computer's sign-in runs out and
/// this machine's own login belongs to another account (#1634): it is never used in its place.
/// The main host sends the renewed sign-in at once and lets the start wait for it (marked by
/// [`SIGN_IN_RENEWING`], #1673); an older main host sorts it as a sign-in fault.
#[must_use]
pub fn main_ending_reason() -> String {
    format!(
        "Claude Code is not signed in on this machine with the main computer's account: the \
         sign-in handed on from there runs out and {SIGN_IN_RENEWING}. This machine's own Claude \
         Code login belongs to another account and is not used for it. If this lasts, start \
         Claude Code once on the main computer so it renews its sign-in there."
    )
}

impl Logins {
    #[must_use]
    pub fn new(codex_home: Option<PathBuf>) -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            codex_home,
            gemini_home: None,
            antigravity_home: None,
            claude_config: None,
            claude_store: None,
        }
    }

    /// Empties the Claude Code store when it holds a sign-in: at the service's start (a file
    /// left by an ended or crashed run has no grant behind it any more; the main host sends the
    /// sign-in again) and at its end, after the workers were stopped (#1406).
    pub fn clear_store(&self) {
        if let Some(store) = &self.claude_store
            && store.is_set()
        {
            store.clear();
            tracing::info!(
                event = "satellite.login_store_cleared",
                agent = "claude",
                "the stored sign-in of the main computer was removed"
            );
        }
    }

    /// Puts the held Claude Code token into the store; `false` without a store or when it
    /// could not be written (logged).
    fn store_claude(&self, grant: &Grant) -> bool {
        let Some(store) = &self.claude_store else {
            return false;
        };
        match store.write(grant.secret.expose(), grant.expires_at) {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(event = "satellite.login_store_failed", agent = "claude", error = %error, "the main computer's sign-in could not be stored for the workers; they get it at their start only");
                false
            }
        }
    }

    /// The account of this machine's own Claude Code login (its fingerprint).
    fn own_claude(&self) -> Option<String> {
        self.claude_config
            .as_deref()
            .and_then(gitoodo_core::agent::login::claude)
    }

    /// Seconds a held Claude Code token must have left for a worker to start with it: with the
    /// store the running worker takes the renewed one up, without it the token must last.
    const fn claude_start_secs(&self) -> i64 {
        if self.claude_store.is_some() {
            CLAUDE_STORE_START_SECS
        } else {
            CLAUDE_START_SECS
        }
    }

    /// Whether Claude Code workers here use the held grant now: they follow it
    /// ([`Self::claude_follows`]) and it does not end soon.
    fn claude_uses(&self, inner: &Inner, now: i64) -> bool {
        let need = self.claude_start_secs();
        self.claude_follows(inner)
            && inner
                .claude
                .as_ref()
                .is_some_and(|g| g.left(now).is_none_or(|left| left >= need))
    }

    /// Whether this machine's own Claude Code login belongs to another account than the held
    /// grant (#1274): it never stands in for the grant (#1634), workers here work with the main
    /// computer's account or not at all.
    fn claude_other_account(&self, inner: &Inner) -> bool {
        inner
            .claude
            .as_ref()
            .and_then(|g| g.fingerprint.as_deref())
            .is_some_and(|fp| self.own_claude().as_deref() != Some(fp))
    }

    /// Whether the main computer's account counts for Claude Code here: workers use the grant,
    /// or wait for its renewal instead of using a login of another account.
    fn claude_main_account(&self, inner: &Inner, now: i64) -> bool {
        self.claude_uses(inner, now) || self.claude_other_account(inner)
    }

    /// Whether Claude Code workers here follow the held grant: the own sign-in does not work,
    /// or it belongs to another account than the grant (#1274). The main computer then sends
    /// each renewed token (`used` in the report).
    fn claude_follows(&self, inner: &Inner) -> bool {
        inner.claude.is_some() && (inner.claude_own_dead || self.claude_other_account(inner))
    }

    /// Whether Codex's login file here names another account than the held grant: the grant
    /// goes in (#1274). A file Codex cannot be read from (none, an API key) is "signed out", up
    /// to Codex's own word.
    fn codex_other_account(&self, grant: &Grant) -> bool {
        let Some(fp) = grant.fingerprint.as_deref() else {
            return false;
        };
        let Some(home) = self.codex_home.as_deref() else {
            return false;
        };
        gitoodo_core::agent::login::codex(home).is_some_and(|own| own != fp)
    }

    /// Whether Codex's ChatGPT sign-in here can no longer go on by itself: its access token
    /// ended (#1045). Codex then renews it with its refresh token; a copy of another computer's
    /// login whose refresh token was rotated there since never can, and Codex waits at its
    /// sign-in screen while `codex login status` still says signed in.
    #[must_use]
    pub fn codex_stale(&self) -> bool {
        self.codex_home
            .as_deref()
            .is_some_and(|home| transfer::codex_access_ended(home, now_secs()))
    }

    /// Writes the held Codex grant when the login file names another account. `true` when it
    /// was written.
    pub fn codex_follow(&self) -> bool {
        let follow = self
            .lock()
            .codex
            .as_ref()
            .is_some_and(|g| self.codex_other_account(g));
        follow && self.codex_signed_out()
    }

    /// Whether the held Gemini CLI grant is the sign-in in Gemini CLI's login file here.
    fn gemini_in_use(&self, inner: &Inner) -> bool {
        let (Some(grant), Some(home)) = (inner.gemini.as_ref(), self.gemini_home.as_deref()) else {
            return false;
        };
        transfer::gemini_marked_stamp(home).as_deref() == Some(grant.stamp.as_str())
    }

    /// Whether Gemini CLI here reads its Google sign-in from its login file: the method chosen
    /// in its settings is that one, or none is. Another one (an API key) is never replaced.
    fn gemini_takes_file(&self) -> bool {
        self.gemini_home.as_deref().is_some_and(|home| {
            transfer::gemini_google_sign_in(transfer::gemini_auth_type(home).as_deref())
        })
    }

    /// Whether Gemini CLI's active account here is another than the held grant's (#1274).
    fn gemini_other_account(&self, grant: &Grant) -> bool {
        let (Some(fp), Some(home)) = (grant.fingerprint.as_deref(), self.gemini_home.as_deref())
        else {
            return false;
        };
        gitoodo_core::agent::login::gemini(home).is_some_and(|own| own != fp)
    }

    /// Writes the held Gemini CLI grant into Gemini CLI's login file here (Gemini CLI said it is
    /// signed out, or works with another account). `true` when it was written.
    fn gemini_write(&self) -> bool {
        let inner = self.lock();
        let (Some(grant), Some(home)) = (inner.gemini.as_ref(), self.gemini_home.as_deref()) else {
            return false;
        };
        if !self.gemini_takes_file() {
            return false;
        }
        match transfer::apply_gemini(home, grant) {
            Ok(written) => {
                if written {
                    tracing::info!(event = "satellite.login_used", agent = "gemini", stamp = %grant.stamp, "Gemini CLI uses the main computer's sign-in");
                }
                written
            }
            Err(error) => {
                tracing::warn!(event = "satellite.login_failed", agent = "gemini", error = %error, "transferred sign-in not written");
                false
            }
        }
    }

    /// Writes the held Gemini CLI grant when Gemini CLI's active account here is another one.
    /// `true` when it was written.
    pub fn gemini_follow(&self) -> bool {
        let follow = self
            .lock()
            .gemini
            .as_ref()
            .is_some_and(|g| self.gemini_other_account(g));
        follow && self.gemini_write()
    }

    /// The effective account of `agent` here, as the usage report names it: the grant's while
    /// workers use it, else the own login's (#1274).
    #[must_use]
    pub fn effective_login(&self, agent: AgentKind) -> Option<String> {
        match agent {
            AgentKind::ClaudeCode => {
                let inner = self.lock();
                if self.claude_main_account(&inner, now_secs()) {
                    inner.claude.as_ref().and_then(|g| g.fingerprint.clone())
                } else {
                    self.own_claude()
                }
            }
            AgentKind::Codex => self
                .codex_home
                .as_deref()
                .and_then(gitoodo_core::agent::login::codex),
            AgentKind::Gemini => {
                let inner = self.lock();
                if self.gemini_in_use(&inner) {
                    inner.gemini.as_ref().and_then(|g| g.fingerprint.clone())
                } else {
                    self.gemini_home
                        .as_deref()
                        .and_then(gitoodo_core::agent::login::gemini)
                }
            }
            AgentKind::Antigravity => {
                let inner = self.lock();
                if self.antigravity_in_use(&inner) {
                    inner
                        .antigravity
                        .as_ref()
                        .and_then(|g| g.fingerprint.clone())
                } else {
                    antigravity::fingerprint()
                }
            }
            // No login Gitoodo reads or hands on (#1821).
            AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp => None,
        }
    }

    /// Whether Antigravity here works with the held grant now (its stamp is the marker's).
    fn antigravity_in_use(&self, inner: &Inner) -> bool {
        let marked = self
            .antigravity_home
            .as_deref()
            .and_then(antigravity::marked_stamp);
        inner
            .antigravity
            .as_ref()
            .is_some_and(|g| marked.as_deref() == Some(g.stamp.as_str()))
    }

    /// Whether Antigravity's account here is another than the held grant's (#1274).
    fn antigravity_other_account(grant: &Grant) -> bool {
        let Some(fp) = grant.fingerprint.as_deref() else {
            return false;
        };
        antigravity::fingerprint().is_some_and(|own| own != fp)
    }

    /// Writes the held Antigravity grant into Antigravity's keyring item here (it is signed out,
    /// has no item or works with another account). `true` when it was written.
    fn antigravity_write(&self) -> bool {
        let inner = self.lock();
        let (Some(grant), Some(home)) =
            (inner.antigravity.as_ref(), self.antigravity_home.as_deref())
        else {
            return false;
        };
        match antigravity::apply(home, grant) {
            Ok(written) => {
                if written {
                    tracing::info!(event = "satellite.login_used", agent = "antigravity", stamp = %grant.stamp, "Antigravity uses the main computer's sign-in");
                }
                written
            }
            Err(error) => {
                tracing::warn!(event = "satellite.login_failed", agent = "antigravity", error = %error, "transferred sign-in not written");
                false
            }
        }
    }

    /// Antigravity says nobody is signed in here: writes the held grant, if any. `true` when it
    /// was written (the next query reads the transferred sign-in).
    pub fn antigravity_signed_out(&self) -> bool {
        self.lock().checked[slot(AgentKind::Antigravity)] = None;
        self.antigravity_write()
    }

    /// Writes the held Antigravity grant when Antigravity here has no sign-in item or one of
    /// another account. `true` when it was written.
    pub fn antigravity_follow(&self) -> bool {
        let follow = self
            .lock()
            .antigravity
            .as_ref()
            .is_some_and(|g| !antigravity::has_item() || Self::antigravity_other_account(g));
        follow && self.antigravity_write()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes the main host's grants and revocations (`Request::Logins`). A Codex or Gemini CLI
    /// grant replaces a transferred login already written here, or one of another account, at
    /// once; otherwise it waits until the agent says nobody is signed in here.
    ///
    /// # Errors
    /// A Codex or Gemini CLI file could not be written or removed; the text names no value.
    pub fn receive(&self, grants: Vec<Grant>, revoke: &[AgentKind]) -> Result<(), String> {
        let mut inner = self.lock();
        for agent in revoke {
            match agent {
                // Never handed on (#1821): nothing to remove.
                AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp => continue,
                AgentKind::ClaudeCode => {
                    inner.claude = None;
                    if let Some(store) = &self.claude_store {
                        store.clear();
                    }
                }
                AgentKind::Codex => {
                    inner.codex = None;
                    if let Some(home) = &self.codex_home {
                        transfer::remove_codex(home)?;
                    }
                }
                AgentKind::Gemini => {
                    inner.gemini = None;
                    if let Some(home) = &self.gemini_home {
                        transfer::remove_gemini(home)?;
                    }
                }
                AgentKind::Antigravity => {
                    inner.antigravity = None;
                    if let Some(home) = &self.antigravity_home {
                        antigravity::remove(home)?;
                    }
                }
            }
            inner.checked[slot(*agent)] = None;
            tracing::info!(event = "satellite.login_revoked", agent = ?agent, "transferred sign-in removed");
        }
        for grant in grants {
            let agent = grant.agent;
            tracing::info!(event = "satellite.login_received", agent = ?agent, stamp = %grant.stamp, "sign-in of the main computer received");
            match agent {
                AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp => continue,
                AgentKind::ClaudeCode => {
                    // Running workers that read the store take the renewed token up.
                    if self.claude_store.as_ref().is_some_and(ClaudeStore::is_set) {
                        self.store_claude(&grant);
                    }
                    inner.claude = Some(grant);
                }
                AgentKind::Codex => {
                    // In place of a transferred one, of a login of another account, or of one
                    // whose access token ended (#1045).
                    if let Some(home) = &self.codex_home
                        && (transfer::marked_stamp(home).is_some()
                            || self.codex_other_account(&grant)
                            || self.codex_stale())
                    {
                        transfer::apply_codex(home, &grant)?;
                    }
                    inner.codex = Some(grant);
                }
                AgentKind::Gemini => {
                    if let Some(home) = &self.gemini_home
                        && self.gemini_takes_file()
                        && (transfer::gemini_marked_stamp(home).is_some()
                            || self.gemini_other_account(&grant))
                    {
                        transfer::apply_gemini(home, &grant)?;
                    }
                    inner.gemini = Some(grant);
                }
                AgentKind::Antigravity => {
                    // In place of a transferred one, of one of another account, or where
                    // Antigravity keeps no sign-in at all; else once it says it is signed out.
                    if let Some(home) = &self.antigravity_home
                        && (antigravity::marked_stamp(home).is_some()
                            || !antigravity::has_item()
                            || Self::antigravity_other_account(&grant))
                    {
                        antigravity::apply(home, &grant)?;
                    }
                    inner.antigravity = Some(grant);
                }
            }
            inner.checked[slot(agent)] = None;
        }
        Ok(())
    }

    /// The transferred sign-ins held here, by stamp, and whether workers use them now.
    #[must_use]
    pub fn held(&self) -> Vec<Held> {
        let inner = self.lock();
        let mut out = Vec::new();
        if let Some(grant) = &inner.claude {
            out.push(Held {
                agent: AgentKind::ClaudeCode,
                stamp: grant.stamp.clone(),
                used: self.claude_follows(&inner),
            });
        }
        if let Some(grant) = &inner.codex {
            let marked = self.codex_home.as_deref().and_then(transfer::marked_stamp);
            out.push(Held {
                agent: AgentKind::Codex,
                stamp: grant.stamp.clone(),
                used: marked.as_deref() == Some(grant.stamp.as_str()),
            });
        }
        if let Some(grant) = &inner.gemini {
            out.push(Held {
                agent: AgentKind::Gemini,
                stamp: grant.stamp.clone(),
                used: self.gemini_in_use(&inner),
            });
        }
        if let Some(grant) = &inner.antigravity {
            out.push(Held {
                agent: AgentKind::Antigravity,
                stamp: grant.stamp.clone(),
                used: self.antigravity_in_use(&inner),
            });
        }
        out
    }

    /// What the usage query found about this machine's own Claude Code sign-in: `Some(true)`
    /// dead, `Some(false)` working, `None` unknown (kept).
    pub fn note_claude_own(&self, dead: Option<bool>) {
        if let Some(dead) = dead {
            self.lock().claude_own_dead = dead;
        }
    }

    /// The fingerprint of the main computer's Claude Code sign-in while workers here use it (or
    /// wait for its renewal instead of using another account): the report names it, so these
    /// workers count against the main computer's usage figures. `None` while this machine's own
    /// sign-in is used or none is held.
    #[must_use]
    pub fn claude_in_use(&self) -> Option<Option<String>> {
        let inner = self.lock();
        if !self.claude_main_account(&inner, now_secs()) {
            return None;
        }
        inner.claude.as_ref().map(|g| g.fingerprint.clone())
    }

    /// Codex says nobody is signed in here: writes the held Codex grant, if any. `true` when
    /// it was written (the next query reads the transferred sign-in).
    pub fn codex_signed_out(&self) -> bool {
        let inner = self.lock();
        let (Some(grant), Some(home)) = (inner.codex.as_ref(), self.codex_home.as_deref()) else {
            return false;
        };
        match transfer::apply_codex(home, grant) {
            Ok(written) => {
                if written {
                    tracing::info!(event = "satellite.login_used", agent = "codex", stamp = %grant.stamp, "Codex uses the main computer's sign-in");
                }
                written
            }
            Err(error) => {
                tracing::warn!(event = "satellite.login_failed", agent = "codex", error = %error, "transferred sign-in not written");
                false
            }
        }
    }

    /// Whether Gemini CLI is signed out here for the usage report: the last start check while
    /// it is younger than `max_age`, else a new check ([`check`]); Gemini CLI is a program of
    /// its own to start, so the report asks it at most that often. Signed out with a grant of
    /// the main computer that is not written yet: it is written and Gemini CLI asked again.
    pub async fn gemini_signed_out(&self, program: Option<&Path>, max_age: Duration) -> bool {
        let slot = slot(AgentKind::Gemini);
        if let Some((_, out)) = self.lock().checked[slot].filter(|(at, _)| at.elapsed() < max_age) {
            return out;
        }
        self.gemini_follow();
        let mut out = check(AgentKind::Gemini, program).await;
        if out && self.gemini_write() {
            out = check(AgentKind::Gemini, program).await;
        }
        self.lock().checked[slot] = Some((Instant::now(), out));
        out
    }

    /// The sign-in check before a worker of `agent` starts (`program`: the agent's CLI here).
    /// `Ok` with the variables the worker gets in addition; `Err` with the reason to refuse.
    ///
    /// # Errors
    /// The agent is not signed in here and no transferred sign-in stands in.
    pub async fn before_start(
        &self,
        agent: AgentKind,
        program: Option<&Path>,
    ) -> Result<Vec<(String, String)>, String> {
        if !agent.reports_usage() {
            // OpenCode, Pi (#1821): no sign-in to check; a provider that wants one says so in
            // the worker's first answer.
            return Ok(Vec::new());
        }
        let fresh = self.lock().checked[slot(agent)]
            .filter(|(at, _)| at.elapsed() < CHECK_TTL)
            .map(|(_, out)| out);
        if agent == AgentKind::Gemini && fresh.is_none() {
            self.gemini_follow();
        }
        if agent == AgentKind::Antigravity && fresh.is_none() {
            self.antigravity_follow();
        }
        let signed_out = match fresh {
            Some(out) => out,
            None => {
                let out = check(agent, program).await;
                self.lock().checked[slot(agent)] = Some((Instant::now(), out));
                out
            }
        };
        // Codex that cannot renew its ended access token waits at its sign-in screen (#1045);
        // its own check still says signed in. The query above renewed it if it could.
        let signed_out = signed_out || (agent == AgentKind::Codex && self.codex_stale());
        match agent {
            AgentKind::ClaudeCode => {
                let mut inner = self.lock();
                if signed_out {
                    inner.claude_own_dead = true;
                }
                let now = now_secs();
                let usable = self.claude_uses(&inner, now);
                if usable && let Some(grant) = inner.claude.as_ref() {
                    if self.store_claude(grant)
                        && let Some(store) = &self.claude_store
                    {
                        return Ok(store.env());
                    }
                    // Only in the environment: Claude Code reads it once, so it must last.
                    if grant.left(now).is_none_or(|left| left >= CLAUDE_START_SECS) {
                        return Ok(vec![(
                            transfer::CLAUDE_TOKEN_ENV.to_owned(),
                            grant.secret.expose().to_owned(),
                        )]);
                    }
                }
                if !self.claude_follows(&inner) {
                    return if inner.claude_own_dead {
                        Err(signed_out_reason(agent))
                    } else {
                        Ok(Vec::new())
                    };
                }
                // The main computer's sign-in ends before the renewed one came. A login of
                // another account never stands in (#1634): the worker would stay with it.
                if self.claude_other_account(&inner) {
                    tracing::info!(
                        event = "satellite.login_ending",
                        agent = "claude",
                        "the main computer's sign-in ends soon; no worker starts until the \
                         renewed one arrives, this machine's own login is another account"
                    );
                    return Err(main_ending_reason());
                }
                tracing::info!(
                    event = "satellite.login_ending",
                    agent = "claude",
                    "the main computer's sign-in ends soon; this machine's own is used until \
                     the renewed one arrives"
                );
                if inner.claude_own_dead {
                    Err(signed_out_reason(agent))
                } else {
                    Ok(Vec::new())
                }
            }
            AgentKind::Codex if !signed_out => {
                self.codex_follow();
                Ok(Vec::new())
            }
            AgentKind::Codex => {
                if self.codex_signed_out() && !check(agent, program).await && !self.codex_stale() {
                    self.lock().checked[slot(agent)] = Some((Instant::now(), false));
                    Ok(Vec::new())
                } else {
                    Err(signed_out_reason(agent))
                }
            }
            AgentKind::Gemini if !signed_out => Ok(Vec::new()),
            AgentKind::Gemini => {
                // Signed out (none, expired, revoked): the main computer's sign-in, when one
                // came that is not written yet, and Gemini CLI asked again with it.
                if self.gemini_write() && !check(agent, program).await {
                    self.lock().checked[slot(agent)] = Some((Instant::now(), false));
                    Ok(Vec::new())
                } else {
                    Err(signed_out_reason(agent))
                }
            }
            AgentKind::Antigravity if !signed_out => Ok(Vec::new()),
            AgentKind::Antigravity => {
                // Signed out: the main computer's sign-in, when one came that is not written
                // yet, and Antigravity asked again with it.
                if self.antigravity_write() && !check(agent, program).await {
                    self.lock().checked[slot(agent)] = Some((Instant::now(), false));
                    Ok(Vec::new())
                } else {
                    Err(signed_out_reason(agent))
                }
            }
            AgentKind::OpenCode | AgentKind::Pi | AgentKind::Acp => Ok(Vec::new()),
        }
    }
}

/// Whether `agent` says nobody is signed in here (or its sign-in no longer works), on its own
/// word; an answer it cannot give is "signed in", so an outage never holds a worker back.
async fn check(agent: AgentKind, program: Option<&Path>) -> bool {
    match (agent, program) {
        (AgentKind::ClaudeCode, Some(program)) => {
            gitoodo_core::agent::login::claude_signed_out(program).await
        }
        (AgentKind::Codex, Some(program)) => matches!(
            gitoodo_core::codex_usage::fetch(program).await,
            Err(gitoodo_core::codex_usage::Error::SignedOut)
        ),
        // A Google account login, which Google no longer serves for Gemini CLI, counts as none.
        (AgentKind::Gemini, Some(program)) => {
            gitoodo_core::agent::detect::home_dir()
                .is_some_and(|home| gitoodo_core::agent::login::gemini_subscription_login(&home))
                || gitoodo_core::agent::login::gemini_check(program).await
        }
        (AgentKind::Gemini, None) => gitoodo_core::agent::login::gemini_signed_out(),
        (AgentKind::Antigravity, Some(program)) => matches!(
            gitoodo_core::agent::login::antigravity_check(program).await,
            gitoodo_core::agent::login::AntigravityLogin::SignedOut
        ),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::agent::login_transfer::Secret;

    const TOKEN: &str = concat!(
        "sk",
        "-ant-oat01-FAKEfakeFAKEfakeFAKEfakeFAKEfake0123456789"
    );

    fn claude_grant() -> Grant {
        Grant::new(
            AgentKind::ClaudeCode,
            Secret::new(TOKEN),
            Some("abcdef012345".into()),
        )
    }

    /// A `.claude.json` naming one account; returns its fingerprint.
    fn claude_signed_in(dir: &Path, account: &str) -> String {
        let file = dir.join(".claude.json");
        std::fs::write(
            &file,
            serde_json::json!({"oauthAccount": {"accountUuid": account,
                "organizationUuid": "org-1", "emailAddress": "someone@example.com"}})
            .to_string(),
        )
        .unwrap();
        gitoodo_core::agent::login::claude(&file).unwrap()
    }

    /// Codex's `auth.json` of one user; returns its fingerprint.
    fn codex_signed_in(home: &Path, user: &str) -> String {
        use base64::Engine as _;
        let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(serde_json::json!({ "sub": user }).to_string());
        std::fs::write(
            home.join("auth.json"),
            serde_json::json!({"tokens": {"account_id": "ws-1",
                "id_token": format!("x.{payload}.y"), "access_token": "own-secret"}})
            .to_string(),
        )
        .unwrap();
        gitoodo_core::agent::login::codex(home).unwrap()
    }

    /// The Claude Code token reaches a worker only while this machine's own sign-in is dead (it
    /// is the grant's account here), and a revoke takes it away.
    #[tokio::test]
    async fn claude_token_only_while_the_own_sign_in_is_dead() {
        let dir = tempfile::tempdir().unwrap();
        let mut logins = Logins::new(None);
        logins.claude_config = Some(dir.path().join(".claude.json"));
        let own = claude_signed_in(dir.path(), "acct-same");
        let claude_grant =
            || Grant::new(AgentKind::ClaudeCode, Secret::new(TOKEN), Some(own.clone()));
        logins.receive(vec![claude_grant()], &[]).unwrap();
        // A program that cannot run is unknown: the own sign-in counts as working.
        let missing = Path::new("/nonexistent/claude");
        assert_eq!(
            logins
                .before_start(AgentKind::ClaudeCode, Some(missing))
                .await,
            Ok(Vec::new())
        );
        assert_eq!(logins.claude_in_use(), None);
        assert!(!logins.held()[0].used);
        logins.note_claude_own(Some(true));
        let env = logins
            .before_start(AgentKind::ClaudeCode, Some(missing))
            .await
            .unwrap();
        assert_eq!(
            env,
            vec![(transfer::CLAUDE_TOKEN_ENV.to_owned(), TOKEN.to_owned())]
        );
        assert_eq!(logins.claude_in_use(), Some(Some(own.clone())));
        assert!(logins.held()[0].used);
        logins
            .receive(Vec::new(), &[AgentKind::ClaudeCode])
            .unwrap();
        let refused = logins
            .before_start(AgentKind::ClaudeCode, Some(missing))
            .await
            .unwrap_err();
        assert_eq!(
            gitoodo_core::orchestration::dispatch::fault::FaultKind::of(&refused),
            gitoodo_core::orchestration::dispatch::fault::FaultKind::AgentLogin
        );
        assert!(logins.held().is_empty());
        // The own sign-in back: the token is no longer used.
        logins.receive(vec![claude_grant()], &[]).unwrap();
        logins.note_claude_own(Some(false));
        assert_eq!(logins.claude_in_use(), None);
    }

    /// #1634: a token about to end starts no worker, and this machine's own login of another
    /// account never stands in for it (the worker would stay with that account and its limit):
    /// the start is refused as a sign-in fault, the report keeps naming the main computer's
    /// account and the grant stays used, so the renewed one comes and is used at once.
    #[tokio::test]
    async fn an_ending_claude_token_never_falls_back_to_another_account() {
        use gitoodo_core::orchestration::dispatch::fault::FaultKind;
        let dir = tempfile::tempdir().unwrap();
        let mut logins = Logins::new(None);
        logins.claude_config = Some(dir.path().join(".claude.json"));
        claude_signed_in(dir.path(), "acct-own");
        let main = gitoodo_core::agent::login::claude_account("acct-main", "org-1");
        let now = now_secs();
        let ending = Grant::new(AgentKind::ClaudeCode, Secret::new(TOKEN), main.clone())
            .ending(now + CLAUDE_START_SECS / 2);
        logins.receive(vec![ending], &[]).unwrap();
        let missing = Path::new("/nonexistent/claude");
        let refused = logins
            .before_start(AgentKind::ClaudeCode, Some(missing))
            .await
            .unwrap_err();
        assert_eq!(refused, main_ending_reason());
        assert_eq!(FaultKind::of(&refused), FaultKind::AgentLogin, "{refused}");
        assert!(!refused.contains(TOKEN));
        assert_eq!(logins.claude_in_use(), Some(main.clone()));
        assert_eq!(logins.effective_login(AgentKind::ClaudeCode), main);
        assert!(logins.held()[0].used, "the renewed token is still sent");
        // Ended altogether: the same.
        let ended = Grant::new(
            AgentKind::ClaudeCode,
            Secret::new(format!("{TOKEN}e")),
            main.clone(),
        )
        .ending(now - 60);
        logins.receive(vec![ended], &[]).unwrap();
        assert_eq!(
            logins
                .before_start(AgentKind::ClaudeCode, Some(missing))
                .await,
            Err(main_ending_reason())
        );
        // The renewed token arrives: used again.
        let renewed = Grant::new(
            AgentKind::ClaudeCode,
            Secret::new(format!("{TOKEN}x")),
            main,
        )
        .ending(now + 8 * 3600);
        logins.receive(vec![renewed], &[]).unwrap();
        let env = logins
            .before_start(AgentKind::ClaudeCode, Some(missing))
            .await
            .unwrap();
        assert_eq!(env[0].1, format!("{TOKEN}x"));
    }

    /// An ending token of the machine's own account (it stands in only after its own sign-in
    /// was found dead) or of an unknown account: the own sign-in serves while it works, else the
    /// start is refused; never started with the old token.
    #[tokio::test]
    async fn an_ending_claude_token_of_the_own_account_falls_back_while_it_works() {
        let dir = tempfile::tempdir().unwrap();
        let mut logins = Logins::new(None);
        logins.claude_config = Some(dir.path().join(".claude.json"));
        let own = claude_signed_in(dir.path(), "acct-same");
        let now = now_secs();
        let missing = Path::new("/nonexistent/claude");
        for fingerprint in [Some(own.clone()), None] {
            let ending = Grant::new(AgentKind::ClaudeCode, Secret::new(TOKEN), fingerprint)
                .ending(now + CLAUDE_START_SECS / 2);
            logins.receive(vec![ending], &[]).unwrap();
            logins.note_claude_own(Some(false));
            assert_eq!(
                logins
                    .before_start(AgentKind::ClaudeCode, Some(missing))
                    .await,
                Ok(Vec::new()),
                "the own (working) sign-in, not the ending token"
            );
            assert_eq!(logins.claude_in_use(), None);
            logins.note_claude_own(Some(true));
            let refused = logins
                .before_start(AgentKind::ClaudeCode, Some(missing))
                .await
                .unwrap_err();
            assert_eq!(refused, signed_out_reason(AgentKind::ClaudeCode));
            assert!(logins.held()[0].used, "the renewed token is still sent");
        }
    }

    /// #1634: with the store a token with a few minutes left still starts a worker (the renewed
    /// one replaces it there before it ends); only in its last two minutes it does not.
    #[tokio::test]
    async fn with_the_store_a_token_ending_in_minutes_still_starts_a_worker() {
        let dir = tempfile::tempdir().unwrap();
        let mut logins = Logins::new(None);
        logins.claude_config = Some(dir.path().join(".claude.json"));
        claude_signed_in(dir.path(), "acct-own");
        logins.claude_store = ClaudeStore::file_only(dir.path().join("store"));
        let main = gitoodo_core::agent::login::claude_account("acct-main", "org-1");
        let now = now_secs();
        let missing = Path::new("/nonexistent/claude");
        let soon = Grant::new(AgentKind::ClaudeCode, Secret::new(TOKEN), main.clone())
            .ending(now + CLAUDE_START_SECS / 2);
        logins.receive(vec![soon], &[]).unwrap();
        let env = logins
            .before_start(AgentKind::ClaudeCode, Some(missing))
            .await
            .unwrap();
        assert_eq!(env[0].0, gitoodo_core::agent::claude_store::STORE_ENV);
        let last = Grant::new(
            AgentKind::ClaudeCode,
            Secret::new(format!("{TOKEN}l")),
            main,
        )
        .ending(now + CLAUDE_STORE_START_SECS / 2);
        logins.receive(vec![last], &[]).unwrap();
        assert_eq!(
            logins
                .before_start(AgentKind::ClaudeCode, Some(missing))
                .await,
            Err(main_ending_reason())
        );
    }

    /// With a store, a worker gets only its folder, never the token; each renewed token
    /// replaces the one in the store (running workers read it before their next request), and a
    /// revoke empties it.
    #[tokio::test]
    async fn running_workers_follow_each_renewed_token_through_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let mut logins = Logins::new(None);
        logins.claude_config = Some(dir.path().join(".claude.json"));
        let store = ClaudeStore::file_only(dir.path().join("store")).unwrap();
        let file = store.dir().join(".credentials.json");
        logins.claude_store = Some(store);
        logins.note_claude_own(Some(true));
        let now = now_secs();
        let grant = |token: String| {
            Grant::new(AgentKind::ClaudeCode, Secret::new(token), None).ending(now + 3600)
        };
        logins
            .receive(vec![grant(format!("{TOKEN}A"))], &[])
            .unwrap();
        assert!(!file.exists(), "nothing stored before a worker needs it");
        let missing = Path::new("/nonexistent/claude");
        let env = logins
            .before_start(AgentKind::ClaudeCode, Some(missing))
            .await
            .unwrap();
        assert_eq!(env[0].0, gitoodo_core::agent::claude_store::STORE_ENV);
        assert!(
            env.iter()
                .all(|(k, v)| !v.contains(TOKEN) && k != transfer::CLAUDE_TOKEN_ENV),
            "only the folder reaches the worker"
        );
        let stored = std::fs::read_to_string(&file).unwrap();
        assert!(stored.contains(&format!("{TOKEN}A")) && !stored.contains("refresh"));
        // The main computer renewed: the store holds the new token at once, before any start.
        logins
            .receive(vec![grant(format!("{TOKEN}B"))], &[])
            .unwrap();
        let stored = std::fs::read_to_string(&file).unwrap();
        assert!(stored.contains(&format!("{TOKEN}B")) && !stored.contains(&format!("{TOKEN}A")));
        // Taken back: emptied.
        logins
            .receive(Vec::new(), &[AgentKind::ClaudeCode])
            .unwrap();
        assert!(!file.exists());
        // A file left behind (a run that ended or crashed) goes at the next start or end.
        logins
            .receive(vec![grant(format!("{TOKEN}C"))], &[])
            .unwrap();
        logins
            .before_start(AgentKind::ClaudeCode, Some(missing))
            .await
            .unwrap();
        assert!(file.exists());
        logins.clear_store();
        assert!(!file.exists());
        logins.clear_store();
    }

    /// A Codex grant waits until Codex says nobody is signed in, then replaces the login file
    /// and keeps the own one; a revoke puts the own one back.
    #[test]
    fn codex_grant_is_written_when_signed_out_and_removed_on_revoke() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_path_buf();
        std::fs::write(home.join("auth.json"), "own-dead-login").unwrap();
        let logins = Logins::new(Some(home.clone()));
        let grant = Grant::new(AgentKind::Codex, Secret::new("{\"worker\":1}"), None);
        logins.receive(vec![grant.clone()], &[]).unwrap();
        assert_eq!(
            std::fs::read_to_string(home.join("auth.json")).unwrap(),
            "own-dead-login",
            "not before Codex says it is signed out"
        );
        assert!(!logins.held()[0].used);
        assert!(logins.codex_signed_out());
        assert!(logins.held()[0].used);
        assert_eq!(
            std::fs::read_to_string(home.join("auth.json")).unwrap(),
            "{\"worker\":1}"
        );
        // A newer grant replaces the written one at once.
        let next = Grant::new(AgentKind::Codex, Secret::new("{\"worker\":2}"), None);
        logins.receive(vec![next], &[]).unwrap();
        assert_eq!(
            std::fs::read_to_string(home.join("auth.json")).unwrap(),
            "{\"worker\":2}"
        );
        logins.receive(Vec::new(), &[AgentKind::Codex]).unwrap();
        assert_eq!(
            std::fs::read_to_string(home.join("auth.json")).unwrap(),
            "own-dead-login"
        );
        assert!(logins.held().is_empty());
    }

    /// #1045: a stale copy of the main computer's own Codex login (same account, access token
    /// ended, its refresh token rotated there since) reads as signed in to Codex, yet Codex
    /// waits at its sign-in screen. No worker starts on it; the grant replaces it at once.
    #[tokio::test]
    async fn a_stale_codex_login_is_signed_out_and_replaced_by_the_grant() {
        use base64::Engine as _;
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_path_buf();
        let jwt = |claims: serde_json::Value| {
            let payload =
                base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(claims.to_string());
            format!("x.{payload}.y")
        };
        let ended = now_secs() - 3600;
        std::fs::write(
            home.join("auth.json"),
            serde_json::json!({"auth_mode": "chatgpt", "tokens": {"account_id": "ws-1",
                "id_token": jwt(serde_json::json!({"sub": "u-1"})),
                "access_token": jwt(serde_json::json!({"exp": ended})),
                "refresh_token": "rotated-elsewhere"}})
            .to_string(),
        )
        .unwrap();
        let logins = Logins::new(Some(home.clone()));
        assert!(logins.codex_stale());
        // No program to ask: only the ended token speaks; without a grant nothing starts.
        assert!(logins.before_start(AgentKind::Codex, None).await.is_err());
        let same = gitoodo_core::agent::login::codex(&home);
        let grant = Grant::new(AgentKind::Codex, Secret::new("{\"worker\":1}"), same);
        logins.receive(vec![grant], &[]).unwrap();
        assert_eq!(
            std::fs::read_to_string(home.join("auth.json")).unwrap(),
            "{\"worker\":1}",
            "the same account, but ended: replaced at once"
        );
        assert!(!logins.codex_stale());
        assert!(logins.before_start(AgentKind::Codex, None).await.is_ok());
    }

    /// #1274: this machine signed in with another Claude Code account than the main computer's
    /// works with the main computer's (env only, its own file untouched), and the report names
    /// that account; once its own login is the main computer's account again, its own is used.
    #[tokio::test]
    async fn claude_follows_the_main_computers_account() {
        let dir = tempfile::tempdir().unwrap();
        let mut logins = Logins::new(None);
        logins.claude_config = Some(dir.path().join(".claude.json"));
        let main = claude_signed_in(dir.path(), "acct-main");
        let own = claude_signed_in(dir.path(), "acct-old");
        assert_ne!(main, own);
        assert_eq!(
            logins.effective_login(AgentKind::ClaudeCode),
            Some(own.clone())
        );
        let grant = Grant::new(
            AgentKind::ClaudeCode,
            Secret::new(TOKEN),
            Some(main.clone()),
        );
        logins.receive(vec![grant], &[]).unwrap();
        let missing = Path::new("/nonexistent/claude");
        let env = logins
            .before_start(AgentKind::ClaudeCode, Some(missing))
            .await
            .unwrap();
        assert_eq!(env[0].0, transfer::CLAUDE_TOKEN_ENV);
        assert!(logins.held()[0].used);
        assert_eq!(
            logins.effective_login(AgentKind::ClaudeCode),
            Some(main.clone())
        );
        let file = std::fs::read_to_string(dir.path().join(".claude.json")).unwrap();
        assert!(
            file.contains("acct-old") && !file.contains(TOKEN),
            "own file untouched"
        );
        claude_signed_in(dir.path(), "acct-main");
        assert_eq!(
            logins
                .before_start(AgentKind::ClaudeCode, Some(missing))
                .await,
            Ok(Vec::new()),
            "same account: its own login serves"
        );
        assert_eq!(logins.claude_in_use(), None);
        assert_eq!(logins.effective_login(AgentKind::ClaudeCode), Some(main));
    }

    /// #1274: Codex signed in here with another account takes the main computer's grant at once
    /// (its own file kept beside it), reports that account, and gets its own back on revoke. A
    /// grant of the same account leaves the own file alone.
    #[test]
    fn codex_follows_the_main_computers_account_and_restores_on_revoke() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_path_buf();
        let main_home = tempfile::tempdir().unwrap();
        let main = codex_signed_in(main_home.path(), "user-a");
        let main_file = std::fs::read_to_string(main_home.path().join("auth.json")).unwrap();
        let own = codex_signed_in(&home, "user-b");
        let own_file = std::fs::read_to_string(home.join("auth.json")).unwrap();
        assert_ne!(main, own);
        let logins = Logins::new(Some(home.clone()));
        let same = Grant::new(
            AgentKind::Codex,
            Secret::new(own_file.clone()),
            Some(own.clone()),
        );
        logins.receive(vec![same], &[]).unwrap();
        assert!(!logins.codex_follow(), "same account: nothing written");
        assert!(!logins.held()[0].used);
        let grant = Grant::new(
            AgentKind::Codex,
            Secret::new(main_file.clone()),
            Some(main.clone()),
        );
        logins.receive(vec![grant], &[]).unwrap();
        assert_eq!(
            std::fs::read_to_string(home.join("auth.json")).unwrap(),
            main_file
        );
        assert!(logins.held()[0].used);
        assert_eq!(logins.effective_login(AgentKind::Codex), Some(main));
        assert!(!logins.codex_follow(), "followed already");
        logins.receive(Vec::new(), &[AgentKind::Codex]).unwrap();
        assert_eq!(
            std::fs::read_to_string(home.join("auth.json")).unwrap(),
            own_file
        );
        assert_eq!(logins.effective_login(AgentKind::Codex), Some(own));
        assert!(logins.held().is_empty());
    }

    /// No grant's secret shows in its Debug output or in the held list.
    #[test]
    fn no_secret_in_debug_output() {
        let logins = Logins::new(None);
        let grant = claude_grant();
        assert!(!format!("{grant:?}").contains(TOKEN));
        logins.receive(vec![grant], &[]).unwrap();
        assert!(!format!("{:?}", logins.held()).contains(TOKEN));
    }

    #[test]
    fn the_refusal_names_the_fix_and_sorts_as_sign_in() {
        use gitoodo_core::orchestration::dispatch::fault::FaultKind;
        for agent in AgentKind::ALL {
            let reason = signed_out_reason(agent);
            assert_eq!(FaultKind::of(&reason), FaultKind::AgentLogin, "{reason}");
        }
        let reason = main_ending_reason();
        assert_eq!(FaultKind::of(&reason), FaultKind::AgentLogin, "{reason}");
        // The main host lets the start wait for the renewed sign-in by this mark (#1673); a
        // plain sign-out never carries it.
        assert!(reason.contains(SIGN_IN_RENEWING));
        assert!(
            AgentKind::ALL
                .iter()
                .all(|a| !signed_out_reason(*a).contains(SIGN_IN_RENEWING))
        );
        assert!(signed_out_reason(AgentKind::Gemini).contains("`gemini`"));
    }

    /// A fake Gemini CLI as 0.70.0 behaves: its method chooser without a method chosen in
    /// `settings.json`, its sign-in screen unless `oauth_creds.json` in `home` holds a refresh
    /// token other than `dead`; else it starts and ends at the end of its input.
    #[cfg(unix)]
    fn fake_gemini(dir: &Path, home: &Path, dead: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt as _;
        let program = dir.join("gemini");
        let creds = home.join("oauth_creds.json");
        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\n\
                 if ! grep -q oauth-personal '{s}' 2>/dev/null; then \
                 echo 'How would you like to authenticate for this project?'; sleep 20; fi\n\
                 if grep -q refresh_token '{c}' 2>/dev/null && ! grep -q '{dead}' '{c}'; \
                 then exit 0; fi\n\
                 echo 'Please visit the following URL to authorize the application:'\n\
                 sleep 20\n",
                c = creds.display(),
                s = home.join("settings.json").display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        program
    }

    fn gemini_grant(refresh: &str, fingerprint: Option<String>) -> Grant {
        let raw = serde_json::json!({"access_token": "ya29.fake", "refresh_token": refresh,
            "token_type": "Bearer", "expiry_date": 0})
        .to_string();
        let (secret, stamp) = transfer::gemini_worker_creds(&raw, None).unwrap();
        let mut grant = Grant::new(AgentKind::Gemini, secret, fingerprint);
        grant.stamp = stamp;
        grant
    }

    /// #1408: a machine whose Gemini CLI never signed in works with the main computer's Google
    /// sign-in: written into Gemini CLI's own login file at the first start with the Google
    /// sign-in chosen in its settings, the report names it used; Gemini CLI renews the
    /// access token in the file itself, and the same grant again leaves that alone. A dead
    /// transferred sign-in (revoked, or expired for good) refuses the start as a sign-in fault;
    /// another sign-in from the main computer replaces it; a revoke puts the own file back.
    #[cfg(unix)]
    #[tokio::test]
    async fn gemini_works_with_the_main_computers_sign_in() {
        use gitoodo_core::orchestration::dispatch::fault::FaultKind;
        if gitoodo_core::agent::login::gemini_signed_out() {
            // Gemini CLI is installed here without its login file: that check answers first.
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join(".gemini");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(
            home.join("oauth_creds.json"),
            r#"{"access_token":"own-dead"}"#,
        )
        .unwrap();
        let program = fake_gemini(dir.path(), &home, "1//revoked");
        let mut logins = Logins::new(None);
        logins.gemini_home = Some(home.clone());
        // Without a grant: refused, it names the fix.
        let refused = logins
            .before_start(AgentKind::Gemini, Some(&program))
            .await
            .unwrap_err();
        assert_eq!(FaultKind::of(&refused), FaultKind::AgentLogin, "{refused}");
        let grant = gemini_grant("1//main", Some("aaaaaaaaaaaa".into()));
        logins.receive(vec![grant.clone()], &[]).unwrap();
        assert!(
            !logins.held()[0].used,
            "not before Gemini CLI says it is signed out"
        );
        assert_eq!(
            logins.before_start(AgentKind::Gemini, Some(&program)).await,
            Ok(Vec::new())
        );
        assert!(logins.held()[0].used);
        assert_eq!(
            logins.effective_login(AgentKind::Gemini).as_deref(),
            Some("aaaaaaaaaaaa")
        );
        assert_eq!(
            std::fs::read_to_string(home.join(transfer::GEMINI_BACKUP)).unwrap(),
            r#"{"access_token":"own-dead"}"#
        );
        // Asked again as the worker starts: signed in.
        assert_eq!(
            logins.before_start(AgentKind::Gemini, Some(&program)).await,
            Ok(Vec::new())
        );
        assert!(
            !logins
                .gemini_signed_out(Some(&program), Duration::ZERO)
                .await
        );
        // Gemini CLI renewed the access token there (about hourly): the same grant again
        // changes nothing.
        let renewed = r#"{"access_token":"ya29.renewed","refresh_token":"1//main"}"#;
        std::fs::write(home.join("oauth_creds.json"), renewed).unwrap();
        logins.receive(vec![grant], &[]).unwrap();
        assert_eq!(
            std::fs::read_to_string(home.join("oauth_creds.json")).unwrap(),
            renewed
        );
        // Revoked at Google (or signed out for good): Gemini CLI shows its sign-in screen
        // with it; the start is refused as a sign-in fault, nothing to write instead.
        let dead = gemini_grant("1//revoked", Some("aaaaaaaaaaaa".into()));
        logins.receive(vec![dead], &[]).unwrap();
        assert!(
            std::fs::read_to_string(home.join("oauth_creds.json"))
                .unwrap()
                .contains("1//revoked"),
            "a new sign-in replaces the transferred one at once"
        );
        let refused = logins
            .before_start(AgentKind::Gemini, Some(&program))
            .await
            .unwrap_err();
        assert_eq!(refused, signed_out_reason(AgentKind::Gemini));
        assert!(
            logins
                .gemini_signed_out(Some(&program), Duration::ZERO)
                .await
        );
        // Signed in again on the main computer: the new sign-in comes and works.
        logins
            .receive(vec![gemini_grant("1//again", None)], &[])
            .unwrap();
        assert_eq!(
            logins.before_start(AgentKind::Gemini, Some(&program)).await,
            Ok(Vec::new())
        );
        // Taken back (or signed out on the main computer): the own file is back.
        logins.receive(Vec::new(), &[AgentKind::Gemini]).unwrap();
        assert_eq!(
            std::fs::read_to_string(home.join("oauth_creds.json")).unwrap(),
            r#"{"access_token":"own-dead"}"#
        );
        assert!(logins.held().is_empty());
        assert!(
            !home.join("settings.json").exists(),
            "the chosen method went too"
        );
        assert!(
            logins
                .before_start(AgentKind::Gemini, Some(&program))
                .await
                .is_err()
        );
    }

    /// #1274 for Gemini CLI (#1408): another active Google account here takes the main
    /// computer's sign-in at once and reports that account; a machine that chose an API key
    /// keeps it.
    #[test]
    fn gemini_follows_the_main_computers_account_unless_on_a_key() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_path_buf();
        std::fs::write(
            home.join("google_accounts.json"),
            r#"{"active":"own@example.com","old":[]}"#,
        )
        .unwrap();
        std::fs::write(home.join("oauth_creds.json"), r#"{"refresh_token":"own"}"#).unwrap();
        let own = gitoodo_core::agent::login::gemini(&home);
        let mut logins = Logins::new(None);
        logins.gemini_home = Some(home.clone());
        assert_eq!(logins.effective_login(AgentKind::Gemini), own);
        std::fs::write(
            home.join("settings.json"),
            r#"{"security":{"auth":{"selectedType":"gemini-api-key"}}}"#,
        )
        .unwrap();
        let grant = gemini_grant("1//main", Some("aaaaaaaaaaaa".into()));
        logins.receive(vec![grant.clone()], &[]).unwrap();
        assert!(!logins.gemini_follow(), "an API key chosen here stays");
        assert!(!logins.held()[0].used);
        std::fs::write(
            home.join("settings.json"),
            r#"{"security":{"auth":{"selectedType":"oauth-personal"}}}"#,
        )
        .unwrap();
        logins.receive(vec![grant], &[]).unwrap();
        assert!(logins.held()[0].used);
        assert_eq!(
            logins.effective_login(AgentKind::Gemini).as_deref(),
            Some("aaaaaaaaaaaa")
        );
        assert!(!logins.gemini_follow(), "followed already");
        logins.receive(Vec::new(), &[AgentKind::Gemini]).unwrap();
        assert_eq!(
            std::fs::read_to_string(home.join("oauth_creds.json")).unwrap(),
            r#"{"refresh_token":"own"}"#
        );
        assert_eq!(logins.effective_login(AgentKind::Gemini), own);
    }
}
