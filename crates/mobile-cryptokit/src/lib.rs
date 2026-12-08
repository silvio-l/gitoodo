//! The protocol's cryptography on iOS (#2211): CryptoKit and the system random generator, through
//! the C functions of `src-mobile/ios/Sources/GitoodoCrypto`, which `src-mobile/build.rs` links
//! with the app's plugin. The phone app calls [`install`] first thing, so every step of
//! `gitoodo_mobile_protocol::crypto` runs here; the iOS build carries no Rust cryptography in the
//! protocol (`ring` is the protocol's feature, which only the other systems turn on, and
//! `scripts/ci-gates.sh` checks that). The wire format, the labels and the errors stay the
//! protocol's; `crates/mobile-protocol/vectors/crypto.json` holds both backends to the same bytes.
//!
//! Only the iOS app links this crate: elsewhere its C functions do not exist.

use gitoodo_mobile_protocol::crypto::{
    self, Agreement, Backend, CryptoError, KEY_LEN, NONCE_LEN, TAG_LEN,
};
use zeroize::Zeroizing;

// Each takes its inputs as pointer and length and writes into the output it is handed, whose
// length the comment of the Swift function states; each answers a `GitoodoCryptoStatus`.
#[expect(unsafe_code, reason = "the C functions of the app's Swift package")]
unsafe extern "C" {
    fn gitoodo_crypto_random(out: *mut u8, count: usize) -> i32;
    fn gitoodo_crypto_x25519_generate(private_out: *mut u8, public_out: *mut u8) -> i32;
    fn gitoodo_crypto_x25519_agree(
        private: *const u8,
        peer: *const u8,
        peer_count: usize,
        shared_out: *mut u8,
    ) -> i32;
    fn gitoodo_crypto_sha256(data: *const u8, count: usize, out: *mut u8) -> i32;
    fn gitoodo_crypto_hmac_sha256(
        key: *const u8,
        key_count: usize,
        message: *const u8,
        message_count: usize,
        out: *mut u8,
    ) -> i32;
    fn gitoodo_crypto_hkdf_sha256(
        ikm: *const u8,
        ikm_count: usize,
        salt: *const u8,
        salt_count: usize,
        info: *const u8,
        info_count: usize,
        out: *mut u8,
        out_count: usize,
    ) -> i32;
    fn gitoodo_crypto_chacha20poly1305_seal(
        key: *const u8,
        nonce: *const u8,
        aad: *const u8,
        aad_count: usize,
        plain: *const u8,
        plain_count: usize,
        out: *mut u8,
    ) -> i32;
    fn gitoodo_crypto_chacha20poly1305_open(
        key: *const u8,
        nonce: *const u8,
        aad: *const u8,
        aad_count: usize,
        sealed: *const u8,
        sealed_count: usize,
        out: *mut u8,
    ) -> i32;
}

/// `GitoodoCryptoStatus` of the Swift side.
fn check(status: i32) -> Result<(), CryptoError> {
    match status {
        0 => Ok(()),
        1 => Err(CryptoError::Random),
        3 => Err(CryptoError::Rejected),
        _ => Err(CryptoError::Malformed),
    }
}

/// CryptoKit as the protocol's backend.
#[derive(Debug, Clone, Copy, Default)]
pub struct CryptoKit;

/// A one-time X25519 key: CryptoKit's raw private key, wiped on drop.
struct OneTimeKey {
    private: Zeroizing<[u8; KEY_LEN]>,
    public: [u8; KEY_LEN],
}

impl Agreement for OneTimeKey {
    fn public(&self) -> [u8; KEY_LEN] {
        self.public
    }

    fn agree(self: Box<Self>, peer: &[u8]) -> Result<Zeroizing<[u8; KEY_LEN]>, CryptoError> {
        let mut shared = Zeroizing::new([0; KEY_LEN]);
        #[expect(unsafe_code, reason = "a C function of the app's Swift package")]
        // SAFETY: the private key and the output are 32 bytes, `peer` is `peer.len()` bytes.
        let status = unsafe {
            gitoodo_crypto_x25519_agree(
                self.private.as_ptr(),
                peer.as_ptr(),
                peer.len(),
                shared.as_mut_ptr(),
            )
        };
        check(status)?;
        Ok(shared)
    }
}

impl Backend for CryptoKit {
    fn fill(&self, out: &mut [u8]) -> Result<(), CryptoError> {
        #[expect(unsafe_code, reason = "a C function of the app's Swift package")]
        // SAFETY: `out` is `out.len()` writable bytes.
        let status = unsafe { gitoodo_crypto_random(out.as_mut_ptr(), out.len()) };
        check(status).map_err(|_| CryptoError::Random)
    }

