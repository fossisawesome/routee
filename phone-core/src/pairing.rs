//! The pairing offer shown as a QR code in routee.

use crate::crypto::{b64, b64_decode, Secret};
use crate::{Error, Result, PROTOCOL_VERSION};
use serde::{Deserialize, Serialize};

const QR_PREFIX: &str = "routee-pair:";

/// What the phone needs to pair: where routee listens, the fingerprint to pin and a one-time
/// token. It's valid for one attempt, until `expires` (Unix seconds).
#[derive(Clone, Serialize, Deserialize)]
pub struct PairingOffer {
    pub v: u32,
    /// Addresses to try, e.g. a Tailscale IP or MagicDNS name and a LAN address.
    pub addrs: Vec<String>,
    pub port: u16,
    pub server_fp: String,
    /// The one-time pairing token, base64url.
    pub token: String,
    pub expires: u64,
    /// The relay to connect through (`wss://host`), when routee uses one (docs/relay.md). Then
    /// `addrs` is empty and the phone only ever uses the relay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay: Option<String>,
}

impl PairingOffer {
    pub(crate) fn new(addrs: Vec<String>, port: u16, server_fp: String, token: &Secret, expires: u64, relay: Option<String>) -> Self {
        Self { v: PROTOCOL_VERSION, addrs, port, server_fp, token: token.to_b64(), expires, relay }
    }

    /// The text to put in the QR code.
    pub fn to_qr(&self) -> String {
        format!("{QR_PREFIX}{}", b64(serde_json::to_string(self).expect("offer serialises").as_bytes()))
    }

    pub fn from_qr(text: &str) -> Result<Self> {
        let body = text.trim().strip_prefix(QR_PREFIX).ok_or_else(|| Error::Protocol("not a routee pairing code".into()))?;
        let offer: Self = serde_json::from_slice(&b64_decode(body)?).map_err(|e| Error::Protocol(format!("bad pairing code: {e}")))?;
        if offer.v != PROTOCOL_VERSION {
            return Err(Error::Protocol(format!("pairing code is for protocol v{}, this app speaks v{PROTOCOL_VERSION}", offer.v)));
        }
        Ok(offer)
    }

    pub fn token(&self) -> Result<Secret> {
        Secret::from_b64(&self.token)
    }
}

impl std::fmt::Debug for PairingOffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PairingOffer")
            .field("addrs", &self.addrs)
            .field("port", &self.port)
            .field("server_fp", &self.server_fp)
            .field("expires", &self.expires)
            .field("relay", &self.relay)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_round_trip() {
        let t = Secret::generate();
        let o = PairingOffer::new(vec!["100.64.0.1".into(), "192.168.1.5".into()], 47600, "ab".repeat(32), &t, 123, None);
        let back = PairingOffer::from_qr(&o.to_qr()).unwrap();
        assert_eq!(back.addrs, o.addrs);
        assert_eq!(back.token().unwrap().as_bytes(), t.as_bytes());
        assert!(!format!("{o:?}").contains(&o.token), "debug output must not show the token");
        assert!(PairingOffer::from_qr("https://example.com").is_err());
        assert!(back.relay.is_none());
        assert!(!o.to_qr().is_empty());
        let r = PairingOffer::new(vec![], 0, "ab".repeat(32), &t, 123, Some("wss://relay.example.com".into()));
        assert_eq!(PairingOffer::from_qr(&r.to_qr()).unwrap().relay.as_deref(), Some("wss://relay.example.com"));
    }
}
