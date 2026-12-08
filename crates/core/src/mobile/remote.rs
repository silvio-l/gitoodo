//! Enrollment state shared by LAN calls and the remote transport.
use super::{CallError, Key, MobileError, MobileHub, MobileRegistry, State, Token, crypto};
use crate::store::mobile::StoredGrant;
use gitoodo_mobile_protocol::relay::{
    GRANT_LIFETIME, Grant, RENEW_BEFORE, RegisteredGrant, fingerprint,
};

/// The Gitoodo relay for access on the go (#2127) when the settings name none.
pub const DEFAULT_REMOTE_RELAY: &str = "https://relay.gitoodo.com";

/// Outbound socket credentials and the complete verifier set to publish after registration.
pub struct RelayRegistration {
    pub origin: String,
    pub cid: String,
    pub secret: Key,
    pub grants: Vec<RegisteredGrant>,
}

/// The remote access as the settings show it (#2127).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteSettings {
    /// The user's switch; on unless switched off.
    pub enabled: bool,
    /// The relay the settings name; `None` = [`DEFAULT_REMOTE_RELAY`].
    pub relay: Option<String>,
    /// The relay the desktop registers at now: the switch is on and a phone is paired (or a
    /// pairing is open).
    pub active: Option<String>,
}

fn account(origin: &str) -> String {
    let digest = crate::carry::sha256_hex(origin.as_bytes());
    format!("mobile-relay-registration-{digest}")
}

/// The origin of a remote relay address: `https://` with a host and no path, user, query or
/// fragment; `http://` only for this machine (`127.0.0.1`, `::1`, `localhost`), for trials.
///
/// # Errors
/// [`MobileError::Malformed`] for any other address.
pub fn remote_address(text: &str) -> Result<String, MobileError> {
    let url = url::Url::parse(text.trim()).map_err(|_| MobileError::Malformed)?;
    let local = matches!(url.host(), Some(url::Host::Domain("localhost")))
        || matches!(url.host(), Some(url::Host::Ipv4(ip)) if ip.is_loopback())
        || matches!(url.host(), Some(url::Host::Ipv6(ip)) if ip.is_loopback());
    let scheme_ok = url.scheme() == "https" || (url.scheme() == "http" && local);
    if !scheme_ok
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(MobileError::Malformed);
    }
    Ok(url.origin().ascii_serialization())
}

impl MobileHub {
    /// Select the relay origin for remote access, or turn remote access off. Grants of another
    /// registration are dropped; turning off and on again at the same relay keeps them.
    ///
    /// # Errors
    /// Invalid origin, unavailable secret store, or a failed registry write.
    pub fn set_remote_origin(&self, origin: Option<&str>) -> Result<(), MobileError> {
        let origin = origin.map(remote_address).transpose()?;
        let mut state = self.lock();
        self.switch_origin(&mut state, origin)
    }

    fn switch_origin(&self, state: &mut State, origin: Option<String>) -> Result<(), MobileError> {
        if state.registry.relay_origin == origin {
            return Ok(());
        }
        let cid = if let Some(origin) = &origin {
            let account = account(origin);
            let secret = match self.secrets.get(&account)? {
                Some(token) => Key::from_text(token.expose())?,
                None => {
                    let key = Key::generate()?;
                    self.secrets
                        .set(&account, &Token::new(key.to_text().as_str()))?;
                    key
                }
            };
            Some(fingerprint(&secret))
        } else {
            None
        };
        let mut registry = state.registry.clone();
        if let (Some(origin), Some(cid)) = (&origin, &cid) {
            registry
                .grants
                .retain(|_, s| &s.grant.cid == cid && &s.grant.relay_origin == origin);
        }
        registry.cid = cid;
        registry.relay_origin = origin;
        self.save(&registry)?;
        state.registry = registry;
        Ok(())
    }

    /// The switch, the relay the settings name and the one in use.
    #[must_use]
    pub fn remote_settings(&self) -> RemoteSettings {
        let state = self.lock();
        RemoteSettings {
            enabled: !state.registry.remote_off,
            relay: state.registry.remote_relay.clone(),
            active: state.registry.relay_origin.clone(),
        }
    }

