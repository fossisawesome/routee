//! routee's side: accepts phone connections and authenticates them.

use crate::crypto::{self, b64, b64_decode, Secret, LABEL_CLIENT, LABEL_PAIR_CLIENT, LABEL_PAIR_SERVER, LABEL_SERVER};
use crate::frame::{recv_msg, send_msg};
use crate::identity::Identity;
use crate::pairing::PairingOffer;
use crate::proto::{AuthReply, AuthRequest};
use crate::store::{DeviceStore, PairedDevice};
use crate::{now_secs, tls, Error, Result, PROTOCOL_VERSION};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_rustls::server::TlsStream;
use tokio_rustls::TlsAcceptor;

/// The TLS handshake plus authentication must finish within this time.
pub const AUTH_TIMEOUT: Duration = Duration::from_secs(15);
/// Pause after a failed authentication, to slow down guessing.
const FAIL_DELAY: Duration = Duration::from_millis(750);

struct PendingPairing {
    token: Secret,
    deadline: Instant,
}

pub struct PhoneServer {
    identity: Identity,
    acceptor: TlsAcceptor,
    store: Arc<dyn DeviceStore>,
    pending: Mutex<Option<PendingPairing>>,
}

/// An authenticated phone connection.
pub struct Authed<S> {
    pub device: PairedDevice,
    /// True when this connection just paired the device.
    pub newly_paired: bool,
    pub stream: TlsStream<S>,
}

impl PhoneServer {
    pub fn new(identity: Identity, store: Arc<dyn DeviceStore>) -> Result<Self> {
        let acceptor = TlsAcceptor::from(tls::server_config(&identity)?);
        Ok(Self { identity, acceptor, store, pending: Mutex::new(None) })
    }

    /// routee's identity: it signs the invite when joining a relay.
    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    pub fn fingerprint(&self) -> String {
        self.identity.fingerprint()
    }

    pub fn store(&self) -> &Arc<dyn DeviceStore> {
        &self.store
    }

    /// Opens a pairing window and returns the offer to show as a QR code. Any earlier offer is
    /// cancelled. The token works for one attempt only, successful or not.
    pub fn begin_pairing(&self, addrs: Vec<String>, port: u16, ttl: Duration) -> PairingOffer {
        self.open_pairing(addrs, port, None, ttl)
    }

    /// The same, for a phone that connects through a relay (docs/relay.md): the offer names only
    /// the relay.
    pub fn begin_relay_pairing(&self, relay: String, ttl: Duration) -> PairingOffer {
        self.open_pairing(vec![], 0, Some(relay), ttl)
    }

    fn open_pairing(&self, addrs: Vec<String>, port: u16, relay: Option<String>, ttl: Duration) -> PairingOffer {
        let token = Secret::generate();
        let offer = PairingOffer::new(addrs, port, self.fingerprint(), &token, now_secs() + ttl.as_secs(), relay);
        *self.pending.lock().unwrap() = Some(PendingPairing { token, deadline: Instant::now() + ttl });
        offer
    }

    pub fn cancel_pairing(&self) {
        *self.pending.lock().unwrap() = None;
    }

    pub fn pairing_open(&self) -> bool {
        self.pending.lock().unwrap().as_ref().is_some_and(|p| p.deadline > Instant::now())
    }

    /// Runs the TLS handshake and authentication on a new connection.
    pub async fn accept<S: AsyncRead + AsyncWrite + Unpin>(&self, io: S) -> Result<Authed<S>> {
        let res = match tokio::time::timeout(AUTH_TIMEOUT, self.accept_inner(io)).await {
            Ok(r) => r,
            Err(_) => Err(Error::Timeout),
        };
        if res.is_err() {
            tokio::time::sleep(FAIL_DELAY).await;
        }
        res
    }

    async fn accept_inner<S: AsyncRead + AsyncWrite + Unpin>(&self, io: S) -> Result<Authed<S>> {
        let mut stream = self.acceptor.accept(io).await?;
        let (ekm, peer_fp) = {
            let conn = stream.get_ref().1;
            (tls::binding(conn)?, tls::peer_fingerprint(conn)?)
        };
        let req: AuthRequest = recv_msg(&mut stream).await?;
        match req {
            AuthRequest::Resume { v, proof } => {
                let found = self.store.by_fingerprint(&peer_fp);
                let ok = v == PROTOCOL_VERSION
                    && found.as_ref().is_some_and(|(_, secret)| b64_decode(&proof).is_ok_and(|p| crypto::verify_proof(secret, LABEL_CLIENT, &ekm, &p)));
                let Some((mut device, secret)) = found.filter(|_| ok) else {
                    return deny(&mut stream).await;
                };
                let now = now_secs();
                self.store.touch(&device.id, now);
                device.last_seen = Some(now);
                let proof = b64(&crypto::proof(&secret, LABEL_SERVER, &ekm));
                send_msg(&mut stream, &AuthReply::Ok { device_id: device.id.clone(), proof }).await?;
                Ok(Authed { device, newly_paired: false, stream })
            }
            AuthRequest::Pair { v, device_name, proof } => {
                // One attempt per token: take it out before checking anything.
                let pending = self.pending.lock().unwrap().take().filter(|p| p.deadline > Instant::now());
                let ok = v == PROTOCOL_VERSION
                    && pending.as_ref().is_some_and(|p| b64_decode(&proof).is_ok_and(|pr| crypto::verify_proof(&p.token, LABEL_PAIR_CLIENT, &ekm, &pr)));
                let Some(pending) = pending.filter(|_| ok) else {
                    return deny(&mut stream).await;
                };
                let now = now_secs();
                let device = PairedDevice {
                    id: uuid::Uuid::new_v4().to_string(),
                    name: clean_name(&device_name),
                    fingerprint: peer_fp,
                    paired_at: now,
                    last_seen: Some(now),
                };
                let secret = Secret::generate();
                self.store.add(device.clone(), secret.clone()).map_err(Error::Store)?;
                let proof = b64(&crypto::proof(&pending.token, LABEL_PAIR_SERVER, &ekm));
                send_msg(&mut stream, &AuthReply::Paired { device_id: device.id.clone(), secret: secret.to_b64(), proof }).await?;
                Ok(Authed { device, newly_paired: true, stream })
            }
        }
    }
}

async fn deny<S: AsyncRead + AsyncWrite + Unpin, T>(stream: &mut TlsStream<S>) -> Result<T> {
    let _ = send_msg(stream, &AuthReply::Denied).await;
    Err(Error::Denied)
}

/// A device name is shown in routee's UI: no control or formatting characters, at most 64 chars.
fn clean_name(name: &str) -> String {
    let n: String = name.chars().filter(|c| !c.is_control() && !crate::approval::is_hidden_or_bidi(*c)).take(64).collect();
    let n = n.trim();
    if n.is_empty() { "phone".into() } else { n.to_string() }
}

#[cfg(test)]
mod tests {
    use super::clean_name;

    #[test]
    fn device_names_are_cleaned() {
        assert_eq!(clean_name("Pixel\u{202E}lexiP\n"), "PixellexiP");
        assert_eq!(clean_name("   "), "phone");
        assert_eq!(clean_name(&"x".repeat(100)).len(), 64);
    }
}
