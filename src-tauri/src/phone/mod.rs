//! The phone companion service (docs/phone.md).
//!
//! - **Off by default.** Nothing listens until the user turns phone calls on and picks private
//!   addresses to listen on (see [`net`]).
//! - **Connections.** Each paired phone keeps one authenticated link open (post-quantum TLS plus
//!   channel binding, from `routee-phone-core`). Revoking a device drops it from the store and
//!   closes its open link.
//! - **Ringing.** The service watches the engine's events (approvals, turns ending, clarify
//!   questions) and rings connected phones according to [`ring`]: only while you're away,
//!   outside quiet hours, batched, with one retry.
//! - **Calls.** Answering hands the phone what's waiting: approvals with spoken text built by
//!   code from the raw tool input, plus everything else as on-screen notices. Speech (Whisper
//!   and TTS) comes in a later step. Until then nothing can be approved from the phone, and the
//!   `Speak` text is only shown as a caption.

pub mod idle;
pub mod net;
pub mod ring;
pub mod store;

use crate::engine::{Engine, UiEvent};
use crate::guard::{command_concern, Guard};
use crate::store::Entry;
use ring::{ring_item, ApprovalInfo, Policy, Ringer};
use routee_phone_core::approval::{self, Flag};
use routee_phone_core::frame::{self, Frame};
use routee_phone_core::proto::{Msg, RingItem, RingReason, ShowKind};
use routee_phone_core::server::{Authed, PhoneServer};
use routee_phone_core::DeviceStore;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use store::{DesktopStore, Keychain};
use tauri::async_runtime::{spawn, JoinHandle};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Notify, Semaphore};

const PAIRING_TTL: Duration = Duration::from_secs(5 * 60);
const TICK: Duration = Duration::from_secs(15);
/// Connections allowed to be mid-handshake at once; more are dropped.
const MAX_HANDSHAKES: usize = 8;

struct Core {
    server: Arc<PhoneServer>,
    store: Arc<DesktopStore>,
}

struct Conn {
    gen: u64,
    tx: mpsc::UnboundedSender<Msg>,
    kill: Arc<Notify>,
    unlocked: bool,
    /// Approvals the user confirmed looking at on screen (`Msg::Seen`).
    seen: HashSet<String>,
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
}

#[derive(Default)]
struct TurnFlags {
    failed: bool,
    clarify: bool,
}

pub struct Phone {
    engine: Arc<Engine>,
    core: Mutex<Option<Arc<Core>>>,
    rt: Mutex<Runtime>,
    ringer: Mutex<Ringer>,
    turns: Mutex<HashMap<String, TurnFlags>>,
    handshakes: Arc<Semaphore>,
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
    /// Seconds since the last keyboard or mouse input, when it can be read.
    pub idle_secs: Option<u64>,
    /// Items waiting to be rung or answered.
    pub waiting: usize,
}

#[derive(Serialize)]
pub struct PairingView {
    /// QR modules, row by row: `width * width` booleans, true = dark.
    pub qr: Vec<bool>,
    pub width: usize,
    pub addrs: Vec<String>,
    pub port: u16,
    pub fingerprint: String,
    pub expires: u64,
}

impl Phone {
    /// Creates the service, hooks it to the engine's events and applies the saved settings.
    pub fn start(engine: Arc<Engine>) -> Arc<Phone> {
        let phone = Arc::new(Phone {
            engine: engine.clone(),
            core: Mutex::new(None),
            rt: Mutex::new(Runtime::default()),
            ringer: Mutex::new(Ringer::default()),
            turns: Mutex::new(HashMap::new()),
            handshakes: Arc::new(Semaphore::new(MAX_HANDSHAKES)),
        });
        let (tx, mut rx) = mpsc::unbounded_channel();
        engine.set_event_tap(tx);
        let me = phone.clone();
        spawn(async move {
            while let Some(ev) = rx.recv().await {
                me.on_event(ev);
            }
        });
        let me = phone.clone();
        spawn(async move {
            loop {
                tokio::time::sleep(TICK).await;
                me.tick();
            }
        });
        phone.apply();
        phone
    }

