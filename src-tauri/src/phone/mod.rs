//! The phone companion service: pairing, the post-quantum link, the relay and remote control.
//!
//! - **Off by default.** Nothing listens until the user turns the phone link on and picks private
//!   addresses to listen on (see [`net`]), or joins a relay (docs/relay.md): then routee holds
//!   one outgoing connection to it and phones reach routee through it, on any network.
//! - **Connections.** Each paired phone keeps one authenticated link open (post-quantum TLS plus
//!   channel binding, from `routee-phone-core`). Revoking a device drops it from the store and
//!   closes its open link.
//! - **Remote control.** The app lists sessions and approvals, shows transcripts, and sends
//!   prompts and approval taps, under the rules in [`remote`].
//! - **Notifications.** The service watches the engine's events (approvals, turns ending, clarify
//!   questions) and sends the app a notification when you're away.

pub mod artifact;
pub mod idle;
pub mod net;
pub mod remote;
pub mod store;
pub mod theme;
pub mod upload;

/// Where uploaded files wait for a prompt. Wiped when routee starts.
fn upload_root() -> std::path::PathBuf {
    crate::config::routee_home().join("phone-uploads")
}

use crate::engine::{Engine, UiEvent};
use crate::guard::{command_concern, Guard};
use crate::store::Entry;
use remote::Resolved;
use routee_phone_core::approval::{self, ApprovalText, Flag};
use routee_phone_core::frame::{self, Frame};
use routee_phone_core::proto::{Msg, NotifyReason};
use routee_phone_core::relay;
use routee_phone_core::server::{Authed, PhoneServer};
use routee_phone_core::DeviceStore;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use store::{DesktopStore, Keychain};
use tauri::async_runtime::{spawn, JoinHandle};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, Notify, Semaphore};

const PAIRING_TTL: Duration = Duration::from_secs(5 * 60);
/// Connections allowed to be mid-handshake at once; more are dropped.
const MAX_HANDSHAKES: usize = 8;
/// Waits between attempts to reach the relay: doubling from the first to the last.
const RELAY_RETRY: (Duration, Duration) = (Duration::from_secs(2), Duration::from_secs(60));
/// A failure reported this soon after a turn ended still counts as that turn failing.
const FAILED_WITHIN: Duration = Duration::from_secs(10);
/// The first app (`Msg::Hello`) that shows questions.
const QUESTIONS_APP: u32 = 4;

struct Core {
    server: Arc<PhoneServer>,
    store: Arc<DesktopStore>,
}

struct Conn {
    gen: u64,
    tx: mpsc::UnboundedSender<Msg>,
    kill: Arc<Notify>,
    unlocked: bool,
    /// Approvals the user confirmed looking at on screen (`Msg::Seen`) while unlocked.
    seen: HashSet<String>,
    /// What the app said it understands (`Msg::Hello`); 1 until it does.
    app: u32,
    /// The app is open and wants the sessions and approvals lists as they change.
    subscribed: bool,
    /// The session whose transcript the app shows, and how many of its entries it has.
    watching: Option<(String, usize)>,
    /// The unfinished reply last sent for it, so it's only resent when it changes.
    live_sent: String,
    /// What this phone uploaded to send with a prompt.
    uploads: upload::Uploads,
}

impl Conn {
    /// Where the finished uploads among `ids` are kept, by id.
    fn files_of(&self, ids: &[String]) -> HashMap<String, String> {
        ids.iter().filter_map(|id| self.uploads.path(id).map(|p| (id.clone(), p.to_string_lossy().into_owned()))).collect()
    }

    fn post(&mut self, m: Msg) {
        let _ = self.tx.send(m);
    }
}

#[derive(Default)]
struct Runtime {
    /// One accept loop per address. Kept across `apply` while the address stays the same, so
    /// re-saving settings doesn't have to re-bind a port that's still being released.
    listeners: HashMap<SocketAddr, JoinHandle<()>>,
    listening: Vec<String>,
    errors: Vec<String>,
    conns: HashMap<String, Conn>,
    next_gen: u64,
    /// The relay's host loop and the address it serves.
    relay_task: Option<(String, JoinHandle<()>)>,
    relay: Option<RelayView>,
}

/// routee's connection to its relay, for the phone tab.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct RelayView {
    pub url: String,
    /// "connecting", "connected", "offline" (retrying) or "refused" (join again).
    pub state: &'static str,
    pub detail: Option<String>,
    /// The name the relay has for this routee.
    pub name: Option<String>,
}

#[derive(Default)]
struct TurnFlags {
    failed: bool,
    clarify: bool,
}

/// An approval waiting that the app was told about.
struct Asked {
    request_id: String,
    session_id: String,
    tool_name: String,
    input: serde_json::Value,
    /// "Bash · my chat", for when the session is gone.
    title: String,
}

pub struct Phone {
    engine: Arc<Engine>,
    core: Mutex<Option<Arc<Core>>>,
    rt: Mutex<Runtime>,
    turns: Mutex<HashMap<String, TurnFlags>>,
    handshakes: Arc<Semaphore>,
    /// A push of the lists to subscribed apps is scheduled.
    lists_due: std::sync::atomic::AtomicBool,
    /// A push of new transcript entries to watching apps is scheduled.
    entries_due: std::sync::atomic::AtomicBool,
    /// Each running session's reply so far, until its entry arrives.
    live: Mutex<HashMap<String, String>>,
    live_due: std::sync::atomic::AtomicBool,
    /// Sessions whose running turn the app sent.
    from_phone: Mutex<HashSet<String>>,
    /// Approvals waiting that the app was told about, oldest first.
    asked: Mutex<Vec<Asked>>,
    /// When each session's turn last ended, so a failure reported just after it is told as one.
    ended: Mutex<HashMap<String, Instant>>,
}

#[derive(Serialize)]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    pub paired_at: u64,
    pub last_seen: Option<u64>,
    pub connected: bool,
    pub unlocked: bool,
}

#[derive(Serialize)]
pub struct Status {
    pub enabled: bool,
    pub port: u16,
    pub listening: Vec<String>,
    pub errors: Vec<String>,
    /// routee's certificate fingerprint, once the phone feature has been set up.
    pub fingerprint: Option<String>,
    pub pairing_open: bool,
    pub devices: Vec<DeviceView>,
    pub relay: Option<RelayView>,
}

#[derive(Serialize)]
pub struct PairingView {
    /// QR modules, row by row: `width * width` booleans, true = dark.
    pub qr: Vec<bool>,
    pub width: usize,
    pub addrs: Vec<String>,
    pub port: u16,
    /// The relay the phone will use, when there is one (then `addrs` is empty).
    pub relay: Option<String>,
    pub fingerprint: String,
    pub expires: u64,
}

impl Phone {
    /// Creates the service, hooks it to the engine's events and applies the saved settings.
    pub fn start(engine: Arc<Engine>) -> Arc<Phone> {
        // Files left from a run that ended with uploads still held.
        upload::wipe(&upload_root());
        let phone = Arc::new(Phone {
            engine: engine.clone(),
            core: Mutex::new(None),
            rt: Mutex::new(Runtime::default()),
            turns: Mutex::new(HashMap::new()),
            handshakes: Arc::new(Semaphore::new(MAX_HANDSHAKES)),
            lists_due: Default::default(),
            entries_due: Default::default(),
            live: Default::default(),
            live_due: Default::default(),
            from_phone: Default::default(),
            asked: Default::default(),
            ended: Default::default(),
        });
        let (tx, mut rx) = mpsc::unbounded_channel();
        engine.set_event_tap(tx);
        let me = phone.clone();
        spawn(async move {
            while let Some(ev) = rx.recv().await {
                me.on_event(ev);
            }
        });
        phone.apply();
        phone
    }

