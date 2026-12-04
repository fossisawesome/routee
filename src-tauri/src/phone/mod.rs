//! The phone companion service (docs/phone.md).
//!
//! - **Off by default.** Nothing listens until the user turns phone calls on and picks private
//!   addresses to listen on (see [`net`]), or joins a relay (docs/relay.md): then routee holds
//!   one outgoing connection to it and phones reach routee through it, on any network.
//! - **Connections.** Each paired phone keeps one authenticated link open (post-quantum TLS plus
//!   channel binding, from `routee-phone-core`). Revoking a device drops it from the store and
//!   closes its open link.
//! - **Ringing.** The service watches the engine's events (approvals, turns ending, clarify
//!   questions) and rings connected phones according to [`ring`]: only while you're away,
//!   outside quiet hours, batched, with one retry.
//! - **Calls.** Answering hands the phone what's waiting: notices on screen, and approvals asked
//!   one at a time, with spoken text built by code from the raw tool input. The rules for
//!   answering them by voice live in [`call`].

pub mod call;
pub mod idle;
pub mod models;
pub mod net;
pub mod ring;
pub mod speech;
pub mod talk;
pub mod voice;
pub mod store;

use crate::engine::{Engine, UiEvent};
use crate::guard::{command_concern, Guard};
use crate::store::Entry;
use call::{Call, PhoneState, Resolved, Utterance};
use ring::{ring_item, ApprovalInfo, Policy, Ringer};
use routee_phone_core::approval::{self, ApprovalText, Flag};
use routee_phone_core::frame::{self, Frame};
use routee_phone_core::proto::{Msg, RingItem, RingReason, ShowKind};
use routee_phone_core::relay;
use routee_phone_core::server::{Authed, PhoneServer};
use routee_phone_core::DeviceStore;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use speech::Speech;
use store::{DesktopStore, Keychain};
use voice::{Ear, Heard, Mouth, Out};
use tauri::async_runtime::{spawn, JoinHandle};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, Notify, Semaphore};

const PAIRING_TTL: Duration = Duration::from_secs(5 * 60);
const TICK: Duration = Duration::from_secs(15);
/// Connections allowed to be mid-handshake at once; more are dropped.
const MAX_HANDSHAKES: usize = 8;
/// Waits between attempts to reach the relay: doubling from the first to the last.
const RELAY_RETRY: (Duration, Duration) = (Duration::from_secs(2), Duration::from_secs(60));

struct Core {
    server: Arc<PhoneServer>,
    store: Arc<DesktopStore>,
}

struct Conn {
    gen: u64,
    tx: mpsc::UnboundedSender<Out>,
    /// routee's voice on this link, when it speaks on the PC.
    mouth: Option<Mouth>,
    /// `Speak` ids sent that the phone hasn't finished playing.
    speaking: HashSet<u64>,
    kill: Arc<Notify>,
    unlocked: bool,
    /// Approvals the user confirmed looking at on screen (`Msg::Seen`) while unlocked.
    seen: HashSet<String>,
    /// The call in progress on this phone, if any.
    call: Option<Call>,
}

impl Conn {
    /// Sends a message. Speech goes through routee's voice when it has one; stopping cuts it.
    fn post(&mut self, m: Msg) {
        match m {
            Msg::Speak { call_id, id, text, .. } => {
                self.speaking.insert(id);
                match &self.mouth {
                    Some(mouth) => mouth.say(&call_id, id, &text),
                    None => {
                        let _ = self.tx.send(Out::Msg(Msg::Speak { call_id, id, text, audio: false }));
                    }
                }
            }
            Msg::StopSpeaking { call_id } => {
                if let Some(mouth) = &self.mouth {
                    mouth.stop();
                }
                self.speaking.clear();
                let _ = self.tx.send(Out::Msg(Msg::StopSpeaking { call_id }));
            }
            m => {
                let _ = self.tx.send(Out::Msg(m));
            }
        }
    }
}

