//! Shared core for routee's phone companion.
//!
//! The desktop app and the Android app both use this crate, so the security-critical parts
//! exist once:
//!
//! - [`identity`]: each side's long-term Ed25519 key in a self-signed certificate.
//! - [`tls`]: TLS 1.3 limited to the hybrid post-quantum group X25519MLKEM768, with the server
//!   key pinned by fingerprint. There's no web PKI, no session resumption and no classical fallback.
//! - [`server`] / [`client`]: after the TLS handshake, both sides prove they know a shared secret
//!   with an HMAC over the TLS exporter value (channel binding). The secret is either the
//!   one-time pairing token from the QR code or the long-term pairing secret. Symmetric secrets
//!   are safe against quantum attacks, so authentication holds even though the certificates use
//!   classical Ed25519 signatures.
//! - [`frame`] / [`proto`]: the length-prefixed frames and JSON messages of the link.
//! - [`approval`]: the summary of an approval, built from the raw tool input by code (never by
//!   a model), with warnings for hidden characters, bidi controls and lookalike letters.
//! - [`question`]: the multiple-choice questions an agent asks (`ask_user_question`), checked
//!   and answered by the same rules on the desktop and the phone.

pub mod approval;
pub mod client;
pub mod crypto;
pub mod frame;
pub mod identity;
pub mod pairing;
pub mod proto;
pub mod question;
pub mod relay;
pub mod server;
pub mod store;
pub mod tls;

pub use crypto::Secret;
pub use identity::Identity;
pub use pairing::PairingOffer;
pub use store::{DeviceStore, MemoryStore, PairedDevice};

/// Protocol version spoken in [`proto::AuthRequest`]; bump on incompatible changes.
pub const PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("tls: {0}")]
    Tls(#[from] rustls::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("certificate: {0}")]
    Cert(#[from] rcgen::Error),
    #[error("protocol: {0}")]
    Protocol(String),
    /// The other side refused authentication (unknown device, wrong secret, revoked or used token).
    #[error("not authorised")]
    Denied,
    #[error("timed out")]
    Timeout,
    #[error("connection is not post-quantum ({0})")]
    NotPostQuantum(String),
    #[error("device store: {0}")]
    Store(String),
    /// The relay answered, but routee isn't connected to it (or the relay is unreachable).
    #[error("{0}")]
    RelayOffline(String),
    /// The relay refused routee (revoked, re-registered elsewhere, unknown).
    #[error("the relay refused: {0}")]
    RelayRefused(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Seconds since the Unix epoch.
pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}