    /// Loads (or on first use, creates) routee's phone identity and the paired devices. This is
    /// the first point the keychain is touched, so users who never turn the phone on never see
    /// a keychain prompt.
    fn core(&self) -> Result<Arc<Core>, String> {
        let mut g = self.core.lock().unwrap();
        if let Some(c) = &*g {
            return Ok(c.clone());
        }
        let dir = store::phone_dir();
        let (identity, fresh) = store::load_identity(&dir, &Keychain)?;
        let st = Arc::new(DesktopStore::load(&dir, Box::new(Keychain)));
        if fresh {
            // Phones pinned the old identity and can't connect; drop them. The relay knows routee
            // by the old identity too, so that needs joining again.
            st.clear();
            store::forget_relay(&Keychain);
        }
        let server = Arc::new(PhoneServer::new(identity, st.clone()).map_err(|e| e.to_string())?);
        let c = Arc::new(Core { server, store: st });
        *g = Some(c.clone());
        Ok(c)
    }

    fn emit(&self) {
        self.engine.emit(UiEvent::Phone);
    }
    /// Starts or stops listening to match the config. Open phone links survive a change of
    /// addresses; turning the phone off closes them.
    pub fn apply(self: &Arc<Self>) {
        let cfg = self.engine.cfg().phone;
        let mut errors = vec![];
        let mut wanted: Vec<SocketAddr> = vec![];
        let relay_url = cfg.relay_url.trim().to_string();
        if cfg.enabled {
            if cfg.bind_addrs.is_empty() && relay_url.is_empty() {
                errors.push("pick an address to listen on, or join a relay".to_string());
            }
            for a in &cfg.bind_addrs {
                match a.trim().parse::<IpAddr>() {
                    Ok(ip) if net::allowed(ip) => wanted.push(SocketAddr::new(ip, cfg.port)),
                    Ok(ip) => errors.push(format!("{ip} is not a private address, so routee won't listen on it")),
                    Err(_) => errors.push(format!("{a} is not an IP address")),
                }
            }
        }
        let core = if cfg.enabled {
            match self.core() {
                Ok(c) => Some(c),
                Err(e) => {
                    errors.push(e);
                    wanted.clear();
                    None
                }
            }
        } else {
            None
        };
        let to_start: Vec<SocketAddr> = {
            let mut rt = self.rt.lock().unwrap();
            let stale: Vec<SocketAddr> = rt.listeners.keys().filter(|a| !wanted.contains(a)).copied().collect();
            for a in stale {
                if let Some(h) = rt.listeners.remove(&a) {
                    h.abort();
                }
                rt.listening.retain(|l| *l != a.to_string());
            }
            rt.errors = errors;
            if !cfg.enabled {
                for (_, c) in rt.conns.drain() {
                    c.kill.notify_one();
                }
            }
            // The relay: kept while its address stays the same, like the listeners.
            let want_relay = core.is_some() && !relay_url.is_empty();
            if rt.relay_task.as_ref().is_some_and(|(u, _)| !want_relay || *u != relay_url) {
                if let Some((_, h)) = rt.relay_task.take() {
                    h.abort();
                }
                rt.relay = None;
            }
            wanted.into_iter().filter(|a| !rt.listeners.contains_key(a)).collect()
        };
        if !cfg.enabled {
            if let Some(c) = &*self.core.lock().unwrap() {
                c.server.cancel_pairing();
            }
        }
        if let Some(core) = core {
            let start_relay = !relay_url.is_empty() && self.rt.lock().unwrap().relay_task.is_none();
            if start_relay {
                let me = self.clone();
                let server = core.server.clone();
                let url = relay_url.clone();
                let mut rt = self.rt.lock().unwrap();
                rt.relay = Some(RelayView { url: url.clone(), state: "connecting", detail: None, name: None });
                let h = spawn(async move { me.relay_loop(url, server).await });
                rt.relay_task = Some((relay_url.clone(), h));
            }
            for addr in to_start {
                let me = self.clone();
                let server = core.server.clone();
                let h = spawn(async move { me.listen(addr, server).await });
                self.rt.lock().unwrap().listeners.insert(addr, h);
            }
        }
        self.emit();
    }

