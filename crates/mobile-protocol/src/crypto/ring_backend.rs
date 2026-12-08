//! Rust's backend (`ring`): the desktop, the relay, Android and the tests.

use super::{Agreement, Backend, CryptoError, KEY_LEN, NONCE_LEN};
use ring::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use ring::agreement::{self, EphemeralPrivateKey, UnparsedPublicKey, X25519};
use ring::rand::{SecureRandom as _, SystemRandom};
use ring::{digest, hkdf, hmac};
use zeroize::Zeroizing;

/// The primitives of `ring`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ring;

struct RingKey {
    private: EphemeralPrivateKey,
    public: [u8; KEY_LEN],
}

impl Agreement for RingKey {
    fn public(&self) -> [u8; KEY_LEN] {
        self.public
    }

    fn agree(self: Box<Self>, peer: &[u8]) -> Result<Zeroizing<[u8; KEY_LEN]>, CryptoError> {
        let peer = UnparsedPublicKey::new(&X25519, peer);
        agreement::agree_ephemeral(self.private, &peer, |shared| {
            let mut out = Zeroizing::new([0; KEY_LEN]);
            if shared.len() != KEY_LEN {
                return Err(CryptoError::Malformed);
            }
            out.copy_from_slice(shared);
            Ok(out)
        })
        .map_err(|_| CryptoError::Malformed)?
    }
}

/// HKDF's output length for `ring`'s `fill`.
struct Len(usize);

impl hkdf::KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

fn aead_key(key: &[u8; KEY_LEN]) -> Result<LessSafeKey, CryptoError> {
    UnboundKey::new(&CHACHA20_POLY1305, key)
        .map(LessSafeKey::new)
        .map_err(|_| CryptoError::Malformed)
}

impl Backend for Ring {
    fn fill(&self, out: &mut [u8]) -> Result<(), CryptoError> {
        SystemRandom::new()
            .fill(out)
            .map_err(|_| CryptoError::Random)
    }

    fn x25519(&self) -> Result<Box<dyn Agreement>, CryptoError> {
        let private = EphemeralPrivateKey::generate(&X25519, &SystemRandom::new())
            .map_err(|_| CryptoError::Random)?;
        let public: [u8; KEY_LEN] = private
            .compute_public_key()
            .map_err(|_| CryptoError::Random)?
            .as_ref()
            .try_into()
            .map_err(|_| CryptoError::Malformed)?;
        Ok(Box::new(RingKey { private, public }))
    }

    fn sha256(&self, data: &[u8]) -> Result<[u8; 32], CryptoError> {
        digest::digest(&digest::SHA256, data)
            .as_ref()
            .try_into()
            .map_err(|_| CryptoError::Malformed)
    }

    fn hmac_sha256(&self, key: &[u8], message: &[u8]) -> Result<[u8; 32], CryptoError> {
        let key = hmac::Key::new(hmac::HMAC_SHA256, key);
        hmac::sign(&key, message)
            .as_ref()
            .try_into()
            .map_err(|_| CryptoError::Malformed)
    }

    fn hkdf_sha256(
        &self,
        ikm: &[u8],
        salt: &[u8],
        info: &[u8],
        out: &mut [u8],
    ) -> Result<(), CryptoError> {
        let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, salt).extract(ikm);
        let info = [info];
        prk.expand(&info, Len(out.len()))
            .and_then(|okm| okm.fill(out))
            .map_err(|_| CryptoError::Malformed)
    }

    fn seal(
        &self,
        key: &[u8; KEY_LEN],
        nonce: &[u8; NONCE_LEN],
        aad: &[u8],
        plain: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        let mut buffer = plain.to_vec();
        aead_key(key)?
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(*nonce),
                Aad::from(aad),
                &mut buffer,
            )
            .map_err(|_| CryptoError::Malformed)?;
        Ok(buffer)
    }

    fn open(
        &self,
        key: &[u8; KEY_LEN],
        nonce: &[u8; NONCE_LEN],
        aad: &[u8],
        sealed: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
        let mut buffer = Zeroizing::new(sealed.to_vec());
        let plain = aead_key(key)?
            .open_in_place(
                Nonce::assume_unique_for_key(*nonce),
                Aad::from(aad),
                buffer.as_mut_slice(),
            )
            .map_err(|_| CryptoError::Rejected)?;
        Ok(Zeroizing::new(plain.to_vec()))
    }
}
