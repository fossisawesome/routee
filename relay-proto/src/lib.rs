//! What routee, the phone app and routee-relay say to each other (spec: `docs/relay.md`).
//!
//! The relay only joins byte streams. The link is protected end to end by routee's own link
//! (phone-core), which runs inside those streams unchanged. What's here only decides who may use
//! the relay:
//!
//! - **Redeem** (`POST /v1/redeem`): routee trades a one-time invite for an instance id and a
//!   256-bit relay secret. It signs the invite with its identity key, so it can only register its
//!   own fingerprint.
//! - **Host** (`GET /v1/host`, WebSocket): routee's control socket. It answers a challenge with
//!   [`proof`] over the relay secret, then hears about phones as [`Control::Incoming`].
//! - **Accept** (`GET /v1/accept/{id}`, WebSocket): routee's half of one phone connection, with a
//!   proof for that id in the [`HEADER_INSTANCE`] and [`HEADER_PROOF`] headers.
//! - **Connect** (`GET /v1/connect/{fingerprint}`, WebSocket): a phone asking for the routee with
//!   that key. Phones need no relay credentials: routee's own pairing decides who gets in.
//!
//! The proofs are HMAC-SHA256 over a fixed label and a value. Symmetric secrets are safe against
//! quantum attacks, so this needs no post-quantum signatures.

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

/// Version of this protocol, in the path of every endpoint.
pub const VERSION: u32 = 1;

pub const PATH_REDEEM: &str = "/v1/redeem";
pub const PATH_HOST: &str = "/v1/host";
pub const PATH_ACCEPT: &str = "/v1/accept/";
pub const PATH_CONNECT: &str = "/v1/connect/";

pub const HEADER_INSTANCE: &str = "x-routee-instance";
pub const HEADER_PROOF: &str = "x-routee-proof";

pub const LABEL_REDEEM: &[u8] = b"routee-relay redeem v1\0";
pub const LABEL_HOST: &[u8] = b"routee-relay host v1\0";
pub const LABEL_ACCEPT: &[u8] = b"routee-relay accept v1\0";

/// Longest WebSocket message either side sends or accepts (an audio or control frame is far
/// smaller).
pub const MAX_MESSAGE: usize = 256 * 1024;

/// routee asks to join the relay with an invite.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedeemRequest {
    pub invite: String,
    /// Shown on the relay's admin page, e.g. the PC's host name.
    pub name: String,
    /// routee's identity certificate (DER, standard base64). Its SHA-256 is the fingerprint phones
    /// ask for.
    pub cert: String,
    /// Ed25519 signature of [`redeem_message`] by that certificate's key (standard base64).
    pub signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedeemReply {
    pub instance_id: String,
    /// The relay secret (standard base64). Kept in the OS keychain.
    pub secret: String,
}

/// An error answer from the relay's HTTP endpoints.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorReply {
    pub error: String,
}

/// An invite code as typed or pasted, reduced to what counts: lower case, no spaces or dashes.
pub fn normalise_invite(code: &str) -> String {
    code.chars().filter(|c| !c.is_whitespace() && *c != '-').flat_map(char::to_lowercase).collect()
}

/// The bytes routee signs to redeem an invite (given normalised).
pub fn redeem_message(invite: &str) -> Vec<u8> {
    [LABEL_REDEEM, invite.as_bytes()].concat()
}

/// Messages on the host control socket (JSON text messages).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Control {
    /// Relay → routee, first: prove the relay secret over this nonce (hex).
    Challenge { nonce: String },
    /// routee → relay.
    Hello { instance_id: String, proof: String },
    /// Relay → routee: registered; phones can reach it now.
    Ready { name: String },
    /// Relay → routee: a phone is waiting. Open `PATH_ACCEPT` + id within [`ACCEPT_WINDOW_SECS`].
    Incoming { id: String },
    /// Relay → routee: refused (unknown instance, wrong proof, revoked). The socket closes after.
    Refused { reason: String },
}

/// How long a waiting phone is held for routee's accept socket.
pub const ACCEPT_WINDOW_SECS: u64 = 10;

/// HMAC-SHA256(secret, label || value), lowercase hex.
pub fn proof(secret: &[u8], label: &[u8], value: &[u8]) -> String {
    let mut m = <Hmac<Sha256> as Mac>::new_from_slice(secret).expect("HMAC takes any key length");
    m.update(label);
    m.update(value);
    hex(&m.finalize().into_bytes())
}