    async fn listen(self: Arc<Self>, addr: SocketAddr, server: Arc<PhoneServer>) {
        let listener = match TcpListener::bind(addr).await {
            Ok(l) => l,
            Err(e) => {
                let mut rt = self.rt.lock().unwrap();
                rt.errors.push(format!("can't listen on {addr}: {e}"));
                // Forget this listener so the next apply (any settings change) tries again.
                rt.listeners.remove(&addr);
                drop(rt);
                self.emit();
                return;
            }
        };
        {
            let mut rt = self.rt.lock().unwrap();
            if !rt.listening.contains(&addr.to_string()) {
                rt.listening.push(addr.to_string());
            }
        }
        self.emit();
        loop {
            let sock = match listener.accept().await {
                Ok((s, _)) => s,
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    continue;
                }
            };
            let Ok(permit) = self.handshakes.clone().try_acquire_owned() else {
                continue; // too many half-open connections: drop this one
            };
            let _ = sock.set_nodelay(true);
            let me = self.clone();
            let server = server.clone();
            spawn(async move {
                let authed = server.accept(sock).await;
                drop(permit);
                if let Ok(a) = authed {
                    me.run_conn(a).await;
                }
            });
        }
    }

    /// routee's side of the relay (docs/relay.md): holds the control socket, and for each phone
    /// the relay announces opens the matching connection and runs the usual handshake on it.
    /// Reconnects with backoff; stops when the relay refuses routee (revoked, or joined again
    /// from elsewhere), until the user joins again.
    async fn relay_loop(self: Arc<Self>, url: String, server: Arc<PhoneServer>) {
        let mut wait = RELAY_RETRY.0;
        loop {
            let creds = store::load_relay(&Keychain).filter(|c| c.url == url);
            let Some((creds, secret)) = creds.and_then(|c| c.secret_bytes().map(|s| (c, s))) else {
                self.set_relay(&url, "refused", Some("routee has no key for this relay: join it again with a new invite".into()), None);
                return;
            };
            self.set_relay(&url, "connecting", None, None);
            match relay::Host::open(&url, &creds.instance_id, &secret).await {
                Ok(mut host) => {
                    wait = RELAY_RETRY.0;
                    self.set_relay(&url, "connected", None, Some(host.name.clone()));
                    loop {
                        match host.next().await {
                            Ok(id) => {
                                let Ok(permit) = self.handshakes.clone().try_acquire_owned() else { continue };
                                let (me, server, url, creds, secret) = (self.clone(), server.clone(), url.clone(), creds.clone(), secret.clone());
                                spawn(async move {
                                    let authed = match relay::accept(&url, &creds.instance_id, &secret, &id).await {
                                        Ok(io) => server.accept(io).await,
                                        Err(e) => Err(e),
                                    };
                                    drop(permit);
                                    if let Ok(a) = authed {
                                        me.run_conn(a).await;
                                    }
                                });
                            }
                            Err(routee_phone_core::Error::RelayRefused(r)) => {
                                self.set_relay(&url, "refused", Some(r), None);
                                return;
                            }
                            Err(e) => {
                                self.set_relay(&url, "offline", Some(e.to_string()), None);
                                break;
                            }
                        }
                    }
                }
                Err(routee_phone_core::Error::RelayRefused(r)) => {
                    self.set_relay(&url, "refused", Some(r), None);
                    return;
                }
                Err(e) => self.set_relay(&url, "offline", Some(e.to_string()), None),
            }
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(RELAY_RETRY.1);
        }
    }

    fn set_relay(&self, url: &str, state: &'static str, detail: Option<String>, name: Option<String>) {
        let view = RelayView { url: url.to_string(), state, detail, name };
        {
            let mut rt = self.rt.lock().unwrap();
            // A loop that apply() has just replaced mustn't overwrite the new one's state.
            if !rt.relay_task.as_ref().is_some_and(|(u, _)| u == url) || rt.relay.as_ref() == Some(&view) {
                return;
            }
            rt.relay = Some(view);
        }
        self.emit();
    }
    async fn run_conn<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(self: Arc<Self>, a: Authed<S>) {
        let device_id = a.device.id.clone();
        let (mut rd, mut wr) = tokio::io::split(a.stream);
        let (tx, mut rx) = mpsc::unbounded_channel::<Msg>();
        let kill = Arc::new(Notify::new());
        let gen = {
            let mut rt = self.rt.lock().unwrap();
            rt.next_gen += 1;
            let gen = rt.next_gen;
            let conn = Conn { gen, tx, kill: kill.clone(), unlocked: false, seen: HashSet::new(), app: 1, subscribed: false, watching: None, live_sent: String::new(), uploads: upload::Uploads::new(&upload_root()) };
            // The same phone reconnecting replaces its old link.
            if let Some(old) = rt.conns.insert(device_id.clone(), conn) {
                old.kill.notify_one();
            }
            gen
        };
        self.push_theme(Some(&device_id));
        self.emit();
        let writer = spawn(async move {
            while let Some(m) = rx.recv().await {
                if frame::send_msg(&mut wr, &m).await.is_err() {
                    break;
                }
            }
        });
        loop {
            tokio::select! {
                f = frame::read_frame(&mut rd) => match f {
                    Ok(Frame::Control(b)) => match serde_json::from_slice::<Msg>(&b) {
                        Ok(m) => self.on_msg(&device_id, m),
                        // A newer app's message this routee doesn't know is skipped; a phone
                        // sending malformed messages is dropped.
                        Err(_) if routee_phone_core::proto::is_unknown_kind(&b) => {}
                        Err(_) => break,
                    },
                    Err(_) => break,
                },
                _ = kill.notified() => break,
            }
        }
        writer.abort();
        {
            let mut rt = self.rt.lock().unwrap();
            if rt.conns.get(&device_id).is_some_and(|c| c.gen == gen) {
                if let Some(mut gone) = rt.conns.remove(&device_id) {
                    gone.uploads.clear();
                }
            }
        }
        self.emit();
    }

    fn send(&self, device_id: &str, m: Msg) {
        if let Some(c) = self.rt.lock().unwrap().conns.get_mut(device_id) {
            c.post(m);
        }
    }

    fn broadcast(&self, m: Msg, except: Option<&str>) {
        for (id, c) in self.rt.lock().unwrap().conns.iter_mut() {
            if Some(id.as_str()) != except {
                c.post(m.clone());
            }
        }
    }

    fn on_msg(self: &Arc<Self>, device_id: &str, m: Msg) {
        match m {
            Msg::Ping { n } => self.send(device_id, Msg::Pong { n }),
            Msg::LockState { unlocked } => {
                if let Some(c) = self.rt.lock().unwrap().conns.get_mut(device_id) {
                    c.unlocked = unlocked;
                }
                self.emit();
            }
            Msg::Seen { request_id } => {
                // Only a look at an unlocked screen counts.
                if let Some(c) = self.rt.lock().unwrap().conns.get_mut(device_id).filter(|c| c.unlocked) {
                    c.seen.insert(request_id);
                }
            }
            Msg::Subscribe { on } => {
                if let Some(c) = self.rt.lock().unwrap().conns.get_mut(device_id) {
                    c.subscribed = on;
                    if !on {
                        c.watching = None;
                    }
                }
                if on {
                    self.push_lists(Some(device_id));
                }
            }
            Msg::Hello { app } => {
                if let Some(c) = self.rt.lock().unwrap().conns.get_mut(device_id) {
                    c.app = app;
                }
            }
            Msg::Watch { session_id } => self.watch(device_id, session_id),
            Msg::Older { session_id, before } => {
                let app = self.rt.lock().unwrap().conns.get(device_id).map_or(1, |c| c.app);
                if let Some(s) = self.engine.session(&session_id).ok().filter(|s| !s.chat) {
                    let entries = remote::entries_before(&s.entries, before as usize, app);
                    self.send(device_id, Msg::Earlier { session_id, entries });
                }
            }
            Msg::Step { session_id, n } => {
                let watched = self.rt.lock().unwrap().conns.get(device_id).filter(|c| c.app >= 3).and_then(|c| c.watching.clone()).map(|w| w.0);
                if let Ok(s) = self.engine.session(&session_id) {
                    if let Some(detail) = remote::step(watched.as_deref(), &session_id, &s.entries, n) {
                        self.send(device_id, detail);
                    }
                }
            }
            // Reads every chat from disk: not on the message loop.
            m @ Msg::Search { .. } => {
                let (me, device) = (self.clone(), device_id.to_string());
                tauri::async_runtime::spawn_blocking(move || me.on_request(&device, m));
            }
            Msg::UploadStart { req, name, size } => {
                let reply = self.with_upload(device_id, req, |u| u.start(&name, size).map(|id| Msg::UploadReady { req, id }));
                self.send(device_id, reply);
            }
            Msg::UploadChunk { req, id, data } => {
                let chunk = routee_phone_core::proto::b64_decode(&data);
                let reply = self.with_upload(device_id, req, |u| match chunk {
                    Some(bytes) => u.chunk(&id, &bytes).map(|()| Msg::Pong { n: 0 }),
                    None => Err("That part of the file was malformed.".into()),
                });
                // A part that went in needs no answer.
                if !matches!(reply, Msg::Pong { .. }) {
                    self.send(device_id, reply);
                }
            }
            Msg::UploadEnd { req, id } => {
                let reply = self.with_upload(device_id, req, |u| u.finish(&id).map(|()| Msg::Done { req, ok: true, message: "Ready.".into(), session_id: None }));
                self.send(device_id, reply);
            }
            Msg::UploadDrop { id } => {
                if let Some(c) = self.rt.lock().unwrap().conns.get_mut(device_id) {
                    c.uploads.drop_one(&id);
                }
            }
            Msg::Artifacts { req, session_id } => {
                let reply = match self.engine.session(&session_id) {
                    Ok(s) if !s.chat => artifact::list_msg(req, &session_id, &s.entries),
                    _ => artifact::gone_list(req, &session_id),
                };
                self.send(device_id, reply);
            }
            Msg::ArtifactGet { req, session_id, id } => {
                let msgs = match self.engine.session(&session_id) {
                    Ok(s) if !s.chat => {
                        let trusted = self.engine.session_trusted(&session_id);
                        artifact::get_msgs(req, &s.entries, &id, trusted, |p| crate::artifacts::read_file(&s.cwd, p))
                    }
                    _ => artifact::gone_head(req),
                };
                for m in msgs {
                    self.send(device_id, m);
                }
            }
            Msg::Changes { req, session_id } => {
                let desk = RemoteDesk { engine: &self.engine, phone: self };
                match remote::changes_check(&Msg::Changes { req, session_id: session_id.clone() }, &desk) {
                    Some(Err(no)) => self.send(device_id, no),
                    Some(Ok(cwd)) => {
                        let (me, device) = (self.clone(), device_id.to_string());
                        // Git runs in the folder, which can take a while: not on the message loop.
                        tauri::async_runtime::spawn_blocking(move || {
                            let view = crate::gitview::refused(&me.engine.cfg(), &cwd).unwrap_or_else(|| crate::gitview::changes(&cwd));
                            me.send(&device, remote::changes_msg(req, &session_id, view));
                        });
                    }
                    None => {}
                }
            }
            Msg::Rewind { .. } => {
                let (app, unlocked, seen) = {
                    let rt = self.rt.lock().unwrap();
                    let Some(c) = rt.conns.get(device_id) else { return };
                    (c.app, c.unlocked, c.seen.clone())
                };
                let desk = RemoteDesk { engine: &self.engine, phone: self };
                match remote::rewind_check(&m, &remote::Phone { app, files: &HashMap::new(), unlocked, seen: &seen }, &desk) {
                    Some(Err(no)) => self.send(device_id, no),
                    Some(Ok(r)) => {
                        let (me, device) = (self.clone(), device_id.to_string());
                        let req = if let Msg::Rewind { req, .. } = &m { *req } else { 0 };
                        spawn(async move {
                            let result = me.engine.clone().rewind(&r.session_id, r.entry, Some(r.ts), r.conversation, r.code).await;
                            let (ok, message) = match result {
                                Ok(()) => (true, "Rewound.".to_string()),
                                Err(e) => (false, e.to_string()),
                            };
                            me.send(&device, Msg::Done { req, ok, message, session_id: Some(r.session_id) });
                        });
                    }
                    None => {}
                }
            }
            Msg::RouteEstimate { req, .. } => {
                let desk = RemoteDesk { engine: &self.engine, phone: self };
                match remote::estimate_check(&m, &desk) {
                    Some(Err(no)) => self.send(device_id, no),
                    Some(Ok(ask)) => {
                        let (me, device) = (self.clone(), device_id.to_string());
                        spawn(async move {
                            let session = ask.session_id.as_deref().and_then(|id| me.engine.session(id).ok());
                            let (d, cost) = me.engine.route_estimate(&ask.text, &ask.mode, session.as_ref(), ask.model.as_deref(), ask.effort).await;
                            me.send(&device, remote::estimate_msg(req, &d.alias, d.effort, cost));
                        });
                    }
                    None => {}
                }
            }
            m @ (Msg::RouteVote { .. } | Msg::SendPrompt { .. } | Msg::StopTurn { .. } | Msg::NewSession { .. } | Msg::Rename { .. } | Msg::Delete { .. } | Msg::Decide { .. } | Msg::Answer { .. } | Msg::Mark { .. } | Msg::Unqueue { .. } | Msg::Side { .. }) => {
                self.on_request(device_id, m);
            }
            // routee → phone messages coming from a phone are ignored.
            _ => {}
        }
    }

    /// Runs `f` on this phone's uploads, which need it unlocked. A refusal
    /// becomes the `Done` for `req`.
    fn with_upload(&self, device_id: &str, req: u64, f: impl FnOnce(&mut upload::Uploads) -> Result<Msg, String>) -> Msg {
        let no = |why: &str| Msg::Done { req, ok: false, message: why.into(), session_id: None };
        let mut rt = self.rt.lock().unwrap();
        let Some(c) = rt.conns.get_mut(device_id) else { return no("Not connected.") };
        if !c.unlocked {
            return no("Unlock your phone first.");
        }
        f(&mut c.uploads).unwrap_or_else(|why| no(&why))
    }
    /// Acts on one request of the app's and answers it.
    fn on_request(&self, device_id: &str, m: Msg) {
        {
            {
                let reply = {
                    let rt = self.rt.lock().unwrap();
                    let Some(c) = rt.conns.get(device_id) else { return };
                    let (app, unlocked, seen) = (c.app, c.unlocked, c.seen.clone());
                    let files = if let Msg::SendPrompt { attachments, .. } = &m { c.files_of(attachments) } else { HashMap::new() };
                    drop(rt);
                    let mut desk = RemoteDesk { engine: &self.engine, phone: self };
                    remote::handle(&m, &remote::Phone { app, files: &files, unlocked, seen: &seen }, &mut desk)
                };
                // The turn deletes what it was sent; the phone forgets it.
                if let (Msg::SendPrompt { attachments, .. }, Some(Msg::Done { ok: true, .. })) = (&m, &reply) {
                    if let Some(c) = self.rt.lock().unwrap().conns.get_mut(device_id) {
                        c.uploads.release(attachments);
                    }
                }
                if let (Msg::SendPrompt { session_id, .. }, Some(Msg::Done { ok: true, .. })) = (&m, &reply) {
                    self.from_phone.lock().unwrap().insert(session_id.clone());
                }
                if let Some(r) = reply {
                    self.send(device_id, r);
                }
            }
        }
    }
    fn on_event(self: &Arc<Self>, ev: UiEvent) {
        if !self.engine.cfg().phone.enabled {
            return;
        }
        match &ev {
            UiEvent::Sessions | UiEvent::Trust | UiEvent::Config { .. }
            | UiEvent::PermissionResolved { .. } | UiEvent::QuestionResolved { .. } => self.push_lists_soon(),
            UiEvent::Queue { session_id, .. } => self.push_queue(session_id),
            UiEvent::Accounts => self.push_usage(None),
            UiEvent::Busy { session_id, .. } => {
                self.push_lists_soon();
                self.push_checkpoints(session_id);
            }
            UiEvent::Entry { session_id, .. } => {
                // The entry replaces what was streaming; push_entries sends both, in order.
                self.live.lock().unwrap().remove(session_id);
                self.push_entries_soon();
            }
            UiEvent::Delta { session_id, text } => {
                let mut live = self.live.lock().unwrap();
                let buf = live.entry(session_id.clone()).or_default();
                buf.push_str(text);
                // Only the end is ever sent.
                if buf.len() > remote::LIVE_CHARS * 8 {
                    let cut = buf.len() - remote::LIVE_CHARS * 4;
                    let cut = (cut..buf.len()).find(|i| buf.is_char_boundary(*i)).unwrap_or(0);
                    buf.drain(..cut);
                }
                drop(live);
                self.push_live_soon();
            }
            UiEvent::Reload { session_id } => self.rewatch(session_id),
            _ => {}
        }
        let now = Instant::now();
        match ev {
            UiEvent::Permission { request_id, session_id, tool_name, input } => {
                let title = format!("{tool_name} · {}", self.session_title(&session_id));
                self.asked.lock().unwrap().push(Asked { request_id, session_id: session_id.clone(), tool_name, input, title });
                let from_phone = self.from_phone.lock().unwrap().contains(&session_id);
                self.notify(NotifyReason::Approval, &session_id, from_phone);
                self.push_lists_soon();
            }
            UiEvent::Question { session_id, .. } => {
                let from_phone = self.from_phone.lock().unwrap().contains(&session_id);
                self.notify(NotifyReason::Question, &session_id, from_phone);
                self.push_lists_soon();
            }
            UiEvent::QuestionResolved { request_id } => {
                for c in self.rt.lock().unwrap().conns.values_mut() {
                    if c.app >= QUESTIONS_APP {
                        c.post(Msg::QuestionResolved { request_id: request_id.clone() });
                    }
                }
            }
            UiEvent::PermissionResolved { request_id } => {
                let answered = {
                    let mut asked = self.asked.lock().unwrap();
                    let gone = asked.iter().position(|a| a.request_id == request_id).map(|i| asked.remove(i));
                    gone.map(|a| a.session_id).filter(|s| !asked.iter().any(|other| &other.session_id == s))
                };
                if let Some(session_id) = answered {
                    self.clear_notice(&session_id);
                }
                self.broadcast(Msg::ApprovalResolved { request_id }, None);
            }
            UiEvent::Busy { session_id, busy: true } => {
                self.turns.lock().unwrap().insert(session_id.clone(), TurnFlags::default());
                self.ended.lock().unwrap().remove(&session_id);
                self.clear_notice(&session_id);
            }
            UiEvent::Busy { session_id, busy: false } => {
                self.live.lock().unwrap().remove(&session_id);
                self.push_live_soon();
                let flags = self.turns.lock().unwrap().remove(&session_id).unwrap_or_default();
                let from_phone = self.from_phone.lock().unwrap().remove(&session_id);
                // A turn that asked clarifying questions already notified.
                if ends_quietly(self.engine.session(&session_id).ok().as_ref()) || flags.clarify {
                    return;
                }
                let reason = if flags.failed { NotifyReason::TurnFailed } else { NotifyReason::TurnFinished };
                self.ended.lock().unwrap().insert(session_id.clone(), now);
                self.notify(reason, &session_id, from_phone);
            }
            UiEvent::Entry { session_id, entry: Entry::Notice { level, .. } } if level == "err" => {
                // During the turn, remember it; just after it ended (send_prompt reports a
                // failed `send` after busy goes false), tell the app it failed after all.
                let mut turns = self.turns.lock().unwrap();
                if let Some(t) = turns.get_mut(&session_id) {
                    t.failed = true;
                } else {
                    drop(turns);
                    let just_ended = self.ended.lock().unwrap().remove(&session_id).is_some_and(|t| now.duration_since(t) < FAILED_WITHIN);
                    if just_ended {
                        self.notify(NotifyReason::TurnFailed, &session_id, false);
                    }
                }
            }
            UiEvent::Entry { session_id, entry: Entry::Clarify { .. } } => {
                self.turns.lock().unwrap().entry(session_id.clone()).or_default().clarify = true;
                let from_phone = self.from_phone.lock().unwrap().contains(&session_id);
                self.notify(NotifyReason::Clarify, &session_id, from_phone);
            }
            _ => {}
        }
    }

    /// A notification for the app, when it's worth one ([`remote::should_notify`]). Not for
    /// hidden chats.
    fn notify(&self, reason: NotifyReason, session_id: &str, from_phone: bool) {
        let idle = if idle::locked() { Some(Duration::MAX) } else { idle::idle() };
        if !remote::should_notify(from_phone, idle) {
            return;
        }
        let Ok(s) = self.engine.session(session_id) else { return };
        if s.chat {
            return;
        }
        let m = Msg::Notify { reason, session_id: s.id, title: crate::store::clip(&s.title, 120) };
        // An app that can't show questions can't read their notification either.
        let min = if reason == NotifyReason::Question { QUESTIONS_APP } else { 2 };
        for c in self.rt.lock().unwrap().conns.values_mut() {
            if c.app >= min {
                c.post(m.clone());
            }
        }
    }

    fn clear_notice(&self, session_id: &str) {
        for c in self.rt.lock().unwrap().conns.values_mut() {
            if c.app >= 2 {
                c.post(Msg::Clear { session_id: session_id.into() });
            }
        }
    }

    /// Sends the desktop theme to one connected phone, or to all of them (subscribed or not).
    pub fn push_theme(&self, only: Option<&str>) {
        let m = theme::message(&theme::resolve(&self.engine.cfg().theme));
        for (id, c) in self.rt.lock().unwrap().conns.iter_mut() {
            if only.is_none_or(|o| o == id) {
                c.post(m.clone());
            }
        }
    }

    /// Sends the sessions and approvals lists to one app, or to every subscribed one.
    fn push_lists(&self, only: Option<&str>) {
        let desk = RemoteDesk { engine: &self.engine, phone: self };
        let all = remote::Desk::sessions(&desk);
        let folders = remote::Desk::folders(&desk);
        let pending = Msg::Pending { items: remote::Desk::pending(&desk) };
        let questions = Msg::Questions { items: self.question_items() };
        let commands = phone_commands(Engine::claude_commands());
        let catalog = Msg::Catalog { models: remote::Desk::models(&desk), commands, pc: remote::PC_LEVEL };
        for (id, c) in self.rt.lock().unwrap().conns.iter_mut() {
            if c.subscribed && only.is_none_or(|o| o == id) {
                if c.app >= 2 {
                    c.post(catalog.clone());
                }
                c.post(Msg::Sessions { items: remote::list_for_app(all.clone(), c.app), folders: folders.clone() });
                c.post(pending.clone());
                // Every time, so a phone that was away when one was asked gets it on return.
                if c.app >= QUESTIONS_APP {
                    c.post(questions.clone());
                }
            }
        }
        self.push_usage(only);
    }

    /// The questions agents wait on, with their chats' names.
    fn question_items(&self) -> Vec<routee_phone_core::proto::QuestionItem> {
        self.engine
            .pending_questions()
            .into_iter()
            .map(|a| routee_phone_core::proto::QuestionItem {
                session_title: self.session_title(&a.session_id),
                request_id: a.request_id,
                session_id: a.session_id,
                questions: a.questions,
                expires: a.expires,
            })
            .collect()
    }

    /// Whether a phone could answer a question: the phone link is on and one is paired. It
    /// needn't be connected now; it gets the question when it is.
    pub fn can_ask(&self) -> bool {
        self.engine.cfg().phone.enabled && self.core().is_ok_and(|c| !c.store.list().is_empty())
    }

    /// The usage rings, to one app or every subscribed one.
    fn push_usage(&self, only: Option<&str>) {
        let (cfg, st) = (self.engine.cfg(), self.engine.state());
        let msg = Msg::Usage { tabs: crate::usage::tabs(&cfg, &st, crate::store::now()) };
        let tokens = Msg::Tokens { sources: crate::usage::token_sources(&st.output_log) };
        for (id, c) in self.rt.lock().unwrap().conns.iter_mut() {
            if c.subscribed && only.is_none_or(|o| o == id) {
                c.post(msg.clone());
                c.post(tokens.clone());
            }
        }
    }

    /// Lists change in bursts (a turn starting changes several things): push once, shortly.
    fn push_lists_soon(self: &Arc<Self>) {
        use std::sync::atomic::Ordering;
        if self.lists_due.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = self.clone();
        spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            me.lists_due.store(false, Ordering::SeqCst);
            me.push_lists(None);
        });
    }

    fn push_entries_soon(self: &Arc<Self>) {
        use std::sync::atomic::Ordering;
        if self.entries_due.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = self.clone();
        spawn(async move {
            tokio::time::sleep(Duration::from_millis(250)).await;
            me.entries_due.store(false, Ordering::SeqCst);
            me.push_entries();
        });
    }

    fn push_live_soon(self: &Arc<Self>) {
        use std::sync::atomic::Ordering;
        if self.live_due.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = self.clone();
        spawn(async move {
            tokio::time::sleep(Duration::from_millis(400)).await;
            me.live_due.store(false, Ordering::SeqCst);
            // An entry on its way sends this itself, after it.
            if !me.entries_due.load(Ordering::SeqCst) {
                me.push_live();
            }
        });
    }

    /// The unfinished reply of each watched session, to the apps watching it.
    fn push_live(&self) {
        let live = self.live.lock().unwrap();
        for c in self.rt.lock().unwrap().conns.values_mut() {
            if c.app < 2 {
                continue;
            }
            let Some((sid, _)) = &c.watching else { continue };
            let text = live.get(sid).map(|t| remote::live_tail(t)).unwrap_or_default();
            if text != c.live_sent {
                let session_id = sid.clone();
                c.live_sent = text.clone();
                c.post(Msg::Live { session_id, text });
            }
        }
    }

    /// Entries were removed (a rewind): the apps watching that session get it afresh.
    fn rewatch(&self, session_id: &str) {
        let devices: Vec<String> = self
            .rt
            .lock()
            .unwrap()
            .conns
            .iter()
            .filter(|(_, c)| c.watching.as_ref().is_some_and(|(s, _)| s == session_id))
            .map(|(id, _)| id.clone())
            .collect();
        for device in devices {
            self.watch(&device, Some(session_id.to_string()));
        }
    }

    /// New entries of the watched sessions, to the apps watching them.
    fn push_entries(&self) {
        let watching: Vec<(String, String, usize, u32)> = self
            .rt
            .lock()
            .unwrap()
            .conns
            .iter()
            .filter_map(|(id, c)| c.watching.clone().map(|(s, n)| (id.clone(), s, n, c.app)))
            .collect();
        for (device, sid, from, app) in watching {
            let Ok(s) = self.engine.session(&sid) else { continue };
            if s.entries.len() <= from {
                continue;
            }
            let entries = remote::entries_from(&s.entries, from, app);
            if let Some(c) = self.rt.lock().unwrap().conns.get_mut(&device) {
                if c.watching.as_ref().is_some_and(|(w, _)| w == &sid) {
                    c.watching = Some((sid.clone(), s.entries.len()));
                    if !entries.is_empty() {
                        c.post(Msg::Transcript { session_id: sid.clone(), entries, reset: false });
                    }
                }
            }
        }
        self.push_live();
    }

    /// The prompts of the chat whose files can be rewound, to the apps watching it. Without a
    /// trusted folder there are none: the engine refuses a code rewind there.
    fn push_checkpoints(&self, session_id: &str) {
        let Ok(s) = self.engine.session(session_id) else { return };
        let entries: Vec<u64> = if self.engine.is_trusted(&s.cwd) { s.checkpoints.iter().map(|c| c.entry as u64).collect() } else { vec![] };
        for c in self.rt.lock().unwrap().conns.values_mut() {
            if c.app >= 3 && c.watching.as_ref().is_some_and(|(w, _)| w == session_id) {
                c.post(Msg::Checkpoints { session_id: session_id.into(), entries: entries.clone() });
            }
        }
    }

    /// What waits behind the chat's running turn, to the apps watching it.
    fn push_queue(&self, session_id: &str) {
        let items = self.engine.queued(session_id);
        let returned = self.engine.peek_returned(session_id);
        for c in self.rt.lock().unwrap().conns.values_mut() {
            if c.app >= 3 && c.watching.as_ref().is_some_and(|(s, _)| s == session_id) {
                c.post(Msg::Queue { session_id: session_id.into(), items: items.clone(), returned: returned.clone() });
            }
        }
    }

    /// The app opened a session (or closed it, with None): send its recent entries.
    fn watch(&self, device_id: &str, session_id: Option<String>) {
        let found = session_id.and_then(|sid| self.engine.session(&sid).ok().filter(|s| !s.chat));
        let watched = found.as_ref().map(|s| s.id.clone());
        let mut rt = self.rt.lock().unwrap();
        let Some(c) = rt.conns.get_mut(device_id) else { return };
        match found {
            Some(s) => {
                c.watching = Some((s.id.clone(), s.entries.len()));
                c.live_sent.clear();
                let entries = remote::entries_from(&s.entries, 0, c.app);
                c.post(Msg::Transcript { session_id: s.id.clone(), entries, reset: true });
            }
            None => c.watching = None,
        }
        drop(rt);
        self.push_live();
        if let Some(sid) = watched {
            self.push_queue(&sid);
            self.push_checkpoints(&sid);
        }
    }

    fn session_title(&self, session_id: &str) -> String {
        self.engine.session(session_id).map(|s| s.title).unwrap_or_else(|_| "a chat".into())
    }

    // ---------- commands ----------

    pub fn status(&self) -> Status {
        let cfg = self.engine.cfg().phone;
        // Don't touch the keychain for someone who has never set the phone up.
        let set_up = cfg.enabled || self.core.lock().unwrap().is_some() || store::phone_dir().join("devices.json").exists();
        let core = if set_up { self.core().ok() } else { None };
        let rt = self.rt.lock().unwrap();
        let devices = core
            .as_ref()
            .map(|c| c.store.list())
            .unwrap_or_default()
            .into_iter()
            .map(|d| {
                let conn = rt.conns.get(&d.id);
                DeviceView { connected: conn.is_some(), unlocked: conn.is_some_and(|c| c.unlocked), id: d.id, name: d.name, paired_at: d.paired_at, last_seen: d.last_seen }
            })
            .collect();
        Status {
            enabled: cfg.enabled,
            port: cfg.port,
            listening: rt.listening.clone(),
            errors: rt.errors.clone(),
            fingerprint: core.as_ref().map(|c| c.server.fingerprint()),
            pairing_open: core.as_ref().is_some_and(|c| c.server.pairing_open()),
            devices,
            relay: if cfg.enabled { rt.relay.clone() } else { None },
        }
    }

    /// Opens a five-minute pairing window and returns its QR code.
    pub fn begin_pairing(&self) -> Result<PairingView, String> {
        let cfg = self.engine.cfg().phone;
        if !cfg.enabled {
            return Err("turn the phone on first".into());
        }
        let core = self.core()?;
        let relay_url = cfg.relay_url.trim().to_string();
        // With a relay, phones always use it (docs/relay.md): the offer names only the relay.
        let (offer, addrs) = if !relay_url.is_empty() {
            (core.server.begin_relay_pairing(relay_url, PAIRING_TTL), vec![])
        } else {
            let addrs: Vec<String> = self.rt.lock().unwrap().listening.iter().filter_map(|a| a.parse::<SocketAddr>().ok()).map(|a| a.ip().to_string()).collect();
            if addrs.is_empty() {
                return Err("routee isn't listening on any address yet".into());
            }
            (core.server.begin_pairing(addrs.clone(), cfg.port, PAIRING_TTL), addrs)
        };
        let code = qrcode::QrCode::new(offer.to_qr().as_bytes()).map_err(|e| e.to_string())?;
        let qr = code.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect();
        self.emit();
        Ok(PairingView { qr, width: code.width(), addrs, port: cfg.port, relay: offer.relay.clone(), fingerprint: offer.server_fp.clone(), expires: offer.expires })
    }

    /// Joins a relay with an invite from its admin page, keeps what it gives routee in the
    /// keychain, and connects. Returns the relay's normalised address, for the config.
    pub async fn join_relay(&self, url: &str, invite: &str) -> Result<String, String> {
        let url = routee_phone_core::relay::normalise(url)?;
        let core = self.core()?;
        let joined = relay::redeem(&url, invite, &pc_name(), core.server.identity()).await.map_err(|e| match e {
            routee_phone_core::Error::Denied => "the relay didn't accept that invite: it's unknown, already used or expired".to_string(),
            other => other.to_string(),
        })?;
        store::save_relay(&Keychain, &store::RelayCreds::new(url.clone(), joined.instance_id, &joined.secret))?;
        // A loop for the same address may have stopped on a refusal; apply() starts a new one.
        self.stop_relay();
        Ok(url)
    }

    fn stop_relay(&self) {
        let mut rt = self.rt.lock().unwrap();
        if let Some((_, h)) = rt.relay_task.take() {
            h.abort();
        }
        rt.relay = None;
    }

    /// Forgets the relay's key. The relay still lists routee until its owner revokes it there.
    pub fn leave_relay(&self) {
        store::forget_relay(&Keychain);
        self.stop_relay();
    }

    pub fn cancel_pairing(&self) {
        if let Some(c) = &*self.core.lock().unwrap() {
            c.server.cancel_pairing();
        }
        self.emit();
    }

    /// Forgets a phone: deletes its secret and closes its open link at once.
    pub fn revoke(&self, id: &str) -> Result<bool, String> {
        let existed = self.core()?.store.revoke(id);
        if let Some(mut c) = self.rt.lock().unwrap().conns.remove(id) {
            c.uploads.clear();
            c.kill.notify_one();
        }
        self.emit();
        Ok(existed)
    }
}

