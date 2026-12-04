//! Who's connected: routee instances on their control sockets, phones waiting for routee's
//! accept socket, and the streams being spliced. Plus per-address rate limits and the traffic
//! count.

use crate::App;
use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use routee_relay_proto::Control;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};

/// A spliced connection with nothing in either direction for this long is closed. Phones ping
/// every 20 s, so this only catches dead links.
pub const IDLE: Duration = Duration::from_secs(120);

pub struct Host {
    pub instance_id: String,
    /// Tells this host's control loop to send something (or, with `None`, to close).
    pub tx: mpsc::UnboundedSender<Option<Control>>,
    /// Which control socket this is: a newer one for the same instance replaces it.
    pub conn: u64,
    pub phones: Arc<AtomicUsize>,
}

struct Waiting {
    instance_id: String,
    give: oneshot::Sender<WebSocket>,
}

#[derive(Default)]
pub struct Hub {
    /// By fingerprint.
    hosts: Mutex<HashMap<String, Host>>,
    waiting: Mutex<HashMap<String, Waiting>>,
    traffic: Mutex<HashMap<String, u64>>,
    limits: Mutex<HashMap<(IpAddr, &'static str), Bucket>>,
    next_conn: AtomicU64,
}

/// A token bucket: `burst` at once, refilled at `per_min` a minute.
struct Bucket {
    tokens: f64,
    at: Instant,
}

impl Hub {
    pub fn next_conn(&self) -> u64 {
        self.next_conn.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Registers a host, closing an older control socket of the same instance.
    pub fn add_host(&self, fingerprint: &str, host: Host) {
        if let Some(old) = self.hosts.lock().unwrap().insert(fingerprint.to_string(), host) {
            let _ = old.tx.send(None);
        }
    }

    /// Removes a host, unless a newer socket has replaced it.
    pub fn remove_host(&self, fingerprint: &str, conn: u64) {
        let mut h = self.hosts.lock().unwrap();
        if h.get(fingerprint).is_some_and(|x| x.conn == conn) {
            h.remove(fingerprint);
        }
    }

    /// Closes the control socket of a revoked instance.
    pub fn kick(&self, instance_id: &str, reason: &str) {
        let mut h = self.hosts.lock().unwrap();
        h.retain(|_, host| {
            if host.instance_id == instance_id {
                let _ = host.tx.send(Some(Control::Refused { reason: reason.into() }));
                let _ = host.tx.send(None);
                false
            } else {
                true
            }
        });
    }

    pub fn online(&self) -> HashMap<String, usize> {
        self.hosts.lock().unwrap().values().map(|h| (h.instance_id.clone(), h.phones.load(Ordering::Relaxed))).collect()
    }

    /// For a phone asking for `fingerprint`: the host's instance, its notifier and phone count,
    /// or why not.
    pub fn host_for(&self, fingerprint: &str) -> Option<(String, mpsc::UnboundedSender<Option<Control>>, Arc<AtomicUsize>)> {
        self.hosts.lock().unwrap().get(fingerprint).map(|h| (h.instance_id.clone(), h.tx.clone(), h.phones.clone()))
    }

    /// A phone waits for routee's accept socket under `id`.
    pub fn wait(&self, id: &str, instance_id: &str) -> oneshot::Receiver<WebSocket> {
        let (give, take) = oneshot::channel();
        self.waiting.lock().unwrap().insert(id.to_string(), Waiting { instance_id: instance_id.to_string(), give });
        take
    }

    pub fn stop_waiting(&self, id: &str) {
        self.waiting.lock().unwrap().remove(id);
    }

    /// routee's accept socket for `id` arrived: true if a phone of that instance was waiting.
    pub fn is_waiting(&self, id: &str, instance_id: &str) -> bool {
        self.waiting.lock().unwrap().get(id).is_some_and(|w| w.instance_id == instance_id)
    }

    pub fn deliver(&self, id: &str, instance_id: &str, socket: WebSocket) {
        let w = {
            let mut g = self.waiting.lock().unwrap();
            match g.get(id) {
                Some(w) if w.instance_id == instance_id => g.remove(id),
                _ => None,
            }
        };
        if let Some(w) = w {
            let _ = w.give.send(socket);
        }
    }

    /// True if `ip` may do one more `what` (a token bucket per address and kind).
    pub fn allow(&self, ip: IpAddr, what: &'static str, burst: f64, per_min: f64) -> bool {
        let mut g = self.limits.lock().unwrap();
        let now = Instant::now();
        if g.len() > 50_000 {
            g.retain(|_, b| now.duration_since(b.at) < Duration::from_secs(600));
        }
        let b = g.entry((ip, what)).or_insert(Bucket { tokens: burst, at: now });
        b.tokens = (b.tokens + now.duration_since(b.at).as_secs_f64() * per_min / 60.0).min(burst);
        b.at = now;
        if b.tokens >= 1.0 {
            b.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    pub fn count(&self, instance_id: &str, bytes: u64) {
        *self.traffic.lock().unwrap().entry(instance_id.to_string()).or_default() += bytes;
    }

    /// Writes the traffic counted since the last flush.
    pub fn flush(&self, db: &crate::db::Db) {
        let pending: Vec<(String, u64)> = self.traffic.lock().unwrap().drain().collect();
        let month = crate::db::month(crate::now());
        for (id, bytes) in pending {
            db.add_traffic(&id, &month, bytes);
        }
    }
}

pub fn spawn_flusher(app: Arc<App>) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            app.hub.flush(&app.db);
        }
    });
}

/// Joins a phone's socket and routee's accept socket until either closes or both go quiet.
/// Only binary messages are passed on; the relay never looks inside them.
pub async fn splice(app: Arc<App>, instance_id: String, phone: WebSocket, host: WebSocket) {
    let (mut p_tx, mut p_rx) = phone.split();
    let (mut h_tx, mut h_rx) = host.split();
    let mut bytes: u64 = 0;
    loop {
        let next = tokio::time::timeout(IDLE, async {
            tokio::select! {
                m = p_rx.next() => (true, m),
                m = h_rx.next() => (false, m),
            }
        })
        .await;
        let Ok((from_phone, msg)) = next else { break };
        match msg {
            Some(Ok(Message::Binary(b))) => {
                bytes += b.len() as u64;
                let sent = if from_phone { h_tx.send(Message::Binary(b)).await } else { p_tx.send(Message::Binary(b)).await };
                if sent.is_err() {
                    break;
                }
            }
            // Pings are answered by the WebSocket layer; text has no meaning here.
            Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Text(_))) => {}
            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
        }
        if bytes >= 1 << 20 {
            app.hub.count(&instance_id, bytes);
            bytes = 0;
        }
    }
    app.hub.count(&instance_id, bytes);
    let _ = p_tx.send(Message::Close(None)).await;
    let _ = h_tx.send(Message::Close(None)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limit_buckets() {
        let hub = Hub::default();
        let ip: IpAddr = "203.0.113.5".parse().unwrap();
        assert!(hub.allow(ip, "x", 2.0, 1.0));
        assert!(hub.allow(ip, "x", 2.0, 1.0));
        assert!(!hub.allow(ip, "x", 2.0, 1.0));
        // Separate per kind and per address.
        assert!(hub.allow(ip, "y", 2.0, 1.0));
        assert!(hub.allow("203.0.113.6".parse().unwrap(), "x", 2.0, 1.0));
    }
}
