//! Where the phone feature keeps its keys and paired devices.
//!
//! Per the security spec, secrets live only in the OS keychain: routee's private key and each
//! device's long-term pairing secret. The certificate and the device list (names,
//! fingerprints, dates) aren't secret and go in `~/.routee/phone/`.

use crate::config::routee_home;
use routee_phone_core::store::{DeviceStore, MemoryStore, PairedDevice};
use routee_phone_core::{Identity, Secret};
use std::path::PathBuf;

/// Keychain service name. A routee run with its own `ROUTEE_HOME` (development, tests) gets
/// its own name, so it can never replace the identity of the normal install.
fn service() -> String {
    match std::env::var("ROUTEE_HOME") {
        Ok(home) if !home.is_empty() => format!("routee-phone:{home}"),
        _ => "routee-phone".into(),
    }
}
const IDENTITY_KEY: &str = "identity-key";

pub trait Vault: Send + Sync {
    fn get(&self, key: &str) -> Option<String>;
    fn set(&self, key: &str, value: &str) -> Result<(), String>;
    fn delete(&self, key: &str);
}

/// The OS keychain: Keychain on macOS, Credential Manager on Windows, Secret Service on Linux.
pub struct Keychain;

impl Vault for Keychain {
    fn get(&self, key: &str) -> Option<String> {
        keyring::Entry::new(&service(), key).ok()?.get_password().ok()
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        keyring::Entry::new(&service(), key).and_then(|e| e.set_password(value)).map_err(|e| format!("keychain: {e}"))
    }

    fn delete(&self, key: &str) {
        if let Ok(e) = keyring::Entry::new(&service(), key) {
            let _ = e.delete_credential();
        }
    }
}

/// An in-memory vault for tests.
#[cfg(test)]
#[derive(Default)]
pub struct MemVault(std::sync::Mutex<std::collections::HashMap<String, String>>);

#[cfg(test)]
impl Vault for MemVault {
    fn get(&self, key: &str) -> Option<String> {
        self.0.lock().unwrap().get(key).cloned()
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        self.0.lock().unwrap().insert(key.into(), value.into());
        Ok(())
    }

    fn delete(&self, key: &str) {
        self.0.lock().unwrap().remove(key);
    }
}

const RELAY_KEY: &str = "relay";

/// What joining a relay gave routee. Kept in the keychain as one entry, with the relay's
/// address, so a hand-edited `relay_url` can't pair the secret with another relay.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RelayCreds {
    pub url: String,
    pub instance_id: String,
    /// Hex.
    pub secret: String,
}

impl RelayCreds {
    pub fn secret_bytes(&self) -> Option<Vec<u8>> {
        let s = self.secret.as_bytes();
        if s.len() % 2 != 0 {
            return None;
        }
        s.chunks(2).map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok()).collect()
    }

    pub fn new(url: String, instance_id: String, secret: &[u8]) -> Self {
        Self { url, instance_id, secret: secret.iter().map(|b| format!("{b:02x}")).collect() }
    }
}

pub fn load_relay(vault: &dyn Vault) -> Option<RelayCreds> {
    serde_json::from_str(&vault.get(RELAY_KEY)?).ok()
}

pub fn save_relay(vault: &dyn Vault, c: &RelayCreds) -> Result<(), String> {
    vault.set(RELAY_KEY, &serde_json::to_string(c).expect("serialises"))
}

pub fn forget_relay(vault: &dyn Vault) {
    vault.delete(RELAY_KEY);
}

pub fn phone_dir() -> PathBuf {
    routee_home().join("phone")
}

fn device_key(id: &str) -> String {
    format!("device:{id}")
}

fn write_private(path: &PathBuf, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(tmp, path)
}

/// Loads routee's phone identity, or makes one. If the certificate or its key is missing, a new
/// identity is made. Phones paired with the old one can't connect any more (they pinned its
/// fingerprint), so `fresh` is true and the caller drops the old devices.
pub fn load_identity(dir: &PathBuf, vault: &dyn Vault) -> Result<(Identity, bool), String> {
    let cert_path = dir.join("identity.der");
    if let (Ok(cert), Some(key)) = (std::fs::read(&cert_path), vault.get(IDENTITY_KEY)) {
        if let Ok(key) = routee_phone_core::crypto::b64_decode(&key) {
            return Ok((Identity::from_parts(cert, key), false));
        }
    }
    let id = Identity::generate("routee desktop").map_err(|e| e.to_string())?;
    vault.set(IDENTITY_KEY, &routee_phone_core::crypto::b64(id.key_pkcs8()))?;
    write_private(&cert_path, id.cert_der()).map_err(|e| e.to_string())?;
    Ok((id, true))
}

/// Paired devices: metadata in `devices.json`, secrets in the vault, cached in memory.
pub struct DesktopStore {
    path: PathBuf,
    vault: Box<dyn Vault>,
    cache: MemoryStore,
}

impl DesktopStore {
    /// Loads the device list. A device whose secret is missing from the vault is dropped.
    pub fn load(dir: &PathBuf, vault: Box<dyn Vault>) -> Self {
        let path = dir.join("devices.json");
        let cache = MemoryStore::default();
        let devices: Vec<PairedDevice> = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        for d in devices {
            if let Some(secret) = vault.get(&device_key(&d.id)).and_then(|s| Secret::from_b64(&s).ok()) {
                let _ = cache.add(d, secret);
            }
        }
        Self { path, vault, cache }
    }

    fn save(&self) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(&self.cache.list()).map_err(|e| e.to_string())?;
        write_private(&self.path, &json).map_err(|e| e.to_string())
    }

    /// Removes every device (used when routee's identity is replaced).
    pub fn clear(&self) {
        for d in self.cache.list() {
            self.revoke(&d.id);
        }
    }
}

