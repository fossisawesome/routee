//! The phone's side: pairs with routee and reconnects.

use crate::crypto::{self, b64, b64_decode, Secret, LABEL_CLIENT, LABEL_PAIR_CLIENT, LABEL_PAIR_SERVER, LABEL_SERVER};
use crate::frame::{recv_msg, send_msg};
use crate::identity::Identity;
use crate::pairing::PairingOffer;
use crate::proto::{AuthReply, AuthRequest};
use crate::{tls, Error, Result, PROTOCOL_VERSION};
use rustls::pki_types::ServerName;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_rustls::client::TlsStream;
use tokio_rustls::TlsConnector;

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// What the phone keeps after pairing: the routee fingerprint it pinned and its long-term
/// secret (in Android Keystore-backed storage).
#[derive(Debug, Clone)]
pub struct Pairing {
    pub device_id: String,
    pub server_fp: String,
    pub secret: Secret,
}

async fn handshake<S: AsyncRead + AsyncWrite + Unpin>(io: S, identity: &Identity, server_fp: &str) -> Result<(TlsStream<S>, [u8; 32])> {
    let connector = TlsConnector::from(tls::client_config(identity, server_fp)?);
    let name = ServerName::try_from(tls::SERVER_NAME).map_err(|e| Error::Protocol(e.to_string()))?;
    let stream = connector.connect(name, io).await?;
    let ekm = tls::binding(stream.get_ref().1)?;
    Ok((stream, ekm))
}

async fn with_timeout<T>(f: impl std::future::Future<Output = Result<T>>) -> Result<T> {
    tokio::time::timeout(CONNECT_TIMEOUT, f).await.unwrap_or(Err(Error::Timeout))
}

/// Pairs using the offer scanned from routee's QR code.
pub async fn pair<S: AsyncRead + AsyncWrite + Unpin>(io: S, identity: &Identity, offer: &PairingOffer, device_name: &str) -> Result<(Pairing, TlsStream<S>)> {
    with_timeout(async {
        let token = offer.token()?;
        let (mut stream, ekm) = handshake(io, identity, &offer.server_fp).await?;
        let proof = b64(&crypto::proof(&token, LABEL_PAIR_CLIENT, &ekm));
        send_msg(&mut stream, &AuthRequest::Pair { v: PROTOCOL_VERSION, device_name: device_name.into(), proof }).await?;
        match recv_msg::<_, AuthReply>(&mut stream).await? {
            AuthReply::Paired { device_id, secret, proof } => {
                if !crypto::verify_proof(&token, LABEL_PAIR_SERVER, &ekm, &b64_decode(&proof)?) {
                    return Err(Error::Denied);
                }
                let secret = Secret::from_b64(&secret)?;
                Ok((Pairing { device_id, server_fp: offer.server_fp.clone(), secret }, stream))
            }
            AuthReply::Denied => Err(Error::Denied),
            AuthReply::Ok { .. } => Err(Error::Protocol("unexpected reply to pairing".into())),
        }
    })
    .await
}

/// Reconnects as a paired device.
pub async fn connect<S: AsyncRead + AsyncWrite + Unpin>(io: S, identity: &Identity, pairing: &Pairing) -> Result<TlsStream<S>> {
    with_timeout(async {
        let (mut stream, ekm) = handshake(io, identity, &pairing.server_fp).await?;
        let proof = b64(&crypto::proof(&pairing.secret, LABEL_CLIENT, &ekm));
        send_msg(&mut stream, &AuthRequest::Resume { v: PROTOCOL_VERSION, proof }).await?;
        match recv_msg::<_, AuthReply>(&mut stream).await? {
            AuthReply::Ok { device_id, proof } => {
                if device_id != pairing.device_id || !crypto::verify_proof(&pairing.secret, LABEL_SERVER, &ekm, &b64_decode(&proof)?) {
                    return Err(Error::Denied);
                }
                Ok(stream)
            }
            AuthReply::Denied => Err(Error::Denied),
            AuthReply::Paired { .. } => Err(Error::Protocol("unexpected reply to resume".into())),
        }
    })
    .await
}
