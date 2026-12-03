//! Secrets, fingerprints and HMAC proofs.

use crate::{Error, Result};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use aws_lc_rs::{digest, hmac};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use zeroize::Zeroizing;

pub const SECRET_LEN: usize = 32;

/// Proof labels. Each direction and purpose has its own label, so one proof can never be
/// replayed as another.
pub const LABEL_CLIENT: &[u8] = b"routee-phone v1 client proof";
pub const LABEL_SERVER: &[u8] = b"routee-phone v1 server proof";
pub const LABEL_PAIR_CLIENT: &[u8] = b"routee-phone v1 pairing client proof";
pub const LABEL_PAIR_SERVER: &[u8] = b"routee-phone v1 pairing server proof";

/// A 256-bit secret: a pairing token or a device's long-term pairing secret. Wiped on drop and
/// never printed.
#[derive(Clone)]
pub struct Secret(Zeroizing<[u8; SECRET_LEN]>);

impl Secret {
    pub fn generate() -> Self {
        let mut b = Zeroizing::new([0u8; SECRET_LEN]);
        SystemRandom::new().fill(b.as_mut()).expect("the system random source failed");
        Self(b)
    }

    pub fn from_bytes(bytes: [u8; SECRET_LEN]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    pub fn as_bytes(&self) -> &[u8; SECRET_LEN] {
        &self.0
    }

    pub fn to_b64(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.0.as_ref())
    }

    pub fn from_b64(s: &str) -> Result<Self> {
        let v = Zeroizing::new(b64_decode(s)?);
        let arr: [u8; SECRET_LEN] = v.as_slice().try_into().map_err(|_| Error::Protocol("secret has the wrong length".into()))?;
        Ok(Self::from_bytes(arr))
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

/// Lowercase hex SHA-256 of a certificate's DER bytes.
pub fn fingerprint(der: &[u8]) -> String {
    digest::digest(&digest::SHA256, der).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// HMAC-SHA256(key, label || exporter).
pub fn proof(key: &Secret, label: &[u8], exporter: &[u8]) -> Vec<u8> {
    let k = hmac::Key::new(hmac::HMAC_SHA256, key.as_bytes());
    let mut ctx = hmac::Context::with_key(&k);
    ctx.update(label);
    ctx.update(exporter);
    ctx.sign().as_ref().to_vec()
}

/// Constant-time check of a [`proof`].
pub fn verify_proof(key: &Secret, label: &[u8], exporter: &[u8], tag: &[u8]) -> bool {
    let k = hmac::Key::new(hmac::HMAC_SHA256, key.as_bytes());
    let mut msg = Vec::with_capacity(label.len() + exporter.len());
    msg.extend_from_slice(label);
    msg.extend_from_slice(exporter);
    hmac::verify(&k, &msg, tag).is_ok()
}

pub fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn b64_decode(s: &str) -> Result<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(s.trim()).map_err(|_| Error::Protocol("bad base64".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proofs_depend_on_key_label_and_exporter() {
        let k = Secret::generate();
        let ekm = [7u8; 32];
        let p = proof(&k, LABEL_CLIENT, &ekm);
        assert!(verify_proof(&k, LABEL_CLIENT, &ekm, &p));
        assert!(!verify_proof(&k, LABEL_SERVER, &ekm, &p), "a client proof must not pass as a server proof");
        assert!(!verify_proof(&k, LABEL_CLIENT, &[8u8; 32], &p), "proofs are bound to one TLS session");
        assert!(!verify_proof(&Secret::generate(), LABEL_CLIENT, &ekm, &p));
    }

    #[test]
    fn secret_round_trips_and_never_prints() {
        let s = Secret::generate();
        assert_eq!(Secret::from_b64(&s.to_b64()).unwrap().as_bytes(), s.as_bytes());
        assert_eq!(format!("{s:?}"), "Secret(…)");
        assert!(Secret::from_b64("AAAA").is_err());
    }
}
