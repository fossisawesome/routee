//! A device's long-term identity: an Ed25519 key in a self-signed certificate.
//!
//! The certificate only carries the public key through the TLS handshake. Trust comes from
//! pinning its fingerprint at pairing time, not from any certificate authority.

use crate::crypto::fingerprint;
use crate::Result;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use zeroize::Zeroizing;

#[derive(Clone)]
pub struct Identity {
    cert_der: Vec<u8>,
    key_pkcs8: Zeroizing<Vec<u8>>,
}

impl Identity {
    /// Makes a new Ed25519 identity. `name` only labels the certificate (e.g. "routee desktop").
    pub fn generate(name: &str) -> Result<Self> {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ED25519)?;
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new())?;
        let mut dn = rcgen::DistinguishedName::new();
        dn.push(rcgen::DnType::CommonName, name);
        params.distinguished_name = dn;
        let cert = params.self_signed(&key)?;
        Ok(Self { cert_der: cert.der().to_vec(), key_pkcs8: Zeroizing::new(key.serialize_der()) })
    }

    /// Restores an identity saved with [`cert_der`](Self::cert_der) and [`key_pkcs8`](Self::key_pkcs8).
    /// The private key belongs in the OS keychain (desktop) or Android Keystore-backed storage.
    pub fn from_parts(cert_der: Vec<u8>, key_pkcs8: Vec<u8>) -> Self {
        Self { cert_der, key_pkcs8: Zeroizing::new(key_pkcs8) }
    }

    pub fn cert_der(&self) -> &[u8] {
        &self.cert_der
    }

    pub fn key_pkcs8(&self) -> &[u8] {
        &self.key_pkcs8
    }

    /// The value the other side pins: hex SHA-256 of the certificate.
    pub fn fingerprint(&self) -> String {
        fingerprint(&self.cert_der)
    }

    /// Signs `msg` with the identity's Ed25519 key. Used once, to redeem a relay invite, so the
    /// relay can check routee registers its own fingerprint (docs/relay.md).
    pub fn sign(&self, msg: &[u8]) -> Result<Vec<u8>> {
        use aws_lc_rs::signature::Ed25519KeyPair;
        let kp = Ed25519KeyPair::from_pkcs8_maybe_unchecked(&self.key_pkcs8).map_err(|e| crate::Error::Protocol(format!("identity key: {e}")))?;
        Ok(kp.sign(msg).as_ref().to_vec())
    }

    pub(crate) fn cert(&self) -> CertificateDer<'static> {
        CertificateDer::from(self.cert_der.clone())
    }

    pub(crate) fn key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key_pkcs8.to_vec()))
    }
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Identity").field("fingerprint", &self.fingerprint()).finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identities_are_unique_and_restorable() {
        let a = Identity::generate("a").unwrap();
        let b = Identity::generate("b").unwrap();
        assert_ne!(a.fingerprint(), b.fingerprint());
        assert_eq!(a.fingerprint().len(), 64);
        let restored = Identity::from_parts(a.cert_der().to_vec(), a.key_pkcs8().to_vec());
        assert_eq!(restored.fingerprint(), a.fingerprint());
        assert!(!format!("{a:?}").contains("key"), "debug output must not show the key");
    }
}