/// Speech models loaded for calls, and the settings they were loaded for.
#[derive(Default)]
enum SpeechState {
    #[default]
    Unloaded,
    Loading,
    Ready(Arc<Speech>, (String, String)),
    Failed(String),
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

/// Model downloads started from the phone tab.
#[derive(Default)]
struct Downloads {
    active: bool,
    /// Bytes so far, by model id.
    progress: HashMap<&'static str, u64>,
    error: Option<String>,
    last_emit: Option<Instant>,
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
    speech: Mutex<SpeechState>,
    downloads: Mutex<Downloads>,
    /// Sessions routee promised on a call to call back about when their turn ends.
    callbacks: Mutex<HashSet<String>>,
}

#[derive(Serialize)]
pub struct SpeechView {
    /// "ready", "loading", "failed" or "unloaded" (loads when a call starts).
    pub state: &'static str,
    pub problem: Option<String>,
    /// The Whisper model "auto" picks on this PC.
    pub auto_stt: String,
    pub models: Vec<models::ModelView>,
    pub downloading: bool,
    pub download_error: Option<String>,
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
    pub speech: SpeechView,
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
        let phone = Arc::new(Phone {
            engine: engine.clone(),
            core: Mutex::new(None),
            rt: Mutex::new(Runtime::default()),
            ringer: Mutex::new(Ringer::default()),
            turns: Mutex::new(HashMap::new()),
            handshakes: Arc::new(Semaphore::new(MAX_HANDSHAKES)),
            speech: Mutex::new(SpeechState::Unloaded),
            downloads: Mutex::new(Downloads::default()),
            callbacks: Mutex::new(HashSet::new()),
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
    /// addresses; turning phone calls off closes them.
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
        let (tx, mut rx) = mpsc::unbounded_channel::<Out>();
        let kill = Arc::new(Notify::new());
        let mouth = self.speech().filter(|s| s.speaks()).map(|s| Mouth::spawn(s, tx.clone()));
        let gen = {
            let mut rt = self.rt.lock().unwrap();
            rt.next_gen += 1;
            let gen = rt.next_gen;
            let conn = Conn { gen, tx, mouth, speaking: HashSet::new(), kill: kill.clone(), unlocked: false, seen: HashSet::new(), call: None };
            // The same phone reconnecting replaces its old link.
            if let Some(old) = rt.conns.insert(device_id.clone(), conn) {
                old.kill.notify_one();
            }
            gen
        };
        self.emit();
        self.clone().load_speech();
        let writer = spawn(async move {
            while let Some(o) = rx.recv().await {
                let sent = match o {
                    Out::Msg(m) => frame::send_msg(&mut wr, &m).await,
                    Out::Audio { seq, opus } => frame::write_frame(&mut wr, &Frame::Audio { seq, opus }).await,
                };
                if sent.is_err() {
                    break;
                }
            }
        });
        // Speech is transcribed in order, off the network loop.
        let (heard_tx, mut heard_rx) = mpsc::unbounded_channel::<Heard>();
        let me = self.clone();
        let dev = device_id.clone();
        let transcriber = spawn(async move {
            while let Some(h) = heard_rx.recv().await {
                let Some(speech) = me.speech() else { continue };
                let samples = h.samples;
                let Ok((text, confidence)) = tauri::async_runtime::spawn_blocking(move || speech.transcribe(&samples)).await else { continue };
                if text.is_empty() {
                    continue;
                }
                me.with_call(&dev, |call, _, out| out.push(Msg::Heard { call_id: call.id.clone(), text: text.clone(), confidence }));
                me.on_utterance(&dev, Utterance { text, confidence, started: h.started });
            }
        });
        let mut ear: Option<Ear> = None;
        loop {
            tokio::select! {
                f = frame::read_frame(&mut rd) => match f {
                    Ok(Frame::Control(b)) => match serde_json::from_slice::<Msg>(&b) {
                        Ok(m) => {
                            if matches!(m, Msg::Answer { .. } | Msg::Dial { .. }) {
                                self.clone().load_speech();
                            }
                            self.on_msg(&device_id, m);
                        }
                        Err(_) => break, // a phone sending malformed messages is dropped
                    },
                    Ok(Frame::Audio { seq, opus }) => self.on_audio(&device_id, &mut ear, &heard_tx, seq, &opus),
                    Err(_) => break,
                },
                _ = kill.notified() => break,
            }
        }
        writer.abort();
        transcriber.abort();
        {
            let mut rt = self.rt.lock().unwrap();
            if rt.conns.get(&device_id).is_some_and(|c| c.gen == gen) {
                rt.conns.remove(&device_id);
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

    /// The loaded speech models, if they're ready.
    fn speech(&self) -> Option<Arc<Speech>> {
        match &*self.speech.lock().unwrap() {
            SpeechState::Ready(s, _) => Some(s.clone()),
            _ => None,
        }
    }

    /// Why speech can't be used right now, if it can't.
    fn speech_problem(&self) -> Option<String> {
        match &*self.speech.lock().unwrap() {
            SpeechState::Ready(..) => None,
            SpeechState::Loading => Some("Speech is still loading.".into()),
            SpeechState::Failed(e) => Some(e.clone()),
            SpeechState::Unloaded => Some("Speech isn't set up yet.".into()),
        }
    }

    /// Loads the speech models in the background, if they're downloaded and not loaded already
    /// for the current settings.
    fn load_speech(self: Arc<Self>) {
        let cfg = self.engine.cfg().phone;
        let key = (cfg.stt_model.clone(), cfg.tts.clone());
        {
            let mut st = self.speech.lock().unwrap();
            match &*st {
                SpeechState::Loading => return,
                SpeechState::Ready(_, k) if *k == key => return,
                _ => {}
            }
            if !models::needed(&cfg).iter().all(|m| models::installed(m)) {
                *st = SpeechState::Failed("The speech models aren't downloaded yet. Download them in routee's phone tab.".into());
                return;
            }
            *st = SpeechState::Loading;
        }
        spawn(async move {
            let loaded = tauri::async_runtime::spawn_blocking(move || Speech::load(&cfg)).await;
            let state = match loaded {
                Ok(Ok(s)) => SpeechState::Ready(Arc::new(s), key),
                Ok(Err(e)) => SpeechState::Failed(format!("Speech couldn't load: {e}")),
                Err(e) => SpeechState::Failed(format!("Speech couldn't load: {e}")),
            };
            *self.speech.lock().unwrap() = state;
            // Phones already connected get routee's voice from now on (or, with the phone's own
            // voice chosen, stop getting it).
            let voice = self.speech().filter(|s| s.speaks());
            let mut on_call = vec![];
            for (id, c) in self.rt.lock().unwrap().conns.iter_mut() {
                if let Some(m) = c.mouth.take() {
                    m.stop();
                }
                c.mouth = voice.as_ref().map(|s| Mouth::spawn(s.clone(), c.tx.clone()));
                if c.call.is_some() {
                    on_call.push(id.clone());
                }
            }
            // A call that started while speech loaded was told to answer at the PC.
            let news = match self.speech_problem() {
                None => "Speech is ready. You can answer me now.".to_string(),
                Some(p) => format!("{p} Answer at the PC."),
            };
            for id in on_call {
                self.with_call(&id, |call, _, out| {
                    call.say(news.clone(), out);
                });
            }
            self.emit();
        });
    }

    /// Microphone audio from a phone on a call.
    fn on_audio(&self, device_id: &str, ear: &mut Option<Ear>, heard: &mpsc::UnboundedSender<Heard>, seq: u32, opus: &[u8]) {
        let on_call = self.rt.lock().unwrap().conns.get(device_id).is_some_and(|c| c.call.is_some());
        let Some(speech) = self.speech().filter(|_| on_call) else { return };
        if ear.is_none() {
            *ear = Ear::new(&speech).ok();
        }
        let Some(e) = ear.as_mut() else { return };
        let Ok((done, began)) = e.push(seq, opus, Instant::now()) else { return };
        if began {
            // Barge-in: talking over routee stops it, except while it reads out an approval.
            let mut rt = self.rt.lock().unwrap();
            if let Some(c) = rt.conns.get_mut(device_id) {
                let asking = c.call.as_ref().is_some_and(|k| k.is_asking());
                if !asking && !c.speaking.is_empty() {
                    let call_id = c.call.as_ref().map(|k| k.id.clone()).unwrap_or_default();
                    c.post(Msg::StopSpeaking { call_id });
                }
            }
        }
        for h in done {
            let _ = heard.send(h);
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
                // Only a look at an unlocked screen counts.
                if let Some(c) = self.rt.lock().unwrap().conns.get_mut(device_id).filter(|c| c.unlocked) {
                    c.seen.insert(request_id);
                }
            }
            Msg::Spoken { call_id, id } => {
                if let Some(c) = self.rt.lock().unwrap().conns.get_mut(device_id) {
                    c.speaking.remove(&id);
                    if let Some(call) = c.call.as_mut().filter(|k| k.id == call_id) {
                        if call.spoken(id, Instant::now()) {
                            // The goodbye has been said.
                            c.call = None;
                            c.post(Msg::Hangup { call_id, reason: "routee hung up".into() });
                        }
                    }
                }
            }
            Msg::Hangup { call_id, .. } => {
                if let Some(c) = self.rt.lock().unwrap().conns.get_mut(device_id) {
                    if c.call.as_ref().is_some_and(|k| k.id == call_id) {
                        c.call = None;
                    }
                }
            }
            Msg::Answer { call_id } => self.on_answer(device_id, &call_id),
            Msg::Dial { call_id } => self.on_dial(device_id, &call_id),
            // routee → phone messages coming from a phone are ignored.
            _ => {}
        }
    }

    /// Runs `f` on this phone's call, then sends what it produced.
    fn with_call(&self, device_id: &str, f: impl FnOnce(&mut Call, &PhoneState, &mut Vec<Msg>)) {
        let mut out = vec![];
        let mut rt = self.rt.lock().unwrap();
        let Some(c) = rt.conns.get_mut(device_id) else { return };
        let Some(call) = c.call.as_mut() else { return };
        let phone = PhoneState { unlocked: c.unlocked, seen: &c.seen };
        f(call, &phone, &mut out);
        for m in out {
            c.post(m);
        }
    }

    /// Starts a call on this phone, ending any other call (another phone answered).
    fn begin_call(&self, device_id: &str, call_id: &str) {
        let mut rt = self.rt.lock().unwrap();
        for (id, c) in rt.conns.iter_mut() {
            if id != device_id {
                if let Some(old) = c.call.take() {
                    c.post(Msg::Hangup { call_id: old.id, reason: "answered on another phone".into() });
                }
            }
        }
        if let Some(c) = rt.conns.get_mut(device_id) {
            c.call = Some(Call::new(call_id));
            c.speaking.clear();
        }
    }

    /// What the user said on a call, transcribed. Approvals take it first.
    pub fn on_utterance(&self, device_id: &str, u: Utterance) {
        let engine = self.engine.clone();
        self.with_call(device_id, |call, phone, out| {
            if call.heard(&u, phone, &mut |info, allow| resolve_from_phone(&engine, info, allow), out) {
                return;
            }
            call.converse(&u, phone, &mut EngineTalk(&engine), Instant::now(), out);
        });
    }

    fn on_answer(&self, device_id: &str, call_id: &str) {
        let items = self.ringer.lock().unwrap().answered();
        self.broadcast(Msg::Hangup { call_id: call_id.into(), reason: "answered on another phone".into() }, Some(device_id));
        self.begin_call(device_id, call_id);
        let problem = self.speech_problem();
        // How each finished, failed or clarify turn went, and the session to talk about next.
        let outcomes: Vec<(String, String)> = items
            .iter()
            .filter(|(_, info)| info.is_none())
            .map(|(item, _)| turn_outcome(&self.engine, &item.session_id))
            .collect();
        let focus = items.iter().rev().find(|(_, info)| info.is_none()).and_then(|(item, _)| self.engine.session(&item.session_id).ok());
        self.with_call(device_id, |call, _, out| {
            call.say(summary(&items), out);
            if let Some(p) = &problem {
                call.say(format!("{p} Until then, answer at the PC."), out);
            }
            let mut said = outcomes.iter();
            for (item, info) in items {
                match info {
                    Some(info) => call.add_approval(info, out),
                    None => {
                        let (spoken, full) = said.next().cloned().unwrap_or_default();
                        call.show(ShowKind::Reply, &format!("{} · {}", item.title, reason_text(item.reason)), &full, out);
                        if !spoken.is_empty() && !call.is_asking() {
                            call.say(format!("{}: {spoken}", item.title), out);
                        }
                    }
                }
            }
            if let Some(s) = focus {
                call.focus(talk::SessionRef { id: s.id, title: s.title, cwd: s.cwd });
            }
        });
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
        if approvals.is_empty() {
            text.push_str(" Which session?");
        }
        let problem = self.speech_problem();
        self.begin_call(device_id, call_id);
        self.with_call(device_id, |call, _, out| {
            call.say(text, out);
            if let Some(p) = &problem {
                call.say(format!("{p} Until then, answer at the PC."), out);
            }
            call.show(ShowKind::Sessions, "recent sessions", &sessions.join("\n"), out);
            for (_, info) in approvals {
                call.add_approval(info, out);
            }
        });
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
                self.ringer.lock().unwrap().add(request_id, ring_item(RingReason::Approval, &session_id, &title), Some(info.clone()), now);
                // Asked straight away on a call already in progress.
                for id in self.calls() {
                    self.with_call(&id, |call, _, out| call.add_approval(info.clone(), out));
                }
            }
            UiEvent::PermissionResolved { request_id } => {
                self.ringer.lock().unwrap().remove(&request_id);
                self.broadcast(Msg::ApprovalResolved { request_id: request_id.clone() }, None);
                for id in self.calls() {
                    self.with_call(&id, |call, _, out| call.resolved_elsewhere(&request_id, out));
                }
            }
            UiEvent::Busy { session_id, busy: true } => {
                self.turns.lock().unwrap().insert(session_id.clone(), TurnFlags::default());
                self.ringer.lock().unwrap().session_restarted(&session_id);
            }
            UiEvent::Busy { session_id, busy: false } => {
                let flags = self.turns.lock().unwrap().remove(&session_id).unwrap_or_default();
                let chat = self.engine.session(&session_id).map(|s| s.chat).unwrap_or(false);
                // A call that sent this turn hears how it went, instead of a ring.
                let following: Vec<String> = self.calls().into_iter().filter(|id| self.call_waits_on(id, &session_id)).collect();
                if !following.is_empty() {
                    let (spoken, full) = turn_outcome(&self.engine, &session_id);
                    for id in following {
                        self.with_call(&id, |call, _, out| call.turn_done(&session_id, &spoken, &full, out));
                    }
                    self.callbacks.lock().unwrap().remove(&session_id);
                    return;
                }
                let promised = self.callbacks.lock().unwrap().remove(&session_id);
                if chat || (flags.clarify && !promised) {
                    return;
                }
                let reason = if flags.clarify {
                    RingReason::Clarify
                } else if flags.failed {
                    RingReason::TurnFailed
                } else {
                    RingReason::TurnFinished
                };
                let title = self.session_title(&session_id);
                let item = ring_item(reason, &session_id, &title);
                let mut ringer = self.ringer.lock().unwrap();
                if promised {
                    ringer.add_callback(format!("turn:{session_id}"), item, now);
                } else {
                    ringer.add(format!("turn:{session_id}"), item, None, now);
                }
            }
            UiEvent::Entry { session_id, entry: Entry::Notice { level, text } } if level == "err" => {
                // During the turn, remember it; just after it ended (send_prompt reports a
                // failed `send` after busy goes false), correct the item already queued.
                let mut turns = self.turns.lock().unwrap();
                if let Some(t) = turns.get_mut(&session_id) {
                    t.failed = true;
                } else {
                    drop(turns);
                    self.ringer.lock().unwrap().mark_failed(&session_id, now, Duration::from_secs(10));
                    // A prompt from a call that never started (busy, refused…): say why.
                    for id in self.calls().into_iter().filter(|id| self.call_waits_on(id, &session_id)) {
                        self.with_call(&id, |call, _, out| call.turn_done(&session_id, &format!("That failed: {}", clip_words(&text, 30)), "", out));
                    }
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

    fn call_waits_on(&self, device_id: &str, session_id: &str) -> bool {
        self.rt.lock().unwrap().conns.get(device_id).and_then(|c| c.call.as_ref()).is_some_and(|k| k.waiting_on(session_id))
    }

    /// Phones with a call in progress.
    fn calls(&self) -> Vec<String> {
        self.rt.lock().unwrap().conns.iter().filter(|(_, c)| c.call.is_some()).map(|(id, _)| id.clone()).collect()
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
        // Turns that run long on a call: routee promises to call back and hangs up.
        for id in self.calls() {
            let mut promised = None;
            self.with_call(&id, |call, _, out| promised = call.too_long(Instant::now(), LONG_TURN, out));
            if let Some(sid) = promised {
                self.callbacks.lock().unwrap().insert(sid);
            }
        }
        // On a call, what's waiting is already being said there: no ringing over it.
        if !self.calls().is_empty() {
            return;
        }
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
            speech: self.speech_view(&cfg),
            relay: if cfg.enabled { rt.relay.clone() } else { None },
        }
    }

    fn speech_view(&self, cfg: &crate::config::PhoneConfig) -> SpeechView {
        let (state, problem) = match &*self.speech.lock().unwrap() {
            SpeechState::Ready(..) => ("ready", None),
            SpeechState::Loading => ("loading", None),
            SpeechState::Failed(e) => ("failed", Some(e.clone())),
            SpeechState::Unloaded => ("unloaded", None),
        };
        let d = self.downloads.lock().unwrap();
        SpeechView {
            state,
            problem,
            auto_stt: models::auto_whisper().id.trim_start_matches("whisper-").into(),
            models: models::ALL.into_iter().map(|m| models::view(m, cfg, d.progress.get(m.id).copied())).collect(),
            downloading: d.active,
            download_error: d.error.clone(),
        }
    }

    /// Downloads the models the current settings need, in the background.
    pub fn download_models(self: &Arc<Self>) -> Result<(), String> {
        let cfg = self.engine.cfg().phone;
        let todo: Vec<&'static models::Model> = models::needed(&cfg).into_iter().filter(|m| !models::installed(m)).collect();
        {
            let mut d = self.downloads.lock().unwrap();
            if d.active {
                return Err("already downloading".into());
            }
            if todo.is_empty() {
                return Ok(());
            }
            *d = Downloads { active: true, ..Downloads::default() };
        }
        self.emit();
        let me = self.clone();
        spawn(async move {
            let mut error = None;
            for m in todo {
                let p = me.clone();
                if let Err(e) = models::download(m, &move |done, _| p.download_progress(m.id, done)).await {
                    error = Some(format!("{} didn't download: {e:#}", m.label));
                    break;
                }
            }
            *me.downloads.lock().unwrap() = Downloads { error: error.clone(), ..Downloads::default() };
            if error.is_none() {
                me.speech_settings_changed();
            }
            me.emit();
        });
        Ok(())
    }

    fn download_progress(&self, id: &'static str, done: u64) {
        let mut d = self.downloads.lock().unwrap();
        d.progress.insert(id, done);
        let due = d.last_emit.map_or(true, |t| t.elapsed() >= Duration::from_millis(250));
        if due {
            d.last_emit = Some(Instant::now());
            drop(d);
            self.emit();
        }
    }

    /// Deletes a downloaded model the current settings don't use.
    pub fn remove_model(&self, id: &str) -> Result<(), String> {
        let m = models::by_id(id).ok_or_else(|| format!("no model called {id}"))?;
        let cfg = self.engine.cfg().phone;
        if models::needed(&cfg).iter().any(|n| n.id == m.id) {
            return Err(format!("the {} is in use; pick another one first", m.label));
        }
        if self.downloads.lock().unwrap().active {
            return Err("wait for the download to finish".into());
        }
        models::remove(m).map_err(|e| format!("couldn't delete the {}: {e}", m.label))?;
        self.emit();
        Ok(())
    }

    /// After the speech settings change or models arrive: load what's now chosen, right away
    /// if a phone is connected, otherwise when the next call starts.
    pub fn speech_settings_changed(self: &Arc<Self>) {
        {
            let mut st = self.speech.lock().unwrap();
            if matches!(*st, SpeechState::Loading) {
                return; // loading picks the settings up when it's next asked
            }
            *st = SpeechState::Unloaded;
        }
        if !self.rt.lock().unwrap().conns.is_empty() {
            self.clone().load_speech();
        }
    }

    /// Opens a five-minute pairing window and returns its QR code.
    pub fn begin_pairing(&self) -> Result<PairingView, String> {
        let cfg = self.engine.cfg().phone;
        if !cfg.enabled {
            return Err("turn phone calls on first".into());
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
        if let Some(c) = self.rt.lock().unwrap().conns.remove(id) {
            c.kill.notify_one();
        }
        self.emit();
        Ok(existed)
    }
}

/// The name routee gives itself on a relay's admin page.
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

/// Answers an approval the user approved or denied on a call. Only once, never "always"; and a
/// yes is refused for a turn in a folder that isn't trusted (those turns shouldn't ask at all).
fn resolve_from_phone(engine: &Engine, info: &ApprovalInfo, allow: bool) -> Resolved {
    let Some(session_id) = engine.pending_session(&info.request_id) else {
        return Resolved::Gone;
    };
    if allow && !engine.session_trusted(&session_id) {
        return Resolved::Refused("That folder isn't trusted, so it can only be approved at the PC.");
    }
    if engine.answer_from_phone(&info.request_id, allow) {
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

/// How long a call waits on a turn before routee says it'll call back.
const LONG_TURN: Duration = Duration::from_secs(45);

/// routee's side of [`talk::Talk`].
struct EngineTalk<'a>(&'a Arc<Engine>);

impl talk::Talk for EngineTalk<'_> {
    fn sessions(&self) -> Vec<talk::SessionRef> {
        let mut list: Vec<_> = crate::store::list().into_iter().filter(|s| !s.chat).collect();
        list.sort_by(|a, b| b.updated.cmp(&a.updated));
        list.into_iter().map(|s| talk::SessionRef { id: s.id, title: s.title, cwd: s.cwd }).collect()
    }

    fn folders(&self) -> Vec<String> {
        let cfg = self.0.cfg();
        let mut out: Vec<String> = cfg.trusted_folders.clone();
        out.extend(self.sessions().into_iter().map(|s| s.cwd));
        out.extend(cfg.default_cwd.clone());
        let mut seen = HashSet::new();
        out.retain(|f| !f.trim().is_empty() && seen.insert(f.to_lowercase()));
        out
    }

    fn new_session(&mut self, cwd: &str) -> Result<talk::SessionRef, String> {
        let s = self.0.new_session(cwd.to_string()).map_err(|e| e.to_string())?;
        Ok(talk::SessionRef { id: s.id, title: s.title, cwd: s.cwd })
    }

    fn trusted(&self, cwd: &str) -> bool {
        self.0.is_trusted(cwd)
    }

    fn busy(&self, session_id: &str) -> bool {
        self.0.is_busy(session_id)
    }

    fn send(&mut self, session_id: &str, prompt: &str, mode: &str) -> Result<(), String> {
        if self.0.is_busy(session_id) {
            return Err("that session is already running".into());
        }
        let engine = self.0.clone();
        let (sid, prompt, mode) = (session_id.to_string(), prompt.to_string(), mode.to_string());
        // As the session view sends it: a failure that stops the turn starting is reported as
        // an error notice, which the call then says.
        spawn(async move {
            if let Err(er) = engine.clone().send(sid.clone(), prompt, mode, None).await {
                engine.emit(UiEvent::Entry { session_id: sid, entry: Entry::Notice { level: "err".into(), text: er.to_string() } });
            }
        });
        Ok(())
    }

    fn stop(&mut self, session_id: &str) {
        let engine = self.0.clone();
        let sid = session_id.to_string();
        spawn(async move { engine.stop(&sid).await });
    }
}

/// How the last turn of a session went: something to say, and the full reply for the screen.
fn turn_outcome(engine: &Engine, session_id: &str) -> (String, String) {
    let Ok(s) = engine.session(session_id) else {
        return ("The turn ended.".into(), String::new());
    };
    let start = s.entries.iter().rposition(|e| matches!(e, Entry::User { .. })).map_or(0, |i| i + 1);
    let mut reply = String::new();
    let mut error = None;
    let mut questions = None;
    for e in &s.entries[start..] {
        match e {
            Entry::Assistant { text, .. } => reply = text.clone(),
            Entry::Notice { level, text } if level == "err" => error = Some(text.clone()),
            Entry::Clarify { questions: q, .. } => questions = Some(q.clone()),
            _ => {}
        }
    }
    if let Some(q) = questions {
        let full = q.join("
");
        return (format!("Before it starts, routee asks: {} Answer, and I'll send it.", clip_words(&q.join(" "), 60)), full);
    }
    if let Some(e) = error {
        return (format!("That failed: {}", clip_words(&e, 30)), reply);
    }
    (talk::spoken_summary(&reply), reply)
}

/// The first `n` words, with "…" if there were more.
fn clip_words(text: &str, n: usize) -> String {
    let w: Vec<&str> = text.split_whitespace().collect();
    if w.len() <= n { w.join(" ") } else { format!("{}…", w[..n].join(" ")) }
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
        let text = approval_text("Write", &json!({"file_path": "/p/AGENTS.md"}));
        assert_eq!(text.flags, vec![Flag::ProtectedPath]);
        assert!(text.spoken.contains("Look at the screen"));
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