/// The name routee gives itself on a relay's admin page.
/// routee's own "/" commands, as the desktop menu lists them (see `ROUTEE_COMMANDS` in src/chat.svelte.ts).
pub(crate) const ROUTEE_SLASH: &[&str] = &[
    "new", "folder", "clear", "stop", "mode", "delete", "btw", "preview", "window", "accounts", "router", "mcp", "skills", "theme", "design", "help",
];

/// Whether a chat's turn ends without telling the phone: hidden chats (side chats) and deleted ones.
fn ends_quietly(session: Option<&crate::store::Session>) -> bool {
    session.is_none_or(|s| s.chat || s.side_of.is_some())
}

/// The "/" menu the phone shows: routee's own commands, then Claude Code's, each with its slash.
/// Claude Code's names arrive bare (`compact`), so they get one added; hidden `__` entries are dropped.
fn phone_commands(claude: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = ROUTEE_SLASH.iter().map(|c| format!("/{c}")).collect();
    for c in claude {
        let name = c.trim_start_matches('/');
        if name.is_empty() || name.starts_with("__") {
            continue;
        }
        let slash = format!("/{name}");
        if !out.contains(&slash) {
            out.push(slash);
        }
    }
    out
}

fn pc_name() -> String {
    let n = std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_default();
    if n.trim().is_empty() { "routee".into() } else { format!("routee on {}", n.trim()) }
}

