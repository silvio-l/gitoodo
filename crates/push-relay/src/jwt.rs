//! The two signed tokens the relay needs: the APNs provider token (ES256 with the `.p8` key of
//! the Apple developer account) and the assertion of the FCM service account (RS256), exchanged
//! for an access token. Keys come as PEM (PKCS#8) from the relay's configuration.

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ring::rand::SystemRandom;
use ring::signature::{self, EcdsaKeyPair, RsaKeyPair};

/// A key that could not be read, or a signature that could not be made. Carries no key material.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeyError {
    #[error("the key is no PEM-encoded PKCS#8 key")]
    Pem,
    #[error("the key is not of the expected kind")]
    Kind,
    #[error("signing failed")]
    Sign,
}

/// The DER bytes of the first PEM block in `pem` (`-----BEGIN …-----` lines dropped).
///
/// # Errors
/// [`KeyError::Pem`] when there is no block or it is not base64.
pub fn pem_der(pem: &str) -> Result<Vec<u8>, KeyError> {
    let mut inside = false;
    let mut body = String::new();
    for line in pem.lines().map(str::trim) {
        if line.starts_with("-----BEGIN ") {
            inside = true;
        } else if line.starts_with("-----END ") {
            break;
        } else if inside {
            body.push_str(line);
        }
    }
    if body.is_empty() {
        return Err(KeyError::Pem);
    }
    STANDARD.decode(body).map_err(|_| KeyError::Pem)
}

/// `der` as a PKCS#8 PEM block, the form the relay reads its keys in (tests, local trials).
#[must_use]
pub fn pkcs8_pem(der: &[u8]) -> String {
    const LABEL: &str = "PRIVATE KEY";
    let mut body = STANDARD.encode(der);
    let mut lines = Vec::new();
    while !body.is_empty() {
        let rest = body.split_off(body.len().min(64));
        lines.push(std::mem::replace(&mut body, rest));
    }
    format!(
        "-----BEGIN {LABEL}-----\n{}\n-----END {LABEL}-----\n",
        lines.join("\n")
    )
}

fn part(value: &serde_json::Value) -> String {
    URL_SAFE_NO_PAD.encode(value.to_string())
}

/// ES256 signer (APNs provider tokens).
pub struct Es256(EcdsaKeyPair);

impl std::fmt::Debug for Es256 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Es256(***)")
    }
}

impl Es256 {
    /// # Errors
    /// No P-256 PKCS#8 key.
    pub fn from_pem(pem: &str) -> Result<Self, KeyError> {
        let der = pem_der(pem)?;
        EcdsaKeyPair::from_pkcs8(
            &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            &der,
            &SystemRandom::new(),
        )
        .map(Self)
        .map_err(|_| KeyError::Kind)
    }

    /// `header.claims.signature`; `header` gets `"alg": "ES256"`.
    ///
    /// # Errors
    /// [`KeyError::Sign`].
    pub fn sign(
        &self,
        mut header: serde_json::Value,
        claims: &serde_json::Value,
    ) -> Result<String, KeyError> {
        header["alg"] = "ES256".into();
        header["typ"] = "JWT".into();
        let input = format!("{}.{}", part(&header), part(claims));
        let sig = self
            .0
            .sign(&SystemRandom::new(), input.as_bytes())
            .map_err(|_| KeyError::Sign)?;
        Ok(format!("{input}.{}", URL_SAFE_NO_PAD.encode(sig.as_ref())))
    }
}

/// RS256 signer (FCM service account assertion).
pub struct Rs256(RsaKeyPair);

impl std::fmt::Debug for Rs256 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Rs256(***)")
    }
}

impl Rs256 {
    /// # Errors
    /// No RSA PKCS#8 key.
    pub fn from_pem(pem: &str) -> Result<Self, KeyError> {
        let der = pem_der(pem)?;
        RsaKeyPair::from_pkcs8(&der)
            .map(Self)
            .map_err(|_| KeyError::Kind)
    }

    /// `header.claims.signature` with `{"alg": "RS256", "typ": "JWT"}`.
    ///
    /// # Errors
    /// [`KeyError::Sign`].
    pub fn sign(&self, claims: &serde_json::Value) -> Result<String, KeyError> {
        let header = serde_json::json!({ "alg": "RS256", "typ": "JWT" });
        let input = format!("{}.{}", part(&header), part(claims));
        let mut sig = vec![0; self.0.public().modulus_len()];
        self.0
            .sign(
                &signature::RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                input.as_bytes(),
                &mut sig,
            )
            .map_err(|_| KeyError::Sign)?;
        Ok(format!("{input}.{}", URL_SAFE_NO_PAD.encode(sig)))
    }
}

/// Splits a JWT into its decoded header and claims (tests and the local trial).
#[must_use]
pub fn decode_unverified(jwt: &str) -> Option<(serde_json::Value, serde_json::Value)> {
    let mut parts = jwt.split('.');
    let mut next = || -> Option<serde_json::Value> {
        let bytes = URL_SAFE_NO_PAD.decode(parts.next()?).ok()?;
        serde_json::from_slice(&bytes).ok()
    };
    Some((next()?, next()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn p256_pem() -> (String, Vec<u8>) {
        let rng = SystemRandom::new();
        let pkcs8 = EcdsaKeyPair::generate_pkcs8(&signature::ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
            .unwrap();
        let pair = EcdsaKeyPair::from_pkcs8(
            &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            pkcs8.as_ref(),
            &rng,
        )
        .unwrap();
        let public = ring::signature::KeyPair::public_key(&pair)
            .as_ref()
            .to_vec();
        let pem = pkcs8_pem(pkcs8.as_ref());
        (pem, public)
    }

    #[test]
    fn es256_tokens_verify_with_the_public_key() {
        let (pem, public) = p256_pem();
        let signer = Es256::from_pem(&pem).unwrap();
        let jwt = signer
            .sign(
                serde_json::json!({ "kid": "K" }),
                &serde_json::json!({ "iss": "T", "iat": 1 }),
            )
            .unwrap();
        let (header, claims) = decode_unverified(&jwt).unwrap();
        assert_eq!(header["alg"], "ES256");
        assert_eq!(header["kid"], "K");
        assert_eq!(claims["iss"], "T");
        let (input, sig) = jwt.rsplit_once('.').unwrap();
        signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, public)
            .verify(input.as_bytes(), &URL_SAFE_NO_PAD.decode(sig).unwrap())
            .unwrap();
    }

    #[test]
    fn keys_of_the_wrong_form_are_refused() {
        assert_eq!(Es256::from_pem("nope").unwrap_err(), KeyError::Pem);
        let junk = pkcs8_pem(&[0; 3]);
        assert_eq!(Es256::from_pem(&junk).unwrap_err(), KeyError::Kind);
        assert_eq!(Rs256::from_pem(&junk).unwrap_err(), KeyError::Kind);
        let (p256, _) = p256_pem();
        assert_eq!(Rs256::from_pem(&p256).unwrap_err(), KeyError::Kind);
    }
}