    fn x25519(&self) -> Result<Box<dyn Agreement>, CryptoError> {
        let mut key = OneTimeKey {
            private: Zeroizing::new([0; KEY_LEN]),
            public: [0; KEY_LEN],
        };
        #[expect(unsafe_code, reason = "a C function of the app's Swift package")]
        // SAFETY: both outputs are 32 writable bytes.
        let status = unsafe {
            gitoodo_crypto_x25519_generate(key.private.as_mut_ptr(), key.public.as_mut_ptr())
        };
        check(status).map_err(|_| CryptoError::Random)?;
        Ok(Box::new(key))
    }

    fn sha256(&self, data: &[u8]) -> Result<[u8; 32], CryptoError> {
        let mut out = [0; 32];
        #[expect(unsafe_code, reason = "a C function of the app's Swift package")]
        // SAFETY: `data` is `data.len()` bytes, the output 32 writable bytes.
        let status = unsafe { gitoodo_crypto_sha256(data.as_ptr(), data.len(), out.as_mut_ptr()) };
        check(status)?;
        Ok(out)
    }

    fn hmac_sha256(&self, key: &[u8], message: &[u8]) -> Result<[u8; 32], CryptoError> {
        let mut out = [0; 32];
        #[expect(unsafe_code, reason = "a C function of the app's Swift package")]
        // SAFETY: the inputs are their lengths in bytes, the output 32 writable bytes.
        let status = unsafe {
            gitoodo_crypto_hmac_sha256(
                key.as_ptr(),
                key.len(),
                message.as_ptr(),
                message.len(),
                out.as_mut_ptr(),
            )
        };
        check(status)?;
        Ok(out)
    }

    fn hkdf_sha256(
        &self,
        ikm: &[u8],
        salt: &[u8],
        info: &[u8],
        out: &mut [u8],
    ) -> Result<(), CryptoError> {
        #[expect(unsafe_code, reason = "a C function of the app's Swift package")]
        // SAFETY: the inputs are their lengths in bytes, `out` is `out.len()` writable bytes.
        let status = unsafe {
            gitoodo_crypto_hkdf_sha256(
                ikm.as_ptr(),
                ikm.len(),
                salt.as_ptr(),
                salt.len(),
                info.as_ptr(),
                info.len(),
                out.as_mut_ptr(),
                out.len(),
            )
        };
        check(status)
    }

    fn seal(
        &self,
        key: &[u8; KEY_LEN],
        nonce: &[u8; NONCE_LEN],
        aad: &[u8],
        plain: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        let mut out = vec![0; plain.len() + TAG_LEN];
        #[expect(unsafe_code, reason = "a C function of the app's Swift package")]
        // SAFETY: key and nonce have their fixed lengths, the inputs are their lengths in bytes,
        // the output is the plain text's length plus the tag's.
        let status = unsafe {
            gitoodo_crypto_chacha20poly1305_seal(
                key.as_ptr(),
                nonce.as_ptr(),
                aad.as_ptr(),
                aad.len(),
                plain.as_ptr(),
                plain.len(),
                out.as_mut_ptr(),
            )
        };
        check(status)?;
        Ok(out)
    }

    fn open(
        &self,
        key: &[u8; KEY_LEN],
        nonce: &[u8; NONCE_LEN],
        aad: &[u8],
        sealed: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
        let Some(count) = sealed.len().checked_sub(TAG_LEN) else {
            return Err(CryptoError::Malformed);
        };
        let mut out = Zeroizing::new(vec![0; count]);
        #[expect(unsafe_code, reason = "a C function of the app's Swift package")]
        // SAFETY: key and nonce have their fixed lengths, the inputs are their lengths in bytes,
        // the output is the sealed message's length without the tag.
        let status = unsafe {
            gitoodo_crypto_chacha20poly1305_open(
                key.as_ptr(),
                nonce.as_ptr(),
                aad.as_ptr(),
                aad.len(),
                sealed.as_ptr(),
                sealed.len(),
                out.as_mut_ptr(),
            )
        };
        check(status)?;
        Ok(out)
    }
}

/// Makes CryptoKit the protocol's backend; the iOS app calls it before its first step.
pub fn install() {
    static CRYPTOKIT: CryptoKit = CryptoKit;
    crypto::install(&CRYPTOKIT);
}