/// What's said and shown for an approval. It comes from `approval::describe`, which builds it
/// from the raw input, never from a model, plus a flag for protected paths.
fn approval_text(tool_name: &str, input: &serde_json::Value) -> ApprovalText {
    let text = approval::describe(tool_name, input);
    if touches_protected(tool_name, input) {
        text.with_flag(Flag::ProtectedPath)
    } else {
        text
    }
}

/// Answers an approval the user approved or denied on the phone. Only once, never "always"; and a
/// yes is refused for a turn in a folder that isn't trusted (those turns shouldn't ask at all).
fn resolve_from_phone(engine: &Engine, request_id: &str, allow: bool) -> Resolved {
    let Some(session_id) = engine.pending_session(request_id) else {
        return Resolved::Gone;
    };
    if allow && !engine.session_trusted(&session_id) {
        return Resolved::Refused("That folder isn't trusted, so it can only be approved at the PC.");
    }
    if engine.answer_from_phone(request_id, allow) {
        Resolved::Done
    } else {
        Resolved::Gone
    }
}

/// Whether the action touches agent configs, `.git`, routee's settings or secret files.
fn touches_protected(tool: &str, input: &serde_json::Value) -> bool {
    let s = |k: &str| input.get(k).and_then(|v| v.as_str());
    if tool == "Bash" {
        return s("command").is_some_and(|c| command_concern(c, false).is_some());
    }
    s("file_path").or_else(|| s("path")).is_some_and(|p| {
        let path = std::path::Path::new(p);
        Guard::protected(path).is_some() || path.file_name().is_some_and(|n| Guard::is_secret_name(&n.to_string_lossy()))
    })
}