    /// Loads (or on first use, creates) routee's phone identity and the paired devices. This is
    /// the first point the keychain is touched, so users who never turn phone calls on never see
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
            // Phones pinned the old identity and can't connect; drop them.
            st.clear();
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
    /// addresses; turning phone calls off closes them.
    pub fn apply(self: &Arc<Self>) {
        let cfg = self.engine.cfg().phone;
        let mut errors = vec![];
        let mut wanted: Vec<SocketAddr> = vec![];
        if cfg.enabled {
            if cfg.bind_addrs.is_empty() {
                errors.push("pick at least one address to listen on".to_string());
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
            wanted.into_iter().filter(|a| !rt.listeners.contains_key(a)).collect()
        };
        if !cfg.enabled {
            if let Some(c) = &*self.core.lock().unwrap() {
                c.server.cancel_pairing();
            }
        }
        if let Some(core) = core {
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

    async fn run_conn(self: Arc<Self>, a: Authed<TcpStream>) {
        let device_id = a.device.id.clone();
        let (mut rd, mut wr) = tokio::io::split(a.stream);
        let (tx, mut rx) = mpsc::unbounded_channel::<Msg>();
        let kill = Arc::new(Notify::new());
        let gen = {
            let mut rt = self.rt.lock().unwrap();
            rt.next_gen += 1;
            let gen = rt.next_gen;
            let conn = Conn { gen, tx, kill: kill.clone(), unlocked: false, seen: HashSet::new() };
            // The same phone reconnecting replaces its old link.
            if let Some(old) = rt.conns.insert(device_id.clone(), conn) {
                old.kill.notify_one();
            }
            gen
        };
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
                        Err(_) => break, // a phone sending malformed messages is dropped
                    },
                    Ok(Frame::Audio { .. }) => {} // speech comes in a later step
                    Err(_) => break,
                },
                _ = kill.notified() => break,
            }
        }
        writer.abort();
        {
            let mut rt = self.rt.lock().unwrap();
            if rt.conns.get(&device_id).is_some_and(|c| c.gen == gen) {
                rt.conns.remove(&device_id);
            }
        }
        self.emit();
    }

    fn send(&self, device_id: &str, m: Msg) {
        if let Some(c) = self.rt.lock().unwrap().conns.get(device_id) {
            let _ = c.tx.send(m);
        }
    }

    fn broadcast(&self, m: Msg, except: Option<&str>) {
        for (id, c) in &self.rt.lock().unwrap().conns {
            if Some(id.as_str()) != except {
                let _ = c.tx.send(m.clone());
            }
        }
    }

    fn on_msg(&self, device_id: &str, m: Msg) {
        match m {
            Msg::Ping { n } => self.send(device_id, Msg::Pong { n }),
            Msg::LockState { unlocked } => {
                if let Some(c) = self.rt.lock().unwrap().conns.get_mut(device_id) {
                    c.unlocked = unlocked;
                }
                self.emit();
            }
            Msg::Seen { request_id } => {
                if let Some(c) = self.rt.lock().unwrap().conns.get_mut(device_id) {
                    c.seen.insert(request_id);
                }
            }
            Msg::Answer { call_id } => self.on_answer(device_id, &call_id),
            Msg::Dial { call_id } => self.on_dial(device_id, &call_id),
            // Hangup needs nothing yet; routee → phone messages from a phone are ignored.
            _ => {}
        }
    }

    fn on_answer(&self, device_id: &str, call_id: &str) {
        let items = self.ringer.lock().unwrap().answered();
        self.broadcast(Msg::Hangup { call_id: call_id.into(), reason: "answered on another phone".into() }, Some(device_id));
        self.send(device_id, Msg::Speak { call_id: call_id.into(), text: summary(&items) });
        for (item, info) in items {
            let m = match info {
                Some(info) => approval_msg(call_id, &info),
                None => Msg::Show { call_id: call_id.into(), kind: ShowKind::Notice, title: item.title.clone(), body: reason_text(item.reason).into() },
            };
            self.send(device_id, m);
        }
        self.emit();
    }

    fn on_dial(&self, device_id: &str, call_id: &str) {
        let approvals = self.ringer.lock().unwrap().approvals();
        let sessions: Vec<String> = crate::store::list()
            .into_iter()
            .filter(|s| !s.chat)
            .take(8)
            .map(|s| format!("{} · {}", s.title, s.cwd))
            .collect();
        let mut text = "routee here.".to_string();
        if !approvals.is_empty() {
            text.push_str(&format!(" {} waiting for your approval.", plural(approvals.len(), "action is", "actions are")));
        }
        text.push_str(" Which session?");
        self.send(device_id, Msg::Speak { call_id: call_id.into(), text });
        self.send(device_id, Msg::Show { call_id: call_id.into(), kind: ShowKind::Sessions, title: "recent sessions".into(), body: sessions.join("\n") });
        for (_, info) in approvals {
            self.send(device_id, approval_msg(call_id, &info));
        }
    }

    /// Watches the engine's events for things worth ringing about.
    fn on_event(&self, ev: UiEvent) {
        if !self.engine.cfg().phone.enabled {
            return;
        }
        let now = Instant::now();
        match ev {
            UiEvent::Permission { request_id, session_id, tool_name, input } => {
                let title = format!("{tool_name} · {}", self.session_title(&session_id));
                let info = ApprovalInfo { request_id: request_id.clone(), tool_name, input };
                self.ringer.lock().unwrap().add(request_id, ring_item(RingReason::Approval, &session_id, &title), Some(info), now);
            }
            UiEvent::PermissionResolved { request_id } => {
                self.ringer.lock().unwrap().remove(&request_id);
                self.broadcast(Msg::ApprovalResolved { request_id }, None);
            }
            UiEvent::Busy { session_id, busy: true } => {
                self.turns.lock().unwrap().insert(session_id.clone(), TurnFlags::default());
                self.ringer.lock().unwrap().session_restarted(&session_id);
            }
            UiEvent::Busy { session_id, busy: false } => {
                let flags = self.turns.lock().unwrap().remove(&session_id).unwrap_or_default();
                let chat = self.engine.session(&session_id).map(|s| s.chat).unwrap_or(false);
                if chat || flags.clarify {
                    return;
                }
                let reason = if flags.failed { RingReason::TurnFailed } else { RingReason::TurnFinished };
                let title = self.session_title(&session_id);
                self.ringer.lock().unwrap().add(format!("turn:{session_id}"), ring_item(reason, &session_id, &title), None, now);
            }
            UiEvent::Entry { session_id, entry: Entry::Notice { level, .. } } if level == "err" => {
                // During the turn, remember it; just after it ended (send_prompt reports a
                // failed `send` after busy goes false), correct the item already queued.
                let mut turns = self.turns.lock().unwrap();
                if let Some(t) = turns.get_mut(&session_id) {
                    t.failed = true;
                } else {
                    drop(turns);
                    self.ringer.lock().unwrap().mark_failed(&session_id, now, Duration::from_secs(10));
                }
            }
            UiEvent::Entry { session_id, entry: Entry::Clarify { .. } } => {
                self.turns.lock().unwrap().entry(session_id.clone()).or_default().clarify = true;
                let title = self.session_title(&session_id);
                self.ringer.lock().unwrap().add(format!("clarify:{session_id}"), ring_item(RingReason::Clarify, &session_id, &title), None, now);
            }
            _ => {}
        }
    }

    fn session_title(&self, session_id: &str) -> String {
        self.engine.session(session_id).map(|s| s.title).unwrap_or_else(|_| "a session".into())
    }

    fn tick(&self) {
        let cfg = self.engine.cfg().phone;
        if !cfg.enabled || self.rt.lock().unwrap().conns.is_empty() {
            return; // no phone to ring: don't use up the items' rings
        }
        let idle = idle::idle();
        let minute = {
            use chrono::Timelike;
            let t = chrono::Local::now();
            t.hour() * 60 + t.minute()
        };
        let batch = self.ringer.lock().unwrap().due(Instant::now(), idle, minute, &Policy::from_config(&cfg));
        if let Some(items) = batch {
            let call_id = uuid::Uuid::new_v4().to_string();
            self.broadcast(Msg::Ring { call_id, items }, None);
        }
    }

    // ---------- commands ----------

    pub fn status(&self) -> Status {
        let cfg = self.engine.cfg().phone;
        // Don't touch the keychain for someone who has never set phone calls up.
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
            idle_secs: idle::idle().map(|d| d.as_secs()),
            waiting: self.ringer.lock().unwrap().len(),
        }
    }

    /// Opens a five-minute pairing window and returns its QR code.
    pub fn begin_pairing(&self) -> Result<PairingView, String> {
        let cfg = self.engine.cfg().phone;
        if !cfg.enabled {
            return Err("turn phone calls on first".into());
        }
        let addrs: Vec<String> = self.rt.lock().unwrap().listening.iter().filter_map(|a| a.parse::<SocketAddr>().ok()).map(|a| a.ip().to_string()).collect();
        if addrs.is_empty() {
            return Err("routee isn't listening on any address yet".into());
        }
        let core = self.core()?;
        let offer = core.server.begin_pairing(addrs.clone(), cfg.port, PAIRING_TTL);
        let code = qrcode::QrCode::new(offer.to_qr().as_bytes()).map_err(|e| e.to_string())?;
        let qr = code.to_colors().into_iter().map(|c| c == qrcode::Color::Dark).collect();
        self.emit();
        Ok(PairingView { qr, width: code.width(), addrs, port: cfg.port, fingerprint: offer.server_fp.clone(), expires: offer.expires })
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
        if let Some(c) = self.rt.lock().unwrap().conns.remove(id) {
            c.kill.notify_one();
        }
        self.emit();
        Ok(existed)
    }
}

