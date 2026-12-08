//! The cryptography of the phone access (`docs/mobile.md`, "Protocol"): an X25519 agreement at
//! pairing, the device key derived from it with HKDF-SHA256, and ChaCha20-Poly1305 for every
//! message after that. The desktop (`gitoodo_core::mobile`) and the native phone app
//! (`crate::phone`) use this module; the phone page (`src/mobile/crypto.ts`) does the same with the
//! same labels, and the vectors in `vectors/crypto.json` are checked on every side.
//!
//! The primitives come from a [`Backend`]: Rust's (`ring`, the feature of the same name) on the
//! desktop, the relay and Android, the system's own on iOS, which the app installs with
//! [`install`] (`crates/mobile-cryptokit/src/lib.rs`, CryptoKit). Everything else here (the wire format,
//! the labels, the lengths and the errors) is the same for every backend.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use std::sync::OnceLock;
use zeroize::Zeroizing;

#[cfg(feature = "ring")]
mod ring_backend;
#[cfg(feature = "ring")]
pub use ring_backend::Ring;

/// Length of a device key, an X25519 public key and the pairing token.
pub const KEY_LEN: usize = 32;
pub const TOKEN_LEN: usize = 16;
/// Length of a ChaCha20-Poly1305 nonce, the first bytes of every sealed message.
pub const NONCE_LEN: usize = 12;
/// Length of the Poly1305 tag at the end of every sealed message.
pub const TAG_LEN: usize = 16;

/// HKDF `info` prefix of the device key; the phone's and the desktop's public key follow it.
const DEVICE_KEY_INFO: &[u8] = b"gitoodo-mobile-v1 device key";
/// HMAC label of the pairing proof: `HMAC-SHA256(token, label || phone public key)`.
const PROOF_LABEL: &[u8] = b"gitoodo-mobile-v1 pair proof";

/// Why a cryptographic step failed. Carries no key material.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CryptoError {
    /// The system random generator failed, or no [`Backend`] is there.
    #[error("the system random generator failed")]
    Random,
    #[error("a key or message has the wrong form")]
    Malformed,
    #[error("the message does not open with this key")]
    Rejected,
}

/// The primitives the protocol is built of. Every implementation gives the same bytes for the
/// same inputs (`vectors/crypto.json`) and fails the same way: [`CryptoError::Random`] when the
/// system's generator fails, [`CryptoError::Malformed`] for a key of the wrong form (also an
/// X25519 public key whose agreement is all zeros), [`CryptoError::Rejected`] for a message
/// whose tag does not fit its key, nonce and associated data. It never logs or keeps what it is
/// given.
pub trait Backend: Send + Sync {
    /// Fills `out` from the system random generator.
    ///
    /// # Errors
    /// [`CryptoError::Random`].
    fn fill(&self, out: &mut [u8]) -> Result<(), CryptoError>;

    /// A fresh one-time X25519 key from the system random generator.
    ///
    /// # Errors
    /// [`CryptoError::Random`].
    fn x25519(&self) -> Result<Box<dyn Agreement>, CryptoError>;

    /// SHA-256 of `data`.
    ///
    /// # Errors
    /// [`CryptoError::Malformed`] when the system refused it.
    fn sha256(&self, data: &[u8]) -> Result<[u8; 32], CryptoError>;

    /// `HMAC-SHA256(key, message)`.
    ///
    /// # Errors
    /// [`CryptoError::Malformed`] when the system refused it.
    fn hmac_sha256(&self, key: &[u8], message: &[u8]) -> Result<[u8; 32], CryptoError>;

    /// `HKDF-SHA256` (RFC 5869) of `ikm` with `salt` and `info`, `out.len()` bytes.
    ///
    /// # Errors
    /// [`CryptoError::Malformed`] for a length HKDF does not give.
    fn hkdf_sha256(
        &self,
        ikm: &[u8],
        salt: &[u8],
        info: &[u8],
        out: &mut [u8],
    ) -> Result<(), CryptoError>;

    /// ChaCha20-Poly1305 (RFC 8439): `ciphertext || tag` of `plain`.
    ///
    /// # Errors
    /// [`CryptoError::Malformed`] when the system refused it.
    fn seal(
        &self,
        key: &[u8; KEY_LEN],
        nonce: &[u8; NONCE_LEN],
        aad: &[u8],
        plain: &[u8],
    ) -> Result<Vec<u8>, CryptoError>;

