//! Version 1 of the remote transport. Only the paired endpoints open the envelopes.
use crate::crypto::{self, CryptoError, Key};
use serde::{Deserialize, Serialize};

pub const VERSION: u8 = 1;
pub const MAX_FRAME_BYTES: usize = 1024 * 1024;
pub const MAX_OUTSTANDING: usize = 16;
pub const CALL_TIMEOUT_SECS: u64 = 30;
pub const GRANT_LIFETIME: i64 = 30 * 86400;
pub const RENEW_BEFORE: i64 = 7 * 86400;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grant {
    pub relay_origin: String,
    pub cid: String,
    pub salt: String,
    pub expires: i64,
}

/// SHA-256 of a registration secret (CID) or bearer (registration verifier); empty when the
/// backend refused it, which no verifier matches.
#[must_use]
pub fn fingerprint(secret: &Key) -> String {
    crypto::sha256(secret.expose()).map_or_else(|_| String::new(), |hash| crypto::encode(&hash))
}

impl Grant {
    /// Derive the phone credential from the authenticated grant parameters.
    ///
    /// # Errors
    /// Invalid CID or salt encoding or length.
    pub fn bearer(&self, key: &Key) -> Result<Key, CryptoError> {
        let cid = Key::from_text(&self.cid)?;
        let salt: [u8; 16] = crypto::decode(&self.salt)?
            .try_into()
            .map_err(|_| CryptoError::Malformed)?;
        // It holds the registration secret: wiped like a key.
        let mut message = zeroize::Zeroizing::new(b"gitoodo-mobile-v1 relay grant".to_vec());
        message.extend_from_slice(cid.expose());
        message.extend_from_slice(&salt);
        Ok(Key::from_bytes(crypto::hmac_sha256(
            key.expose(),
            &message,
        )?))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallRequest {
    pub v: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub m: Option<u8>,
    pub d: String,
    pub c: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CallFrame {
    pub request: String,
    pub call: CallRequest,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ReplyFrame {
    pub request: String,
    pub reply: SealedReply,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SealedReply {
    pub c: String,
}

/// One device in the verifier snapshot of an authenticated desktop socket.
#[derive(Clone, Serialize, Deserialize)]
pub struct RegisteredGrant {
    pub device: String,
    pub verifier: String,
    pub expires: i64,
}

impl RegisteredGrant {
    #[must_use]
    pub fn accepts(&self, device: &str, bearer: &Key, now: i64) -> bool {
        use subtle::ConstantTimeEq as _;
        let print = fingerprint(bearer);
        self.device == device
            && now < self.expires
            && !print.is_empty()
            && bool::from(self.verifier.as_bytes().ct_eq(print.as_bytes()))
    }
}

/// First message on the desktop socket and every subsequent verifier update.
#[derive(Serialize, Deserialize)]
pub struct GrantSnapshot {
    pub grants: Vec<RegisteredGrant>,
}

/// Acknowledges that the complete snapshot has taken effect.
#[derive(Serialize, Deserialize)]
pub struct SnapshotReady {
    pub ready: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grant_matches_hmac_and_sha256_vectors() {
        let key = Key::from_bytes(std::array::from_fn(|i| i as u8));
        let grant = Grant {
            cid: crypto::encode(&(32..64).collect::<Vec<_>>()),
            salt: crypto::encode(&(0..16).collect::<Vec<_>>()),
            relay_origin: "https://relay.example".into(),
            expires: 42,
        };
        let bearer = grant.bearer(&key).unwrap();
        assert_eq!(
            bearer.expose(),
            &[
                0xcc, 0xed, 0x93, 0x90, 0x16, 0x86, 0xeb, 0x77, 0x21, 0x97, 0xa9, 0x97, 0x6b, 0x84,
                0x9c, 0xbd, 0xbf, 0x95, 0x6e, 0xfd, 0x96, 0x9d, 0x81, 0xe1, 0xa5, 0x41, 0x00, 0x34,
                0xd2, 0x07, 0xee, 0xa3
            ]
        );
        assert_eq!(
            fingerprint(&bearer),
            "xIS4Zkhq_0-C9TnD3PhHsx_2XdiNR14UAcgU8t-TM4w"
        );
    }
}
