//! Authenticator-app codes (RFC 6238: SHA-1, 30 s, 6 digits), and sealing their secret at rest.

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha1::Sha1;

pub const STEP: i64 = 30;

pub fn new_secret() -> [u8; 20] {
    let mut s = [0u8; 20];
    rand::thread_rng().fill_bytes(&mut s);
    s
}

pub fn code_at(secret: &[u8], step: i64) -> u32 {
    let mut m = <Hmac<Sha1> as Mac>::new_from_slice(secret).expect("any key length");
    m.update(&(step as u64).to_be_bytes());
    let h = m.finalize().into_bytes();
    let off = (h[19] & 0x0f) as usize;
    let bin = u32::from_be_bytes([h[off] & 0x7f, h[off + 1], h[off + 2], h[off + 3]]);
    bin % 1_000_000
}

/// The step a code matches, allowing one step of clock drift either way. Steps at or before
/// `last_used` are refused, so a code can't be used twice.
pub fn check(secret: &[u8], code: &str, now: i64, last_used: i64) -> Option<i64> {
    let code = code.trim().replace(' ', "");
    if code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let want: u32 = code.parse().ok()?;
    let step = now / STEP;
    [step - 1, step, step + 1].into_iter().find(|s| *s > last_used && code_at(secret, *s) == want)
}

pub fn base32(bytes: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = String::new();
    let mut buf: u32 = 0;
    let mut bits = 0;
    for &b in bytes {
        buf = (buf << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            out.push(A[((buf >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        out.push(A[((buf << (5 - bits)) & 31) as usize] as char);
    }
    out
}

pub fn uri(username: &str, secret: &[u8]) -> String {
    let user: String = username.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')).collect();
    format!("otpauth://totp/routee-relay:{user}?secret={}&issuer=routee-relay&algorithm=SHA1&digits=6&period=30", base32(secret))
}

pub fn seal(key: &[u8; 32], secret: &[u8]) -> Vec<u8> {
    let mut nonce = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut nonce);
    let c = ChaCha20Poly1305::new(key.into());
    let mut out = nonce.to_vec();
    out.extend(c.encrypt(Nonce::from_slice(&nonce), secret).expect("encrypting can't fail"));
    out
}

pub fn open(key: &[u8; 32], sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < 12 {
        return None;
    }
    ChaCha20Poly1305::new(key.into()).decrypt(Nonce::from_slice(&sealed[..12]), &sealed[12..]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6238_vector() {
        // RFC 6238 appendix B, SHA-1, T = 59 s: 94287082 (8 digits), so 287082 for 6.
        assert_eq!(code_at(b"12345678901234567890", 59 / 30), 287_082);
        assert_eq!(code_at(b"12345678901234567890", 1_111_111_109 / 30), 81_804);
    }

    #[test]
    fn codes_work_once_with_drift() {
        let s = new_secret();
        let now = 1_000_000;
        let c = format!("{:06}", code_at(&s, now / STEP - 1));
        let step = check(&s, &c, now, 0).unwrap();
        assert!(check(&s, &c, now, step).is_none(), "a code works once");
        assert!(check(&s, "abcdef", now, 0).is_none());
    }

    #[test]
    fn base32_and_seal() {
        assert_eq!(base32(b"foobar"), "MZXW6YTBOI");
        let k = [3u8; 32];
        let sealed = seal(&k, b"secret");
        assert_eq!(open(&k, &sealed).unwrap(), b"secret");
        assert!(open(&[4u8; 32], &sealed).is_none());
    }
}