impl DeviceStore for DesktopStore {
    fn by_fingerprint(&self, fingerprint: &str) -> Option<(PairedDevice, Secret)> {
        self.cache.by_fingerprint(fingerprint)
    }

    fn add(&self, mut device: PairedDevice, secret: Secret) -> Result<(), String> {
        device.name = crate::config::clip(&device.name, crate::config::MAX_NAME);
        // The same phone pairing again replaces its old entry, secret included.
        if let Some((old, _)) = self.cache.by_fingerprint(&device.fingerprint) {
            self.vault.delete(&device_key(&old.id));
        }
        self.vault.set(&device_key(&device.id), &secret.to_b64())?;
        self.cache.add(device, secret)?;
        self.save()
    }

    fn touch(&self, id: &str, at: u64) {
        self.cache.touch(id, at);
        let _ = self.save();
    }

    fn revoke(&self, id: &str) -> bool {
        self.vault.delete(&device_key(id));
        let existed = self.cache.revoke(id);
        let _ = self.save();
        existed
    }

    fn list(&self) -> Vec<PairedDevice> {
        self.cache.list()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("routee-phone-test-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A vault shared between two store instances, standing in for the keychain across restarts.
    #[derive(Clone, Default)]
    struct Shared(std::sync::Arc<MemVault>);
    impl Vault for Shared {
        fn get(&self, k: &str) -> Option<String> {
            self.0.get(k)
        }
        fn set(&self, k: &str, v: &str) -> Result<(), String> {
            self.0.set(k, v)
        }
        fn delete(&self, k: &str) {
            self.0.delete(k)
        }
    }

    fn device(id: &str, fp: &str) -> PairedDevice {
        PairedDevice { id: id.into(), name: "Pixel".into(), fingerprint: fp.into(), paired_at: 1, last_seen: None }
    }

    #[test]
    fn a_long_device_name_is_clipped_on_save() {
        let dir = tmp_dir("clip");
        let vault = Shared::default();
        let s = DesktopStore::load(&dir, Box::new(vault.clone()));
        let mut d = device("d1", "fp1");
        d.name = "é".repeat(500);
        s.add(d, Secret::generate()).unwrap();
        assert_eq!(s.list()[0].name.chars().count(), crate::config::MAX_NAME);
        let again = DesktopStore::load(&dir, Box::new(vault));
        assert_eq!(again.list()[0].name.chars().count(), crate::config::MAX_NAME);
    }

    #[test]
    fn devices_survive_a_restart_and_secrets_stay_out_of_the_file() {
        let dir = tmp_dir("restart");
        let vault = Shared::default();
        let s = DesktopStore::load(&dir, Box::new(vault.clone()));
        let secret = Secret::generate();
        s.add(device("d1", "fp1"), secret.clone()).unwrap();
        let file = std::fs::read_to_string(dir.join("devices.json")).unwrap();
        assert!(file.contains("fp1"));
        assert!(!file.contains(&secret.to_b64()), "the secret must not be written to disk");

        let again = DesktopStore::load(&dir, Box::new(vault.clone()));
        let (d, sec) = again.by_fingerprint("fp1").unwrap();
        assert_eq!(d.id, "d1");
        assert_eq!(sec.as_bytes(), secret.as_bytes());
    }

    #[test]
    fn revoke_removes_the_secret_and_a_missing_secret_drops_the_device() {
        let dir = tmp_dir("revoke");
        let vault = Shared::default();
        let s = DesktopStore::load(&dir, Box::new(vault.clone()));
        s.add(device("d1", "fp1"), Secret::generate()).unwrap();
        s.add(device("d2", "fp2"), Secret::generate()).unwrap();
        assert!(s.revoke("d1"));
        assert!(vault.get("device:d1").is_none());
        vault.delete("device:d2");
        let again = DesktopStore::load(&dir, Box::new(vault));
        assert!(again.list().is_empty());
    }

    #[test]
    fn repairing_a_phone_replaces_its_entry() {
        let dir = tmp_dir("repair");
        let vault = Shared::default();
        let s = DesktopStore::load(&dir, Box::new(vault.clone()));
        s.add(device("old", "fp"), Secret::generate()).unwrap();
        s.add(device("new", "fp"), Secret::generate()).unwrap();
        assert_eq!(s.list().len(), 1);
        assert!(vault.get("device:old").is_none());
    }

    #[test]
    fn identity_is_kept_and_remade_when_its_key_is_gone() {
        let dir = tmp_dir("identity");
        let vault = MemVault::default();
        let (a, fresh) = load_identity(&dir, &vault).unwrap();
        assert!(fresh);
        let (b, fresh) = load_identity(&dir, &vault).unwrap();
        assert!(!fresh);
        assert_eq!(a.fingerprint(), b.fingerprint());
        vault.delete(IDENTITY_KEY);
        let (c, fresh) = load_identity(&dir, &vault).unwrap();
        assert!(fresh);
        assert_ne!(c.fingerprint(), a.fingerprint());
    }

    #[test]
    fn relay_creds_round_trip() {
        let v = MemVault::default();
        assert!(load_relay(&v).is_none());
        let c = RelayCreds::new("wss://relay.example.com".into(), "id-1".into(), &[0, 1, 0xab, 0xff]);
        assert_eq!(c.secret, "0001abff");
        save_relay(&v, &c).unwrap();
        let back = load_relay(&v).unwrap();
        assert_eq!(back, c);
        assert_eq!(back.secret_bytes().unwrap(), vec![0, 1, 0xab, 0xff]);
        forget_relay(&v);
        assert!(load_relay(&v).is_none());
    }
}