    /// Opens what [`Backend::seal`] wrote (`ciphertext || tag`, at least [`TAG_LEN`] bytes).
    ///
    /// # Errors
    /// [`CryptoError::Rejected`] when the tag does not fit.
    fn open(
        &self,
        key: &[u8; KEY_LEN],
        nonce: &[u8; NONCE_LEN],
        aad: &[u8],
        sealed: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, CryptoError>;
}

/// A one-time X25519 private key of a [`Backend`]: [`Agreement::agree`] consumes it.
pub trait Agreement: Send + Sync {
    /// Its public key.
    fn public(&self) -> [u8; KEY_LEN];

    /// The shared secret with `peer`'s public key.
    ///
    /// # Errors
    /// [`CryptoError::Malformed`] for a public key that is not 32 bytes or agrees on all zeros.
    fn agree(self: Box<Self>, peer: &[u8]) -> Result<Zeroizing<[u8; KEY_LEN]>, CryptoError>;
}

static INSTALLED: OnceLock<&'static dyn Backend> = OnceLock::new();

/// Makes `backend` the one every step here uses, before the first step. A second call changes
/// nothing and answers `false`.
pub fn install(backend: &'static dyn Backend) -> bool {
    INSTALLED.set(backend).is_ok()
}

/// The installed backend, else Rust's own (feature `ring`).
///
/// # Errors
/// [`CryptoError::Random`] when there is none: a build without `ring` that installed nothing.
pub fn backend() -> Result<&'static dyn Backend, CryptoError> {
    if let Some(backend) = INSTALLED.get() {
        return Ok(*backend);
    }
    #[cfg(feature = "ring")]
    {
        Ok(&Ring)
    }
    #[cfg(not(feature = "ring"))]
    {
        Err(CryptoError::Random)
    }
}

/// A 32-byte key, wiped from memory on drop.
#[derive(Clone, PartialEq, Eq)]
pub struct Key(Zeroizing<[u8; KEY_LEN]>);

impl Key {
    /// A fresh 32-byte secret from the system random generator.
    ///
    /// # Errors
    /// The system random generator failed.
    pub fn generate() -> Result<Self, CryptoError> {
        let mut key = Self::from_bytes([0; KEY_LEN]);
        backend()?.fill(key.0.as_mut())?;
        Ok(key)
    }

    #[must_use]
    pub fn from_bytes(bytes: [u8; KEY_LEN]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    /// The key from its base64url form (the keychain entry).
    ///
    /// # Errors
    /// Not base64url or not 32 bytes.
    pub fn from_text(text: &str) -> Result<Self, CryptoError> {
        let bytes = Zeroizing::new(decode(text)?);
        let array: [u8; KEY_LEN] = bytes
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::Malformed)?;
        Ok(Self::from_bytes(array))
    }

    /// The base64url form for the keychain. Never log it.
    #[must_use]
    pub fn to_text(&self) -> Zeroizing<String> {
        Zeroizing::new(encode(self.0.as_ref()))
    }

    #[must_use]
    pub fn expose(&self) -> &[u8; KEY_LEN] {
        &self.0
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(***)")
    }
}

#[must_use]
pub fn encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// # Errors
/// Not base64url without padding.
pub fn decode(text: &str) -> Result<Vec<u8>, CryptoError> {
    URL_SAFE_NO_PAD
        .decode(text.as_bytes())
        .map_err(|_| CryptoError::Malformed)
}

/// `len` bytes from the system random generator.
///
/// # Errors
/// The generator failed.
pub fn random(len: usize) -> Result<Vec<u8>, CryptoError> {
    let mut out = vec![0; len];
    backend()?.fill(&mut out)?;
    Ok(out)
}

/// SHA-256 of `data`.
///
/// # Errors
/// The backend refused it.
pub fn sha256(data: &[u8]) -> Result<[u8; 32], CryptoError> {
    backend()?.sha256(data)
}

/// `HMAC-SHA256(key, message)`.
///
/// # Errors
/// The backend refused it.
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> Result<[u8; 32], CryptoError> {
    backend()?.hmac_sha256(key, message)
}

/// A one-time X25519 key of one side of a pairing, from the backend.
///
/// # Errors
/// The random generator failed.
pub fn x25519() -> Result<Box<dyn Agreement>, CryptoError> {
    backend()?.x25519()
}

/// The desktop's half of one pairing: a one-time X25519 key and the token the QR code carries.
/// [`HostSecret::agree`] consumes the key, so a pairing completes at most once.
pub struct HostSecret {
    private: Box<dyn Agreement>,
    public: [u8; KEY_LEN],
    token: Zeroizing<[u8; TOKEN_LEN]>,
}