    /// Sets the switch and the relay address (empty or the default = [`DEFAULT_REMOTE_RELAY`])
    /// and applies them at once ([`Self::apply_remote`]).
    ///
    /// # Errors
    /// An invalid address, the secure store or the registry write failed.
    pub fn set_remote(
        &self,
        enabled: bool,
        relay: Option<&str>,
        now_secs: i64,
    ) -> Result<(), MobileError> {
        let relay = relay
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(remote_address)
            .transpose()?
            .filter(|origin| origin != DEFAULT_REMOTE_RELAY);
        let mut state = self.lock();
        if state.registry.remote_off == !enabled && state.registry.remote_relay == relay {
            drop(state);
            return self.apply_remote(now_secs, false);
        }
        let mut registry = state.registry.clone();
        registry.remote_off = !enabled;
        registry.remote_relay = relay;
        self.save(&registry)?;
        state.registry = registry;
        drop(state);
        self.apply_remote(now_secs, false)
    }

    /// Registers at the relay exactly while the switch is on and a phone is paired, a pairing
    /// is open or `pairing` is about to open one; otherwise only the local network is used.
    ///
    /// # Errors
    /// The secure store or the registry write failed.
    pub fn apply_remote(&self, now_secs: i64, pairing: bool) -> Result<(), MobileError> {
        let mut state = self.lock();
        let open = state
            .pending
            .as_ref()
            .is_some_and(|p| p.expires_at > now_secs);
        let wanted =
            !state.registry.remote_off && (pairing || open || !state.registry.devices.is_empty());
        let origin = wanted.then(|| {
            state
                .registry
                .remote_relay
                .clone()
                .unwrap_or_else(|| DEFAULT_REMOTE_RELAY.to_owned())
        });
        self.switch_origin(&mut state, origin)
    }

    /// Read the current registration under the same lock as renewal and unpairing.
    ///
    /// # Errors
    /// The secure store is unavailable or the stored identity is inconsistent.
    pub fn relay_registration(&self, now: i64) -> Result<Option<RelayRegistration>, MobileError> {
        let state = self.lock();
        let Some(origin) = &state.registry.relay_origin else {
            return Ok(None);
        };
        let token = self
            .secrets
            .get(&account(origin))?
            .ok_or(MobileError::Unpaired)?;
        let secret = Key::from_text(token.expose())?;
        let cid = fingerprint(&secret);
        if state.registry.cid.as_ref() != Some(&cid) {
            return Err(MobileError::Unpaired);
        }
        let grants = state
            .registry
            .grants
            .iter()
            .filter(|(_, s)| s.grant.expires > now && s.grant.cid == cid)
            .map(|(device, s)| RegisteredGrant {
                device: device.clone(),
                verifier: s.verifier.clone(),
                expires: s.grant.expires,
            })
            .collect();
        Ok(Some(RelayRegistration {
            origin: origin.clone(),
            cid,
            secret,
            grants,
        }))
    }

    pub(super) fn remote_enabled(&self) -> bool {
        self.lock().registry.relay_origin.is_some()
    }

    pub(super) fn new_grant(
        registry: &MobileRegistry,
        key: &Key,
        now: i64,
    ) -> Result<Option<StoredGrant>, MobileError> {
        let Some(origin) = &registry.relay_origin else {
            return Ok(None);
        };
        let grant = Grant {
            relay_origin: origin.clone(),
            cid: registry.cid.clone().ok_or(MobileError::Malformed)?,
            expires: now.saturating_add(GRANT_LIFETIME),
            salt: crypto::encode(&crypto::random(16)?),
        };
        let verifier = fingerprint(&grant.bearer(key)?);
        Ok(Some(StoredGrant { grant, verifier }))
    }

    pub(super) fn relay_grant(&self, device: &str, now: i64) -> Result<Grant, CallError> {
        let mut state = self.lock();
        if state.registry.relay_origin.is_none() {
            return Err(CallError::from("unsupported".to_owned()));
        }
        if !state.registry.devices.iter().any(|d| d.id == device) {
            return Err(CallError::from("unpaired".to_owned()));
        }
        if let Some(current) = state.registry.grants.get(device)
            && current.grant.expires.saturating_sub(now) > RENEW_BEFORE
        {
            return Ok(current.grant.clone());
        }
        let category = |err: MobileError| CallError::from(err.category().to_owned());
        let key = self.key_of(&mut state, device).map_err(category)?;
        let stored = Self::new_grant(&state.registry, &key, now)
            .map_err(category)?
            .ok_or_else(|| CallError::from("unsupported".to_owned()))?;
        let grant = stored.grant.clone();
        let mut registry = state.registry.clone();
        registry.grants.insert(device.to_owned(), stored);
        self.save(&registry).map_err(category)?;
        state.registry = registry;
        Ok(grant)
    }
}