/// routee's side of [`remote::Desk`].
struct RemoteDesk<'a> {
    engine: &'a Arc<Engine>,
    phone: &'a Phone,
}

impl remote::Desk for RemoteDesk<'_> {
    fn sessions(&self) -> Vec<routee_phone_core::proto::SessionItem> {
        let mut list: Vec<_> = crate::store::list().into_iter().filter(|s| !s.chat).collect();
        list.sort_by(|a, b| b.updated.cmp(&a.updated));
        // The newest 150, and 50 put away; an app that says 3 sees the second kind.
        let (away, live): (Vec<_>, Vec<_>) = list.into_iter().partition(|s| s.archived);
        let items = live
            .into_iter()
            .take(150)
            .chain(away.into_iter().take(50))
            .map(|s| routee_phone_core::proto::SessionItem {
                pinned: s.pinned,
                archived: s.archived,
                project: String::new(),
                status: self.engine.live_status(&s.id).map(String::from).unwrap_or(s.status),
                busy: self.engine.is_busy(&s.id),
                trusted: self.engine.is_trusted(&s.cwd),
                folder: remote::folder_of(&s.cwd),
                id: s.id,
                title: s.title,
                cwd: s.cwd,
                updated: s.updated,
            })
            .collect();
        remote::by_project(items)
    }

    fn models(&self) -> Vec<routee_phone_core::proto::ModelItem> {
        self.engine
            .cfg()
            .router
            .catalog
            .iter()
            .filter(|m| m.enabled)
            .map(|m| routee_phone_core::proto::ModelItem {
                id: m.id.clone(),
                alias: m.alias.clone(),
                efforts: m.effort_options().into_iter().map(|e| e.as_str().to_string()).collect(),
            })
            .collect()
    }

    fn folders(&self) -> Vec<String> {
        let cfg = self.engine.cfg();
        let mut list: Vec<_> = crate::store::list().into_iter().filter(|s| !s.chat && !s.archived).collect();
        list.sort_by(|a, b| b.updated.cmp(&a.updated));
        let mut out: Vec<String> = cfg.trusted_folders.clone();
        out.extend(list.into_iter().map(|s| s.cwd));
        out.extend(cfg.default_cwd.clone());
        let mut seen = HashSet::new();
        out.retain(|f| !f.trim().is_empty() && seen.insert(f.to_lowercase()));
        out
    }

    fn pending(&self) -> Vec<routee_phone_core::proto::PendingItem> {
        self.phone
            .asked
            .lock()
            .unwrap()
            .iter()
            .filter_map(|a| {
                // Still waiting in the engine (the list may lag a moment).
                let session_id = self.engine.pending_session(&a.request_id)?;
                let text = approval_text(&a.tool_name, &a.input);
                Some(routee_phone_core::proto::PendingItem {
                    request_id: a.request_id.clone(),
                    session_title: self.engine.session(&session_id).map(|s| s.title).unwrap_or_else(|_| a.title.clone()),
                    session_id,
                    tool_name: a.tool_name.clone(),
                    summary: text.summary.clone(),
                    detail: text.detail.clone(),
                    flags: text.flags.clone(),
                })
            })
            .collect()
    }

    fn new_session(&mut self, cwd: &str) -> Result<String, String> {
        self.engine.new_session(cwd.to_string()).map(|s| s.id).map_err(|e| e.to_string())
    }

    fn send(&mut self, session_id: &str, text: &str, mode: &str, model: Option<&str>, effort: Option<crate::router::Effort>, files: &[String]) -> Result<(), String> {
        let opts = crate::engine::SendOpts { pin: model.map(String::from), effort, attachments: files.to_vec() };
        if text.starts_with("/routee-result ") {
            let session = self.engine.session(session_id).map_err(|e| e.to_string())?;
            let action = remote::transcript_action(&session.entries, text)?;
            return start_turn(self.engine, session_id, &action, mode, opts);
        }
        start_turn(self.engine, session_id, text, mode, opts)
    }

    fn stop(&mut self, session_id: &str) {
        let engine = self.engine.clone();
        let sid = session_id.to_string();
        spawn(async move { engine.stop(&sid).await });
    }

    fn rename(&mut self, session_id: &str, title: &str) -> Result<(), String> {
        self.engine.rename_session(session_id, title).map_err(|e| e.to_string())
    }

    fn delete(&mut self, session_id: &str) -> Result<(), String> {
        self.engine.delete_session(session_id).map_err(|e| e.to_string())
    }

    fn queue(&mut self, session_id: &str, text: &str, mode: &str, model: Option<&str>, effort: Option<crate::router::Effort>) -> Result<(), String> {
        let opts = crate::engine::SendOpts { pin: model.map(String::from), effort, ..Default::default() };
        if text.starts_with("/routee-result ") { return Err("Wait for the turn to finish.".into()); }
        self.engine.submit(session_id.to_string(), text.to_string(), mode.to_string(), opts);
        Ok(())
    }

    fn unqueue(&mut self, session_id: &str, index: usize) -> bool {
        self.engine.unqueue(session_id, index)
    }

    fn mark(&mut self, session_id: &str, pinned: bool, archived: bool) -> Result<(), String> {
        self.engine.mark_session(session_id, pinned, archived).map_err(|e| e.to_string())
    }

    fn search(&self, query: &str) -> Vec<String> {
        crate::store::search(query)
    }

    fn side_item(&self, session_id: &str) -> Option<routee_phone_core::proto::SessionItem> {
        let s = self.engine.session(session_id).ok().filter(|s| s.side_of.is_some())?;
        Some(routee_phone_core::proto::SessionItem {
            busy: self.engine.is_busy(&s.id),
            trusted: self.engine.is_trusted(&s.cwd),
            id: s.id,
            title: s.title,
            cwd: s.cwd,
            ..Default::default()
        })
    }

    fn route_vote(&mut self, session_id: &str, route_id: &str, direction: &str) -> Result<(), String> {
        self.engine.route_feedback(session_id, route_id, direction).map_err(|e| e.to_string())
    }

    fn side(&mut self, parent: &str, open: bool) -> Result<String, String> {
        if open {
            return self.engine.side_chat(parent).map(|s| s.id).map_err(|e| e.to_string());
        }
        // Stopping its answer takes a moment; the app doesn't wait for it.
        let engine = self.engine.clone();
        let parent = parent.to_string();
        spawn(async move {
            let _ = engine.clear_side_chat(&parent).await;
        });
        Ok(String::new())
    }

    fn question_session(&self, request_id: &str) -> Option<String> {
        self.engine.pending_questions().into_iter().find(|q| q.request_id == request_id).map(|q| q.session_id)
    }

    fn answer_question(&mut self, request_id: &str, replies: Option<&[routee_phone_core::question::Reply]>) -> Result<(), String> {
        self.engine.answer_question(request_id, replies.map(|r| r.to_vec()))
    }

    fn decide(&mut self, request_id: &str, allow: bool) -> Resolved {
        resolve_from_phone(self.engine, request_id, allow)
    }
}

