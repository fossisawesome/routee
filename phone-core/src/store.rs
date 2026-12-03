//! Paired devices.
//!
//! Metadata ([`PairedDevice`]) can live in routee's config. Secrets are passed separately so the
//! desktop store can keep them in the OS keychain, per the security spec.

use crate::crypto::Secret;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedDevice {
    pub id: String,
    pub name: String,
    /// Hex SHA-256 of the device's certificate.
    pub fingerprint: String,
    pub paired_at: u64,
    pub last_seen: Option<u64>,
}

pub trait DeviceStore: Send + Sync {
    /// The device with this certificate fingerprint and its long-term secret.
    fn by_fingerprint(&self, fingerprint: &str) -> Option<(PairedDevice, Secret)>;
    /// Adds a device. A device with the same fingerprint (the same phone pairing again) is replaced.
    fn add(&self, device: PairedDevice, secret: Secret) -> Result<(), String>;
    fn touch(&self, id: &str, at: u64);
    /// Removes the device and its secret. Returns whether it existed. This only stops new
    /// connections: the caller (routee's listener) must also close any open connection for
    /// this device id.
    fn revoke(&self, id: &str) -> bool;
    fn list(&self) -> Vec<PairedDevice>;
}

/// An in-memory store, for tests and as the cache behind a persistent store.
#[derive(Default)]
pub struct MemoryStore(Mutex<Vec<(PairedDevice, Secret)>>);

impl DeviceStore for MemoryStore {
    fn by_fingerprint(&self, fingerprint: &str) -> Option<(PairedDevice, Secret)> {
        self.0.lock().unwrap().iter().find(|(d, _)| d.fingerprint == fingerprint).cloned()
    }

    fn add(&self, device: PairedDevice, secret: Secret) -> Result<(), String> {
        let mut v = self.0.lock().unwrap();
        v.retain(|(d, _)| d.fingerprint != device.fingerprint);
        v.push((device, secret));
        Ok(())
    }

    fn touch(&self, id: &str, at: u64) {
        if let Some((d, _)) = self.0.lock().unwrap().iter_mut().find(|(d, _)| d.id == id) {
            d.last_seen = Some(at);
        }
    }

    fn revoke(&self, id: &str) -> bool {
        let mut v = self.0.lock().unwrap();
        let before = v.len();
        v.retain(|(d, _)| d.id != id);
        v.len() != before
    }

    fn list(&self) -> Vec<PairedDevice> {
        self.0.lock().unwrap().iter().map(|(d, _)| d.clone()).collect()
    }
}