/// The approval message for a call. The spoken text comes from `approval::describe`, which
/// builds it from the raw input, never from a model.
fn approval_msg(call_id: &str, info: &ApprovalInfo) -> Msg {
    let mut text = approval::describe(&info.tool_name, &info.input);
    if touches_protected(&info.tool_name, &info.input) {
        text = text.with_flag(Flag::ProtectedPath);
    }
    Msg::Approval {
        call_id: call_id.into(),
        request_id: info.request_id.clone(),
        tool_name: info.tool_name.clone(),
        spoken: text.spoken,
        detail: text.detail,
        flags: text.flags,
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

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

fn reason_text(r: RingReason) -> &'static str {
    match r {
        RingReason::Approval => "waiting for your approval",
        RingReason::TurnFinished => "finished",
        RingReason::TurnFailed => "failed",
        RingReason::Clarify => "has questions before it runs",
    }
}

/// What routee says when a call is answered.
fn summary(items: &[(RingItem, Option<ApprovalInfo>)]) -> String {
    if items.is_empty() {
        return "routee here. Nothing is waiting any more.".into();
    }
    let parts: Vec<String> = items.iter().map(|(i, _)| format!("{} {}", i.title, reason_text(i.reason))).collect();
    format!("routee here. {} waiting: {}.", plural(items.len(), "thing", "things"), parts.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn protected_actions_are_flagged() {
        assert!(touches_protected("Write", &json!({"file_path": "C:/p/.mcp.json"})));
        assert!(touches_protected("Edit", &json!({"file_path": "/p/.git/hooks/pre-commit"})));
        assert!(touches_protected("Write", &json!({"file_path": "/p/.env"})));
        assert!(touches_protected("Bash", &json!({"command": "echo x >> CLAUDE.md"})));
        assert!(!touches_protected("Edit", &json!({"file_path": "/p/src/main.rs"})));
        assert!(!touches_protected("Bash", &json!({"command": "cargo test"})));
        match approval_msg("c", &ApprovalInfo { request_id: "r".into(), tool_name: "Write".into(), input: json!({"file_path": "/p/AGENTS.md"}) }) {
            Msg::Approval { flags, spoken, .. } => {
                assert_eq!(flags, vec![Flag::ProtectedPath]);
                assert!(spoken.contains("Look at the screen"));
            }
            m => panic!("unexpected {m:?}"),
        }
    }

    #[test]
    fn answer_summary_reads_naturally() {
        let items = vec![
            (ring_item(RingReason::Approval, "s", "Bash · shop-api"), None),
            (ring_item(RingReason::TurnFinished, "s2", "fix flaky test"), None),
        ];
        assert_eq!(summary(&items), "routee here. 2 things waiting: Bash · shop-api waiting for your approval; fix flaky test finished.");
        assert_eq!(summary(&[]), "routee here. Nothing is waiting any more.");
    }
}