impl std::fmt::Debug for HostSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HostSecret(***)")
    }
}

impl HostSecret {
    /// # Errors
    /// The random generator failed.
    pub fn generate() -> Result<Self, CryptoError> {
        let backend = backend()?;
        let private = backend.x25519()?;
        let public = private.public();
        let mut token = Zeroizing::new([0; TOKEN_LEN]);
        backend.fill(token.as_mut())?;
        Ok(Self {
            private,
            public,
            token,
        })
    }

    #[must_use]
    pub const fn public(&self) -> &[u8; KEY_LEN] {
        &self.public
    }

    #[must_use]
    pub fn token(&self) -> &[u8; TOKEN_LEN] {
        &self.token
    }

    /// Whether `proof` shows that the phone with `phone_public` read this pairing's QR code.
    /// Checked before [`HostSecret::agree`], so a request without the token leaves the pairing
    /// open. Compared in constant time.
    #[must_use]
    pub fn verify_proof(&self, phone_public: &[u8], proof: &[u8]) -> bool {
        use subtle::ConstantTimeEq as _;
        pairing_proof(self.token.as_ref(), phone_public)
            .is_ok_and(|expected| bool::from(expected.as_slice().ct_eq(proof)))
    }

    /// The device key shared with the phone that sent `phone_public`. Consumes the pairing.
    ///
    /// # Errors
    /// The phone's key is not a valid X25519 public key.
    pub fn agree(self, phone_public: &[u8]) -> Result<Key, CryptoError> {
        let shared = self.private.agree(phone_public)?;
        device_key(
            shared.as_ref(),
            self.token.as_ref(),
            phone_public,
            &self.public,
        )
    }
}

/// HMAC proof the phone sends with its public key (the phone side computes the same).
///
/// # Errors
/// The backend refused it.
pub fn pairing_proof(token: &[u8], phone_public: &[u8]) -> Result<[u8; 32], CryptoError> {
    let mut message = PROOF_LABEL.to_vec();
    message.extend_from_slice(phone_public);
    hmac_sha256(token, &message)
}

/// `HKDF-SHA256(ikm = shared, salt = token, info = label || phone public || host public)`,
/// 32 bytes.
///
/// # Errors
/// The backend refused it (HKDF never refuses 32 bytes).
pub fn device_key(
    shared: &[u8],
    token: &[u8],
    phone_public: &[u8],
    host_public: &[u8],
) -> Result<Key, CryptoError> {
    let mut info = DEVICE_KEY_INFO.to_vec();
    info.extend_from_slice(phone_public);
    info.extend_from_slice(host_public);
    let mut out = Zeroizing::new([0; KEY_LEN]);
    backend()?.hkdf_sha256(shared, token, &info, out.as_mut())?;
    Ok(Key::from_bytes(*out))
}

/// Seals `plain` with a fresh random nonce: `base64url(nonce || ciphertext || tag)`.
///
/// # Errors
/// The random generator failed.
pub fn seal(key: &Key, aad: &[u8], plain: &[u8]) -> Result<String, CryptoError> {
    let mut nonce = [0; NONCE_LEN];
    backend()?.fill(&mut nonce)?;
    seal_with(key, nonce, aad, plain)
}

/// [`seal`] with a given nonce, for the vectors. Never reuse a nonce with the same key.
///
/// # Errors
/// The backend refused it.
pub(crate) fn seal_with(
    key: &Key,
    nonce: [u8; NONCE_LEN],
    aad: &[u8],
    plain: &[u8],
) -> Result<String, CryptoError> {
    let sealed = backend()?.seal(key.expose(), &nonce, aad, plain)?;
    if sealed.len() != plain.len() + TAG_LEN {
        return Err(CryptoError::Malformed);
    }
    let mut out = nonce.to_vec();
    out.extend_from_slice(&sealed);
    Ok(encode(&out))
}

/// Opens a message [`seal`] wrote.
///
/// # Errors
/// Malformed text, or the key or `aad` does not fit.
pub fn open(key: &Key, aad: &[u8], sealed: &str) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    let bytes = decode(sealed)?;
    if bytes.len() < NONCE_LEN + TAG_LEN {
        return Err(CryptoError::Malformed);
    }
    let (nonce, rest) = bytes.split_at(NONCE_LEN);
    let nonce: [u8; NONCE_LEN] = nonce.try_into().map_err(|_| CryptoError::Malformed)?;
    backend()?.open(key.expose(), &nonce, aad, rest)
}

#[cfg(test)]
pub(crate) mod tests;
