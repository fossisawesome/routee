//! TLS configs for the phone link.
//!
//! - TLS 1.3 only, and only the hybrid post-quantum group X25519MLKEM768. A peer that can't do
//!   it fails the handshake; there is no classical fallback.
//! - The client pins the server's certificate fingerprint (from the QR code or the stored pairing).
//! - The server asks every client for a certificate and checks its handshake signature, which
//!   proves the client holds that key. Whether the key is *allowed* is decided after the
//!   handshake: [`crate::server`] looks the fingerprint up among paired devices, or checks the
//!   pairing token.
//! - No session resumption, so every connection runs a full post-quantum key exchange and gets
//!   its own exporter value for channel binding.

use crate::crypto::fingerprint;
use crate::identity::Identity;
use crate::{Error, Result};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{aws_lc_rs, CryptoProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{CertificateError, ClientConfig, DigitallySignedStruct, DistinguishedName, NamedGroup, ServerConfig, SignatureScheme};
use std::sync::Arc;

/// ALPN protocol id; both sides require it.
pub const ALPN: &[u8] = b"routee-phone/1";
/// SNI sent by the client. The pinned fingerprint, not this name, identifies the server.
pub const SERVER_NAME: &str = "routee.phone";
/// RFC 5705 exporter label for channel binding.
pub const EXPORTER_LABEL: &[u8] = b"EXPORTER-routee-phone-binding";
/// The only key exchange group allowed.
pub const PQ_GROUP: NamedGroup = NamedGroup::X25519MLKEM768;

/// aws-lc-rs with X25519MLKEM768 as the only key exchange group.
pub fn provider() -> Arc<CryptoProvider> {
    let mut p = aws_lc_rs::default_provider();
    p.kx_groups = vec![aws_lc_rs::kx_group::X25519MLKEM768];
    Arc::new(p)
}

pub fn server_config(identity: &Identity) -> Result<Arc<ServerConfig>> {
    let p = provider();
    let mut cfg = ServerConfig::builder_with_provider(p.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_client_cert_verifier(Arc::new(ProvesKeyClient { algs: p.signature_verification_algorithms }))
        .with_single_cert(vec![identity.cert()], identity.key())?;
    cfg.alpn_protocols = vec![ALPN.to_vec()];
    cfg.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
    cfg.send_tls13_tickets = 0;
    Ok(Arc::new(cfg))
}

pub fn client_config(identity: &Identity, server_fingerprint: &str) -> Result<Arc<ClientConfig>> {
    let p = provider();
    let mut cfg = ClientConfig::builder_with_provider(p.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(PinnedServer {
            fingerprint: server_fingerprint.trim().to_ascii_lowercase(),
            algs: p.signature_verification_algorithms,
        }))
        .with_client_auth_cert(vec![identity.cert()], identity.key())?;
    cfg.alpn_protocols = vec![ALPN.to_vec()];
    cfg.resumption = rustls::client::Resumption::disabled();
    Ok(Arc::new(cfg))
}

/// After the handshake: checks ALPN and that the post-quantum group was really used, then
/// returns the 32-byte exporter value for channel binding.
pub(crate) fn binding<D>(conn: &rustls::ConnectionCommon<D>) -> Result<[u8; 32]> {
    if conn.alpn_protocol() != Some(ALPN) {
        return Err(Error::Protocol("peer did not agree to the routee-phone protocol".into()));
    }
    let group = conn.negotiated_key_exchange_group().map(|g| g.name());
    if group != Some(PQ_GROUP) {
        return Err(Error::NotPostQuantum(format!("{group:?}")));
    }
    Ok(conn.export_keying_material([0u8; 32], EXPORTER_LABEL, None)?)
}

/// Fingerprint of the peer's certificate after the handshake.
pub(crate) fn peer_fingerprint<D>(conn: &rustls::ConnectionCommon<D>) -> Result<String> {
    conn.peer_certificates()
        .and_then(|c| c.first())
        .map(|c| fingerprint(c.as_ref()))
        .ok_or_else(|| Error::Protocol("peer sent no certificate".into()))
}

fn no_tls12() -> rustls::Error {
    rustls::Error::General("TLS 1.2 is not used by the phone link".into())
}

#[derive(Debug)]
struct PinnedServer {
    fingerprint: String,
    algs: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for PinnedServer {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        if !intermediates.is_empty() || fingerprint(end_entity.as_ref()) != self.fingerprint {
            return Err(rustls::Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure));
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Err(no_tls12())
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }
}

/// Accepts any single self-signed client certificate whose key signs the handshake.
/// Authorisation happens afterwards, in [`crate::server`].
#[derive(Debug)]
struct ProvesKeyClient {
    algs: WebPkiSupportedAlgorithms,
}

impl ClientCertVerifier for ProvesKeyClient {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(&self, _end_entity: &CertificateDer<'_>, intermediates: &[CertificateDer<'_>], _now: UnixTime) -> std::result::Result<ClientCertVerified, rustls::Error> {
        if !intermediates.is_empty() {
            return Err(rustls::Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure));
        }
        Ok(ClientCertVerified::assertion())
    }

    fn client_auth_mandatory(&self) -> bool {
        true
    }

    fn verify_tls12_signature(&self, _: &[u8], _: &CertificateDer<'_>, _: &DigitallySignedStruct) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        Err(no_tls12())
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_rustls::{TlsAcceptor, TlsConnector};

    #[test]
    fn only_the_hybrid_group_is_offered() {
        let groups: Vec<NamedGroup> = provider().kx_groups.iter().map(|g| g.name()).collect();
        assert_eq!(groups, vec![NamedGroup::X25519MLKEM768]);
    }

    /// A client that only offers classical X25519 must not get a connection.
    #[tokio::test]
    async fn classical_only_client_is_refused() {
        let server_id = Identity::generate("server").unwrap();
        let client_id = Identity::generate("client").unwrap();
        let mut classical = aws_lc_rs::default_provider();
        classical.kx_groups = vec![aws_lc_rs::kx_group::X25519];
        let classical = Arc::new(classical);
        let mut cfg = ClientConfig::builder_with_provider(classical.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(PinnedServer { fingerprint: server_id.fingerprint(), algs: classical.signature_verification_algorithms }))
            .with_client_auth_cert(vec![client_id.cert()], client_id.key())
            .unwrap();
        cfg.alpn_protocols = vec![ALPN.to_vec()];

        let (a, b) = tokio::io::duplex(64 * 1024);
        let acceptor = TlsAcceptor::from(server_config(&server_id).unwrap());
        let connector = TlsConnector::from(Arc::new(cfg));
        let name = ServerName::try_from(SERVER_NAME).unwrap();
        let (s, c) = tokio::join!(acceptor.accept(a), connector.connect(name, b));
        assert!(s.is_err() && c.is_err(), "handshake must fail without ML-KEM");
    }

    #[tokio::test]
    async fn wrong_server_fingerprint_fails_the_handshake() {
        let server_id = Identity::generate("server").unwrap();
        let impostor = Identity::generate("impostor").unwrap();
        let client_id = Identity::generate("client").unwrap();
        let (a, b) = tokio::io::duplex(64 * 1024);
        let acceptor = TlsAcceptor::from(server_config(&impostor).unwrap());
        let connector = TlsConnector::from(client_config(&client_id, &server_id.fingerprint()).unwrap());
        let name = ServerName::try_from(SERVER_NAME).unwrap();
        let (_s, c) = tokio::join!(acceptor.accept(a), connector.connect(name, b));
        assert!(c.is_err());
    }
}