/// Constant-time check of a [`proof`].
pub fn verify(secret: &[u8], label: &[u8], value: &[u8], claimed: &str) -> bool {
    use subtle::ConstantTimeEq;
    let want = proof(secret, label, value);
    want.len() == claimed.len() && bool::from(want.as_bytes().ct_eq(claimed.as_bytes()))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A routee fingerprint: lowercase hex SHA-256, 64 characters.
pub fn is_fingerprint(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Turns a relay address as typed (`relay.example.com`, `https://…`, `wss://…`) into its
/// WebSocket base, `wss://host[:port]` with no path. Plain `ws://` is only allowed for loopback
/// addresses, for testing: the relay secret is handed out over this connection.
pub fn normalise_url(input: &str) -> Result<String, String> {
    let s = input.trim().trim_end_matches('/');
    if s.is_empty() {
        return Err("enter the relay's address".into());
    }
    let (scheme, rest) = match s.split_once("://") {
        Some((sch, rest)) => (sch.to_ascii_lowercase(), rest),
        None => ("wss".to_string(), s),
    };
    let secure = match scheme.as_str() {
        "wss" | "https" => true,
        "ws" | "http" => false,
        other => return Err(format!("{other}:// isn't a relay address; use https:// or wss://")),
    };
    if rest.contains('/') || rest.contains('?') || rest.contains('#') || rest.contains('@') {
        return Err("the relay address is just a host name (and port), with no path".into());
    }
    // host, host:port, [v6] or [v6]:port
    let (host, port) = if let Some(r) = rest.strip_prefix('[') {
        let (h, after) = r.split_once(']').ok_or("that relay address has an unclosed [")?;
        (h, after.strip_prefix(':'))
    } else {
        match rest.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (rest, None),
        }
    };
    if port.is_some_and(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()) || p.parse::<u16>().is_err()) {
        return Err("the relay's port must be a number".into());
    }
    if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':')) {
        return Err("that relay address has characters a host name can't have".into());
    }
    let loopback = host == "localhost" || host == "127.0.0.1" || host == "::1";
    if !secure && !loopback {
        return Err("the relay must use https (wss); plain ws is only for testing on this machine".into());
    }
    Ok(format!("{}://{}", if secure { "wss" } else { "ws" }, rest.to_ascii_lowercase()))
}

/// The host part of a normalised relay URL, for showing ("relay.example.com").
pub fn host_of(url: &str) -> &str {
    url.split_once("://").map_or(url, |(_, r)| r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proofs_check_label_value_and_secret() {
        let p = proof(b"secret", LABEL_HOST, b"nonce");
        assert!(verify(b"secret", LABEL_HOST, b"nonce", &p));
        assert!(!verify(b"secret", LABEL_ACCEPT, b"nonce", &p));
        assert!(!verify(b"secret", LABEL_HOST, b"other", &p));
        assert!(!verify(b"wrong", LABEL_HOST, b"nonce", &p));
        assert!(!verify(b"secret", LABEL_HOST, b"nonce", &p[..10]));
    }

    #[test]
    fn control_messages_are_tagged() {
        let m = Control::Incoming { id: "abc".into() };
        let j = serde_json::to_string(&m).unwrap();
        assert_eq!(j, r#"{"t":"incoming","id":"abc"}"#);
        assert_eq!(serde_json::from_str::<Control>(&j).unwrap(), m);
    }

    #[test]
    fn urls_are_normalised() {
        assert_eq!(normalise_url("relay.example.com").unwrap(), "wss://relay.example.com");
        assert_eq!(normalise_url("https://Relay.Example.com/").unwrap(), "wss://relay.example.com");
        assert_eq!(normalise_url("wss://relay.example.com:8443").unwrap(), "wss://relay.example.com:8443");
        assert_eq!(normalise_url("ws://127.0.0.1:47700").unwrap(), "ws://127.0.0.1:47700");
        assert!(normalise_url("ws://relay.example.com").is_err());
        assert!(normalise_url("http://192.168.1.5").is_err());
        assert!(normalise_url("wss://relay.example.com/v1").is_err());
        assert!(normalise_url("wss://user@relay.example.com").is_err());
        assert!(normalise_url("ftp://x").is_err());
        assert!(normalise_url("").is_err());
        assert_eq!(host_of("wss://relay.example.com"), "relay.example.com");
    }

    #[test]
    fn fingerprints() {
        assert!(is_fingerprint(&"ab".repeat(32)));
        assert!(!is_fingerprint(&"AB".repeat(32)));
        assert!(!is_fingerprint("abc"));
    }
}
