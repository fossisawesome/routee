//! Settings, all from the environment (docker compose passes them from `.env` or the stack's
//! variables).

use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;

pub struct Config {
    /// The public relay address people enter in routee, `wss://relay.example.com`.
    pub relay_url: String,
    /// The admin page's public address, `https://relay-admin.example.com`: POSTs must come from
    /// this origin.
    pub admin_url: String,
    /// 32 bytes. Instance secrets are derived from it, and it encrypts the authenticator secret.
    secret_key: [u8; 32],
    /// The header the reverse proxy puts the visitor's address in (x-real-ip for Nginx Proxy
    /// Manager). Believed only from a private address, i.e. the proxy.
    pub client_ip_header: Option<String>,
    pub data_dir: PathBuf,
    pub relay_listen: SocketAddr,
    pub admin_listen: SocketAddr,
    /// Phones connected to one routee at once.
    pub max_phones: usize,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let var = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let relay_url = var("RELAY_URL").ok_or("set RELAY_URL to the relay's public address, like wss://relay.example.com")?;
        let relay_url = routee_relay_proto::normalise_url(&relay_url).map_err(|e| format!("RELAY_URL: {e}"))?;
        let admin_url = var("ADMIN_URL").ok_or("set ADMIN_URL to the admin page's public address, like https://relay-admin.example.com")?;
        let admin_url = admin_url.trim_end_matches('/').to_string();
        let after_scheme = admin_url.split_once("://").map_or("", |(_, r)| r);
        if !(admin_url.starts_with("https://") || admin_url.starts_with("http://127.0.0.1") || admin_url.starts_with("http://localhost")) || after_scheme.is_empty() || after_scheme.contains('/') {
            return Err("ADMIN_URL must be https://host (no path); plain http only for localhost".into());
        }
        let hex = var("RELAY_SECRET_KEY").ok_or("set RELAY_SECRET_KEY (openssl rand -hex 32)")?;
        let secret_key = parse_key(&hex).ok_or("RELAY_SECRET_KEY must be exactly 64 hex characters (openssl rand -hex 32)")?;
        let listen = |k: &str, default: u16| -> Result<SocketAddr, String> {
            match var(k) {
                None => Ok(SocketAddr::from(([0, 0, 0, 0], default))),
                Some(v) => {
                    let v = if v.starts_with(':') { format!("0.0.0.0{v}") } else { v };
                    v.parse().map_err(|_| format!("{k} must be an address and port, like :{default}"))
                }
            }
        };
        let max_phones = var("MAX_PHONES_PER_INSTANCE").map(|v| v.parse().map_err(|_| "MAX_PHONES_PER_INSTANCE must be a number")).transpose()?.unwrap_or(8);
        Ok(Self {
            relay_url,
            admin_url,
            secret_key,
            client_ip_header: var("CLIENT_IP_HEADER").map(|h| h.to_ascii_lowercase()),
            data_dir: PathBuf::from(var("DATA_DIR").unwrap_or_else(|| "/data".into())),
            relay_listen: listen("RELAY_LISTEN", 47700)?,
            admin_listen: listen("ADMIN_LISTEN", 47701)?,
            max_phones,
        })
    }

    /// The relay secret of one instance: HMAC(key, label || id || generation). Nothing secret is
    /// stored per instance; revoking bumps the generation or marks the instance revoked.
    pub fn instance_secret(&self, instance_id: &str, generation: i64) -> [u8; 32] {
        self.derive(&[b"routee-relay instance v1\0", instance_id.as_bytes(), b"\0", generation.to_string().as_bytes()])
    }

    /// Key for sealing the authenticator secret at rest.
    pub fn totp_key(&self) -> [u8; 32] {
        self.derive(&[b"routee-relay totp v1"])
    }

    fn derive(&self, parts: &[&[u8]]) -> [u8; 32] {
        let mut m = <Hmac<Sha256> as Mac>::new_from_slice(&self.secret_key).expect("any key length");
        for p in parts {
            m.update(p);
        }
        m.finalize().into_bytes().into()
    }

    /// The visitor's address: the proxy's header when the connection comes from a private
    /// address, otherwise the connection's own.
    pub fn client_ip(&self, peer: SocketAddr, headers: &axum::http::HeaderMap) -> IpAddr {
        let peer_ip = peer.ip();
        if let Some(h) = &self.client_ip_header {
            if is_private(peer_ip) {
                if let Some(ip) = headers.get(h.as_str()).and_then(|v| v.to_str().ok()).and_then(|v| v.split(',').next()).and_then(|v| v.trim().parse().ok()) {
                    return ip;
                }
            }
        }
        peer_ip
    }

    #[cfg(any(test, feature = "testing"))]
    pub fn for_tests(data_dir: PathBuf) -> Self {
        Self {
            relay_url: "ws://127.0.0.1:47700".into(),
            admin_url: "http://127.0.0.1:47701".into(),
            secret_key: [7; 32],
            client_ip_header: None,
            data_dir,
            relay_listen: SocketAddr::from(([127, 0, 0, 1], 0)),
            admin_listen: SocketAddr::from(([127, 0, 0, 1], 0)),
            max_phones: 2,
        }
    }
}

fn parse_key(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

pub fn is_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xFE00) == 0xFC00 || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback() || v4.is_private()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_parse_and_secrets_differ() {
        assert!(parse_key(&"ab".repeat(32)).is_some());
        assert!(parse_key("abc").is_none());
        assert!(parse_key(&"zz".repeat(32)).is_none());
        let c = Config::for_tests(PathBuf::from("."));
        assert_ne!(c.instance_secret("a", 1), c.instance_secret("a", 2));
        assert_ne!(c.instance_secret("a", 1), c.instance_secret("b", 1));
    }

    #[test]
    fn proxy_header_only_from_private_peers() {
        let mut c = Config::for_tests(PathBuf::from("."));
        c.client_ip_header = Some("x-real-ip".into());
        let mut h = axum::http::HeaderMap::new();
        h.insert("x-real-ip", "203.0.113.9".parse().unwrap());
        assert_eq!(c.client_ip("127.0.0.1:5000".parse().unwrap(), &h).to_string(), "203.0.113.9");
        assert_eq!(c.client_ip("198.51.100.1:5000".parse().unwrap(), &h).to_string(), "198.51.100.1");
    }
}
