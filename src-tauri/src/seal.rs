//! Session transcripts at rest: secrets are redacted, then the file is sealed with AES-256-GCM
//! under a key kept in the OS keychain (security spec: "Transcripts").
//!
//! - **Redaction** replaces well-known secret shapes (API keys, tokens, private key blocks) with
//!   `[redacted]` in what is written to disk. It is a net, not a guarantee: a secret in an
//!   unusual shape gets through, which is why the file is also sealed.
//! - **Sealing** writes `RTS1` + a random 12-byte nonce + the ciphertext and tag. AES-256 is
//!   safe against quantum attacks. The key is 32 random bytes, made on first use.
//! - **No keychain, no sealing.** If the keychain can't be read or written, files are saved as
//!   plain JSON as before, rather than losing the session. Files written before sealing existed
//!   still open, and are sealed the next time they're saved.
//! - **Owner-only.** On Unix, the folder and files are mode 700 and 600. On Windows they inherit
//!   the user profile's access list.
//! - Tests never touch the keychain, so they write plain files.

use aws_lc_rs::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use aws_lc_rs::rand::fill;
use regex::Regex;
use std::sync::OnceLock;

const MAGIC: &[u8; 4] = b"RTS1";

/// Replaces secret-shaped text. The replacements hold no quotes or backslashes, so the result of
/// redacting serialised JSON is still valid JSON.
pub fn redact(text: &str) -> String {
    static RES: OnceLock<Vec<Regex>> = OnceLock::new();
    let res = RES.get_or_init(|| {
        [
            // PEM blocks, as they look inside JSON strings (newlines escaped) or raw.
            r"-----BEGIN [A-Z ]*PRIVATE KEY-----.*?-----END [A-Z ]*PRIVATE KEY-----",
            // Provider keys and tokens with a recognisable prefix.
            r"\bsk-(?:ant-|proj-|or-)?[A-Za-z0-9_\-]{20,}",
            r"\bgh[pousr]_[A-Za-z0-9]{30,}",
            r"\bgithub_pat_[A-Za-z0-9_]{40,}",
            r"\bAKIA[0-9A-Z]{16}\b",
            r"\bAIza[0-9A-Za-z_\-]{35}",
            r"\bxox[abprs]-[A-Za-z0-9\-]{10,}",
            r"\bhf_[A-Za-z0-9]{30,}",
            // Bearer tokens, and secrets assigned in .env or header style.
            r"(?i)\bbearer\s+[A-Za-z0-9._\-]{20,}",
            r"(?i)(api[_-]?key|secret|token|password|passwd)(\s*[:=]\s*|\\?['\x22]\s*:\s*\\?['\x22])[^\s'\x22\\,;]{8,}",
        ]
        .iter()
        .map(|p| Regex::new(p).expect("redaction pattern"))
        .collect()
    });
    let mut out = text.to_string();
    for (i, re) in res.iter().enumerate() {
        out = if i == res.len() - 1 {
            // Keep the name of the setting; drop only its value.
            re.replace_all(&out, "$1$2[redacted]").into_owned()
        } else {
            re.replace_all(&out, "[redacted]").into_owned()
        };
    }
    out
}

pub fn seal(key: &[u8; 32], plain: &[u8]) -> Option<Vec<u8>> {
    let mut nonce = [0u8; 12];
    fill(&mut nonce).ok()?;
    let k = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).ok()?);
    let mut buf = plain.to_vec();
    k.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(MAGIC), &mut buf).ok()?;
    let mut out = Vec::with_capacity(4 + 12 + buf.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&buf);
    Some(out)
}

pub fn is_sealed(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

/// `None` when the bytes aren't sealed, the key is wrong, or they were changed.
pub fn open(key: &[u8; 32], bytes: &[u8]) -> Option<Vec<u8>> {
    if !is_sealed(bytes) || bytes.len() < 4 + 12 + 16 {
        return None;
    }
    let nonce = Nonce::try_assume_unique_for_key(&bytes[4..16]).ok()?;
    let k = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).ok()?);
    let mut buf = bytes[16..].to_vec();
    let plain = k.open_in_place(nonce, Aad::from(MAGIC), &mut buf).ok()?;
    Some(plain.to_vec())
}

/// The transcript key from the OS keychain, made on first use. `None` if there's no keychain.
#[cfg(not(test))]
pub fn key() -> Option<[u8; 32]> {
    static KEY: OnceLock<Option<[u8; 32]>> = OnceLock::new();
    *KEY.get_or_init(|| {
        let entry = keyring::Entry::new("routee-transcripts", "key").ok()?;
        if let Ok(hex) = entry.get_password() {
            if let Some(k) = from_hex(&hex) {
                return Some(k);
            }
        }
        let mut k = [0u8; 32];
        fill(&mut k).ok()?;
        entry.set_password(&to_hex(&k)).ok()?;
        Some(k)
    })
}

#[cfg(test)]
pub fn key() -> Option<[u8; 32]> {
    None
}

#[allow(dead_code)]
fn to_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[allow(dead_code)]
fn from_hex(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_bytes_open_only_with_the_key_and_unchanged() {
        let key = [7u8; 32];
        let sealed = seal(&key, b"hello transcript").unwrap();
        assert!(is_sealed(&sealed));
        assert!(!String::from_utf8_lossy(&sealed).contains("hello"));
        assert_eq!(open(&key, &sealed).unwrap(), b"hello transcript");
        assert!(open(&[8u8; 32], &sealed).is_none());
        let mut bad = sealed.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(open(&key, &bad).is_none());
        assert!(open(&key, b"{\"plain\":true}").is_none());
        // Two seals of the same text differ (fresh nonce).
        assert_ne!(seal(&key, b"x").unwrap(), seal(&key, b"x").unwrap());
    }

    #[test]
    fn secrets_are_redacted_and_json_stays_valid() {
        let json = serde_json::json!({
            "a": "key sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789 in a message",
            "b": "token ghp_abcdefghijklmnopqrstuvwxyz0123456789ABCD here",
            "c": "AWS AKIAABCDEFGHIJKLMNOP and Bearer abcdefghijklmnopqrstuvwxyz.12345",
            "d": "-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBg\n-----END PRIVATE KEY-----",
            "e": "OPENAI_API_KEY=abcd1234efgh5678 and password: hunter2hunter2",
            "f": "{\"api_key\": \"abcd1234efgh5678\"}",
            "plain": "cargo test --workspace passes, nothing secret here",
        })
        .to_string();
        let red = redact(&json);
        let v: serde_json::Value = serde_json::from_str(&red).expect("still JSON");
        let all = v.to_string();
        for leak in ["abcdefghijklmnopqrstuvwxyz0123456789", "AKIAABCDEFGHIJKLMNOP", "MIIEvQIBADANBg", "abcd1234efgh5678", "hunter2hunter2"] {
            assert!(!all.contains(leak), "{leak} leaked: {all}");
        }
        assert!(all.contains("[redacted]"));
        assert_eq!(v["plain"], "cargo test --workspace passes, nothing secret here");
        assert!(all.contains("OPENAI_API_KEY=[redacted]"));
    }

    #[test]
    fn hex_round_trips() {
        let k = [0xabu8; 32];
        assert_eq!(from_hex(&to_hex(&k)), Some(k));
        assert_eq!(from_hex("zz"), None);
    }
}