/// Starts a turn as the session view does. A failure that stops the turn starting is reported as
/// an error notice, which the app hears about like any other.
fn start_turn(engine: &Arc<Engine>, session_id: &str, prompt: &str, mode: &str, opts: crate::engine::SendOpts) -> Result<(), String> {
    if engine.is_busy(session_id) {
        return Err("that chat is already running".into());
    }
    let engine = engine.clone();
    let files = opts.attachments.clone();
    let (sid, prompt, mode) = (session_id.to_string(), prompt.to_string(), mode.to_string());
    spawn(async move {
        if let Err(er) = engine.clone().send(sid.clone(), prompt, remote::engine_mode(&mode).to_string(), opts).await {
            engine.emit(UiEvent::Entry { session_id: sid, entry: Entry::Notice { level: "err".into(), text: er.to_string() } });
        }
        // Uploaded files are for this turn only.
        for f in files {
            let _ = std::fs::remove_file(f);
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn phone_menu_has_slashes_and_skips_hidden_names() {
        let out = super::phone_commands(vec!["compact".into(), "/simplify".into(), "__hidden".into(), "compact".into()]);
        assert!(out.contains(&"/new".to_string()));
        assert!(out.contains(&"/compact".to_string()));
        assert!(out.contains(&"/simplify".to_string()));
        assert!(!out.iter().any(|c| c.contains("hidden")));
        assert_eq!(out.iter().filter(|c| *c == "/compact").count(), 1);
        assert!(out.iter().all(|c| c.starts_with('/')));
    }

    use super::*;
    use serde_json::json;

    #[test]
    fn a_side_chat_or_a_deleted_one_ends_without_notifying() {
        let mut s = crate::store::Session::new("C:/p".into());
        assert!(!ends_quietly(Some(&s)));
        s.side_of = Some("main".into());
        assert!(ends_quietly(Some(&s)));
        assert!(ends_quietly(None), "deleted while its turn ran");
    }

    #[test]
    fn protected_actions_are_flagged() {
        assert!(touches_protected("Write", &json!({"file_path": "C:/p/.mcp.json"})));
        assert!(touches_protected("Edit", &json!({"file_path": "/p/.git/hooks/pre-commit"})));
        assert!(touches_protected("Write", &json!({"file_path": "/p/.env"})));
        assert!(touches_protected("Bash", &json!({"command": "echo x >> CLAUDE.md"})));
        assert!(!touches_protected("Edit", &json!({"file_path": "/p/src/main.rs"})));
        assert!(!touches_protected("Bash", &json!({"command": "cargo test"})));
        let text = approval_text("Write", &json!({"file_path": "/p/AGENTS.md"}));
        assert_eq!(text.flags, vec![Flag::ProtectedPath]);
        assert!(text.summary.contains("Check the full input"));
    }
}
