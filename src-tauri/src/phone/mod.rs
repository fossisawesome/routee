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
//! - **The voice assistant.** The rest of the conversation, and the spoken summaries of replies,
//!   come from a model when one is set up ([`assistant`]); code keeps every gate.

pub mod assistant;
pub mod brain;
pub mod memory;
pub mod call;
pub mod idle;
pub mod models;
pub mod net;
pub mod remote;
pub mod ring;
pub mod speech;
pub mod talk;
pub mod voice;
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
use brain::Brain;
use call::{Call, Next, PhoneState, Resolved, Utterance};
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
    /// The text chat with the assistant: a call without audio ([`Lane::Text`]).
    chat: Option<Call>,
    /// When the chat was last used; an idle one is closed (and its warm Claude with it).
    chat_used: Instant,
}

/// Where a conversation runs: the voice call, or the app's text chat. Both use [`Call`]; the
/// text lane turns speech into [`Msg::ChatReply`] and counts it as heard at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lane {
    Voice,
    Text,
}

/// A text chat with nothing said for this long is closed.
const CHAT_IDLE: Duration = Duration::from_secs(10 * 60);
/// Longest chat message, in characters.
const CHAT_CHARS: usize = 4_000;

impl Conn {
    /// Where the finished uploads among `ids` are kept, by id.
    fn files_of(&self, ids: &[String]) -> HashMap<String, String> {
        ids.iter().filter_map(|id| self.uploads.path(id).map(|p| (id.clone(), p.to_string_lossy().into_owned()))).collect()
    }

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
    /// The last call (or the one in progress), for the desktop transcript.
    last_call: Mutex<Option<CallView>>,
    /// A push of the lists to subscribed apps is scheduled.
    lists_due: std::sync::atomic::AtomicBool,
    /// A push of new transcript entries to watching apps is scheduled.
    entries_due: std::sync::atomic::AtomicBool,
    /// Each running session's reply so far, until its entry arrives.
    live: Mutex<HashMap<String, String>>,
    live_due: std::sync::atomic::AtomicBool,
    /// Sessions whose running turn the app sent.
    from_phone: Mutex<HashSet<String>>,
    /// Approvals waiting that the app was told about: request → session.
    asked: Mutex<HashMap<String, String>>,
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

#[derive(Serialize, Clone)]
pub struct CallView {
    pub id: String,
    pub active: bool,
    pub lines: Vec<call::CallLine>,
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
    pub assistant: AssistantView,
    /// The current or last phone call transcript.
    pub call: Option<CallView>,
}

/// The voice assistant's model, for the phone tab.
#[derive(Serialize)]
pub struct AssistantView {
    /// The model the next call would use, or none for code only.
    pub active: Option<String>,
    /// What "auto" picks on this PC right now.
    pub auto: Option<String>,
    /// Models to choose from: (id, label).
    pub options: Vec<(String, String)>,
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
            ringer: Mutex::new(Ringer::default()),
            turns: Mutex::new(HashMap::new()),
            handshakes: Arc::new(Semaphore::new(MAX_HANDSHAKES)),
            speech: Mutex::new(SpeechState::Unloaded),
            downloads: Mutex::new(Downloads::default()),
            callbacks: Mutex::new(HashSet::new()),
            last_call: Mutex::new(None),
            lists_due: Default::default(),
            entries_due: Default::default(),
            live: Default::default(),
            live_due: Default::default(),
            from_phone: Default::default(),
            asked: Default::default(),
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
            let conn = Conn { gen, tx, mouth, speaking: HashSet::new(), kill: kill.clone(), unlocked: false, seen: HashSet::new(), call: None, app: 1, subscribed: false, watching: None, live_sent: String::new(), uploads: upload::Uploads::new(&upload_root()), chat: None, chat_used: Instant::now() };
            // The same phone reconnecting replaces its old link.
            if let Some(old) = rt.conns.insert(device_id.clone(), conn) {
                old.kill.notify_one();
            }
            gen
        };
        self.push_theme(Some(&device_id));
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
                        // A newer app's message this routee doesn't know is skipped; a phone
                        // sending malformed messages is dropped.
                        Err(_) if routee_phone_core::proto::is_unknown_kind(&b) => {}
                        Err(_) => break,
                    },
                    Ok(Frame::Audio { seq, opus }) => self.on_audio(&device_id, &mut ear, &heard_tx, seq, &opus),
                    Err(_) => break,
                },
                _ = kill.notified() => break,
            }
        }
        writer.abort();
        transcriber.abort();
        let ended_call = {
            let mut rt = self.rt.lock().unwrap();
            if rt.conns.get(&device_id).is_some_and(|c| c.gen == gen) {
                let had = rt.conns.get(&device_id).and_then(|c| c.call.as_ref().map(|k| k.id.clone()));
                if let Some(mut gone) = rt.conns.remove(&device_id) {
                    gone.uploads.clear();
                }
                had
            } else {
                None
            }
        };
        if let Some(id) = ended_call {
            self.end_call_view(Some(&id));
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
            Msg::Spoken { call_id, id } => {
                let mut ended = false;
                if let Some(c) = self.rt.lock().unwrap().conns.get_mut(device_id) {
                    c.speaking.remove(&id);
                    if let Some(call) = c.call.as_mut().filter(|k| k.id == call_id) {
                        if call.spoken(id, Instant::now()) {
                            // The goodbye has been said.
                            c.call = None;
                            c.post(Msg::Hangup { call_id: call_id.clone(), reason: "routee hung up".into() });
                            ended = true;
                        }
                    }
                }
                if ended {
                    self.end_call_view(Some(&call_id));
                    self.emit();
                }
            }
            Msg::Hangup { call_id, .. } => {
                let mut ended = false;
                if let Some(c) = self.rt.lock().unwrap().conns.get_mut(device_id) {
                    if c.call.as_ref().is_some_and(|k| k.id == call_id) {
                        c.call = None;
                        ended = true;
                    }
                }
                if ended {
                    self.end_call_view(Some(&call_id));
                    self.emit();
                }
            }
            Msg::Answer { call_id } => self.on_answer(device_id, &call_id),
            Msg::Dial { call_id } => self.on_dial(device_id, &call_id),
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
            Msg::Chat { req, text } => self.on_chat(device_id, req, text),
            // Reads every chat from disk: not on the message loop, which carries call audio.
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
            m @ (Msg::SendPrompt { .. } | Msg::StopTurn { .. } | Msg::NewSession { .. } | Msg::Rename { .. } | Msg::Delete { .. } | Msg::Decide { .. } | Msg::Mark { .. } | Msg::Unqueue { .. } | Msg::Side { .. }) => {
                self.on_request(device_id, m);
            }
            // routee → phone messages coming from a phone are ignored.
            _ => {}
        }
    }

    /// Runs `f` on this phone's uploads, which need it unlocked and not on a call. A refusal
    /// becomes the `Done` for `req`.
    fn with_upload(&self, device_id: &str, req: u64, f: impl FnOnce(&mut upload::Uploads) -> Result<Msg, String>) -> Msg {
        let no = |why: &str| Msg::Done { req, ok: false, message: why.into(), session_id: None };
        let mut rt = self.rt.lock().unwrap();
        let Some(c) = rt.conns.get_mut(device_id) else { return no("Not connected.") };
        if !c.unlocked {
            return no("Unlock your phone first.");
        }
        if c.call.is_some() {
            return no("Files wait until the call is over.");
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

    /// Runs `f` on this phone's call, then sends what it produced. None when there's no call.
    fn with_call<R>(&self, device_id: &str, f: impl FnOnce(&mut Call, &PhoneState, &mut Vec<Msg>) -> R) -> Option<R> {
        self.with_lane(device_id, Lane::Voice, f)
    }

    /// Runs `f` on the text chat, and sends what it said as chat replies. Each counts as heard
    /// at once (nothing plays), so an answer typed after a read-back is taken.
    fn with_chat<R>(&self, device_id: &str, f: impl FnOnce(&mut Call, &PhoneState, &mut Vec<Msg>) -> R) -> Option<R> {
        let mut out = vec![];
        let mut rt = self.rt.lock().unwrap();
        let c = rt.conns.get_mut(device_id)?;
        let unlocked = c.unlocked;
        let seen = c.seen.clone();
        let call = c.chat.as_mut()?;
        let r = f(call, &PhoneState { unlocked, seen: &seen }, &mut out);
        let (replies, said) = chat_replies(&out);
        let mut bye = false;
        for id in said {
            bye |= call.spoken(id, Instant::now());
        }
        c.chat_used = Instant::now();
        if bye {
            c.chat = None;
        }
        for text in replies {
            c.post(Msg::ChatReply { text });
        }
        Some(r)
    }

    fn with_lane<R>(&self, device_id: &str, lane: Lane, f: impl FnOnce(&mut Call, &PhoneState, &mut Vec<Msg>) -> R) -> Option<R> {
        if lane == Lane::Text {
            return self.with_chat(device_id, f);
        }
        let mut out = vec![];
        let mut new_lines: Vec<call::CallLine> = vec![];
        let call_id;
        let r = {
            let mut rt = self.rt.lock().unwrap();
            let c = rt.conns.get_mut(device_id)?;
            let call = c.call.as_mut()?;
            call_id = call.id.clone();
            let phone = PhoneState { unlocked: c.unlocked, seen: &c.seen };
            let r = f(call, &phone, &mut out);
            for m in &out {
                match m {
                    Msg::Speak { text, .. } => {
                        if let Some(line) = call.push_line("routee", text) {
                            new_lines.push(line);
                        }
                    }
                    Msg::Heard { text, .. } => {
                        if let Some(line) = call.push_line("you", text) {
                            new_lines.push(line);
                        }
                    }
                    _ => {}
                }
            }
            if !new_lines.is_empty() {
                *self.last_call.lock().unwrap() = Some(CallView {
                    id: call.id.clone(),
                    active: true,
                    lines: call.transcript.clone(),
                });
            }
            for m in out {
                c.post(m);
            }
            r
        };
        for line in new_lines {
            self.engine.emit(UiEvent::PhoneLine {
                call_id: call_id.clone(),
                speaker: line.speaker,
                text: line.text,
                n: line.n,
            });
        }
        Some(r)
    }

    fn end_call_view(&self, call_id: Option<&str>) {
        let mut last = self.last_call.lock().unwrap();
        if let Some(c) = last.as_mut() {
            if call_id.map_or(true, |id| c.id == id) {
                c.active = false;
            }
        }
    }

    /// Starts a call on this phone, ending any other call (another phone answered).
    fn begin_call(&self, device_id: &str, call_id: &str) {
        // Started before taking the lock: spawning the process can take a moment.
        let brain = self.start_brain();
        let replaced = {
            let mut rt = self.rt.lock().unwrap();
            let mut replaced = false;
            for (id, c) in rt.conns.iter_mut() {
                if id != device_id {
                    if let Some(old) = c.call.take() {
                        c.post(Msg::Hangup { call_id: old.id.clone(), reason: "answered on another phone".into() });
                        replaced = true;
                    }
                }
            }
            if let Some(c) = rt.conns.get_mut(device_id) {
                let mut call = Call::new(call_id);
                call.brain = brain;
                c.call = Some(call);
                c.speaking.clear();
            }
            replaced
        };
        if replaced {
            self.end_call_view(None);
        }
        *self.last_call.lock().unwrap() = Some(CallView { id: call_id.to_string(), active: true, lines: vec![] });
        self.emit();
    }

    /// What the user said on a call, transcribed. Approvals take it first, then plain commands;
    /// the rest goes to the voice assistant when there is one. The model is asked off the lock
    /// and off the transcriber, so a "yes" or a "stop" said meanwhile is never held up.
    pub fn on_utterance(self: &Arc<Self>, device_id: &str, u: Utterance) {
        self.converse(device_id, Lane::Voice, u)
    }

    /// A typed message for the assistant. The chat starts on the first one, with its own warm
    /// assistant, and goes through the same rules as a call: read-backs, the phone unlocked to
    /// send, approvals never here (they're in the app's list).
    fn on_chat(self: &Arc<Self>, device_id: &str, req: u64, text: String) {
        let text = text.trim().to_string();
        if text.is_empty() || text.chars().count() > CHAT_CHARS {
            self.send(device_id, Msg::Done { req, ok: false, message: "That message is empty or too long.".into(), session_id: None });
            return;
        }
        let fresh = self.rt.lock().unwrap().conns.get(device_id).is_some_and(|c| c.chat.is_none());
        if fresh {
            // Started outside the lock: spawning the process takes a moment.
            let brain = self.start_brain();
            if let Some(c) = self.rt.lock().unwrap().conns.get_mut(device_id) {
                if c.chat.is_none() {
                    let mut call = Call::new(&format!("chat-{}", uuid::Uuid::new_v4()));
                    call.brain = brain;
                    c.chat = Some(call);
                }
                c.chat_used = Instant::now();
            }
        }
        self.converse(device_id, Lane::Text, Utterance { text, confidence: 1.0, started: Instant::now() });
    }

    fn converse(self: &Arc<Self>, device_id: &str, lane: Lane, u: Utterance) {
        let engine = self.engine.clone();
        let model = assistant::conversation_model(&engine, &engine.cfg());
        let waiting = self.ringer.lock().unwrap().approvals().len();
        let asked = self
            .with_lane(device_id, lane, |call, phone, out| {
                if call.heard(&u, phone, &mut |info, allow| resolve_from_phone(&engine, info, allow), out) {
                    return None;
                }
                let has_assistant = model.is_some() || call.brain.as_ref().is_some_and(|b| b.alive());
                match call.begin(&u, phone, &mut EngineTalk(&engine), Instant::now(), out, has_assistant) {
                    Next::Done(_) => None,
                    Next::Ask { ticket, heard } => {
                        let ctx = call.context(phone, waiting, &EngineTalk(&engine));
                        // The warm assistant gets only what it hasn't heard yet.
                        let warm = call.brain.clone().filter(|b| b.alive()).map(|b| {
                            let (since, happened) = call.for_brain();
                            let input = b.turn_input(&ctx, &since, &happened, &heard);
                            (b, input)
                        });
                        Some((ticket, heard, call.id.clone(), ctx, warm))
                    }
                }
            })
            .flatten();
        let Some((ticket, heard, call_id, ctx, warm)) = asked else { return };
        let label = match (&warm, &model) {
            (Some(_), _) => "warm".to_string(),
            (None, Some(m)) => m.clone(),
            (None, None) => return,
        };
        let me = self.clone();
        let dev = device_id.to_string();
        spawn(async move {
            let ask: std::pin::Pin<Box<dyn std::future::Future<Output = Result<String, String>> + Send>> = match warm {
                Some((b, input)) => Box::pin(async move { b.ask(&input, brain::TIMEOUT).await }),
                None => {
                    let engine = me.engine.clone();
                    let input = assistant::conversation_input(&ctx, &heard);
                    let model = label.clone();
                    Box::pin(async move { engine.ask_once(&model, assistant::SYSTEM, &input, assistant::CONVERSATION_TIMEOUT).await.map_err(|e| e.to_string()) })
                }
            };
            tokio::pin!(ask);
            let answer = tokio::select! {
                a = &mut ask => a,
                _ = tokio::time::sleep(assistant::FILLER_AFTER) => {
                    me.with_lane(&dev, lane, |call, _, out| if call.id == call_id { call.still_thinking(ticket, out) });
                    ask.await
                }
            };
            let decision = answer.and_then(|text| assistant::parse(&text, &ctx, &heard));
            if let Err(e) = &decision {
                eprintln!("phone assistant ({label}): {e}; the code rules decide instead");
            }
            let engine = me.engine.clone();
            me.with_lane(&dev, lane, |call, phone, out| {
                if call.id == call_id {
                    // A warm assistant that died is replaced by one-off questions.
                    if call.brain.as_ref().is_some_and(|b| !b.alive()) {
                        call.brain = None;
                    }
                    call.decided(ticket, decision.ok(), phone, &mut EngineTalk(&engine), Instant::now(), out);
                }
            });
        });
    }

    /// Starts the warm assistant for a call, when the conversation runs on Claude. It may look
    /// at files in the folders of recent sessions that are trusted, and nowhere else.
    fn start_brain(&self) -> Option<Arc<Brain>> {
        let cfg = self.engine.cfg();
        let model = assistant::conversation_model(&self.engine, &cfg)?;
        if Engine::model_entry(&cfg, &model).provider != "claude" {
            return None;
        }
        let mut dirs: Vec<String> = vec![];
        for s in crate::store::list().into_iter().filter(|s| !s.chat) {
            if dirs.len() >= 8 {
                break;
            }
            if !dirs.contains(&s.cwd) && self.engine.is_trusted(&s.cwd) && std::path::Path::new(&s.cwd).is_dir() {
                dirs.push(s.cwd);
            }
        }
        let system = brain::system(&dirs, &memory::load().prompt_section());
        match Brain::start(&self.engine, &model, &system, &dirs) {
            Ok(b) => Some(Arc::new(b)),
            Err(e) => {
                eprintln!("phone assistant: couldn't start a warm {model}: {e}; asking one question at a time instead");
                None
            }
        }
    }

    /// The warm assistant greets a caller who dialled in. If it's slow or says something
    /// other than a greeting, code greets instead.
    fn greet(self: &Arc<Self>, device_id: &str, fallback: String) {
        let waiting = self.ringer.lock().unwrap().approvals().len();
        let engine = self.engine.clone();
        let Some((b, input, ctx, call_id)) = self
            .with_call(device_id, |call, phone, _| {
                let b = call.brain.clone().filter(|b| b.alive())?;
                let ctx = call.context(phone, waiting, &EngineTalk(&engine));
                let (since, happened) = call.for_brain();
                let input = b.greet_input(&ctx, &since, &happened);
                Some((b, input, ctx, call.id.clone()))
            })
            .flatten()
        else {
            self.with_call(device_id, |call, _, out| call.say(fallback, out));
            return;
        };
        let me = self.clone();
        let dev = device_id.to_string();
        spawn(async move {
            let answer = b.ask(&input, brain::GREETING_TIMEOUT).await;
            let said = match answer.and_then(|text| assistant::parse(&text, &ctx, "")) {
                Ok(assistant::Decision { intent: talk::Intent::Say(text), .. }) => text,
                other => {
                    if let Err(e) = other {
                        eprintln!("phone assistant greeting: {e}; code greets instead");
                    }
                    fallback
                }
            };
            me.with_call(&dev, |call, _, out| {
                // Once they've started talking, a late greeting would only get in the way.
                if call.id == call_id && !call.heard_anything() {
                    call.say(said, out);
                }
            });
        });
    }

    fn on_answer(self: &Arc<Self>, device_id: &str, call_id: &str) {
        let items = self.ringer.lock().unwrap().answered();
        self.broadcast(Msg::Hangup { call_id: call_id.into(), reason: "answered on another phone".into() }, Some(device_id));
        self.begin_call(device_id, call_id);
        let problem = self.speech_problem();
        let has_approvals = items.iter().any(|(_, info)| info.is_some());
        // How each finished, failed or clarify turn went, and the session to talk about next.
        let outcomes: Vec<TurnReply> = items
            .iter()
            .filter(|(_, info)| info.is_none())
            .map(|(item, _)| turn_reply(&self.engine, &item.session_id))
            .collect();
        let focus = items.iter().rev().find(|(_, info)| info.is_none()).and_then(|(item, _)| self.engine.session(&item.session_id).ok());
        self.with_call(device_id, |call, _, out| {
            call.say(summary(&items), out);
            if let Some(p) = &problem {
                call.say(format!("{p} Until then, answer at the PC."), out);
            }
            let mut said = outcomes.iter();
            for (item, info) in &items {
                match info {
                    Some(info) => call.add_approval(info.clone(), out),
                    None => {
                        let r = said.next().cloned().unwrap_or_default();
                        call.show(ShowKind::Reply, &format!("{} · {}", item.title, reason_text(item.reason)), &r.full, out);
                        // With approvals to ask, the turns before the first one are said now in
                        // code's words, as they always were; a model's summary would land
                        // in the middle of the approval.
                        if has_approvals && !r.spoken.is_empty() && !call.is_asking() {
                            call.say(format!("{}: {}", item.title, r.spoken), out);
                        }
                    }
                }
            }
            if let Some(s) = focus {
                call.focus(talk::SessionRef { id: s.id, title: s.title, cwd: s.cwd });
            }
        });
        self.emit();
        // Otherwise the spoken summaries follow, written by a model from each turn's own
        // provider when there is one.
        if has_approvals {
            return;
        }
        let titles: Vec<String> = items.iter().filter(|(_, info)| info.is_none()).map(|(item, _)| item.title.clone()).collect();
        let me = self.clone();
        let (dev, call_id) = (device_id.to_string(), call_id.to_string());
        spawn(async move {
            for (title, reply) in titles.into_iter().zip(outcomes) {
                let spoken = speak_reply(&me.engine, &reply).await;
                if spoken.is_empty() {
                    continue;
                }
                let gone = me
                    .with_call(&dev, |call, _, out| {
                        if call.id != call_id {
                            return true;
                        }
                        if !call.is_asking() {
                            call.say(format!("{title}: {spoken}"), out);
                        }
                        false
                    })
                    .unwrap_or(true);
                if gone {
                    break;
                }
            }
        });
    }

    /// Says how a turn went on the calls and chats that are waiting for it. For a turn that ran
    /// on Claude, each call or chat that has a warm assistant gets the reply through it: one
    /// Claude process per call, already running, so there's no start-up to wait for, and it
    /// remembers what it said. Everything else (another provider's turn, a call with no warm
    /// assistant) goes the old way, through a separate one-off question, so a reply never
    /// reaches a provider its turn didn't already use.
    async fn say_reply(self: &Arc<Self>, session_id: &str, reply: &TurnReply, following: Vec<(String, Lane)>) {
        let claude_turn = reply.model.as_deref().is_some_and(|m| Engine::model_entry(&self.engine.cfg(), m).provider == "claude");
        let mut cold: Vec<(String, Lane)> = vec![];
        let mut warm = vec![];
        for (id, lane) in following {
            let brain = if claude_turn { self.with_lane(&id, lane, |call, _, _| call.brain.clone().filter(|b| b.alive())).flatten() } else { None };
            match brain {
                Some(b) => warm.push((id, lane, b)),
                None => cold.push((id, lane)),
            }
        }
        let mut tasks = vec![];
        for (id, lane, brain) in warm {
            let (me, sid, reply) = (self.clone(), session_id.to_string(), reply.clone());
            tasks.push(spawn(async move { me.say_via_brain(&id, lane, &sid, &reply, &brain).await }));
        }
        if !cold.is_empty() {
            self.say_reply_cold(session_id, reply, cold).await;
        }
        for t in tasks {
            let _ = t.await;
        }
    }

    /// One call's or chat's summary of a reply, written by that call's own warm assistant. On a
    /// call it's spoken a sentence at a time as it is written (at most three sentences, about
    /// 300 characters, and dropped if the caller talks over it); a chat gets it whole. An answer
    /// that comes back as JSON (not the plain speech asked for), or no answer in time, becomes
    /// code's summary instead.
    async fn say_via_brain(self: &Arc<Self>, device_id: &str, lane: Lane, session_id: &str, reply: &TurnReply, brain: &Arc<Brain>) {
        let input = brain.summary_input(&self.session_title(session_id), &reply.full);
        let mut said: Vec<String> = vec![];
        let asked = if lane == Lane::Voice {
            let since = self.with_lane(device_id, lane, |c, _, _| c.heard_count()).unwrap_or(0);
            let mut active = true;
            let mut chars = 0usize;
            let (me, dev, sid) = (self.clone(), device_id.to_string(), session_id.to_string());
            let mut on_sentence = |s: String| -> bool {
                // Plain speech was asked for. JSON means it answered as it does for a turn.
                if said.is_empty() && s.trim_start().starts_with('{') {
                    return false;
                }
                let Some(text) = assistant::speakable(&s) else { return true };
                if said.len() >= 3 || chars > 300 {
                    return false;
                }
                chars += text.len();
                said.push(text.clone());
                active = active && me.with_lane(&dev, lane, |c, _, out| c.reply_part(&sid, since, &text, true, out)).unwrap_or(false);
                active
            };
            brain.ask_stream(&input, assistant::REPLY_TIMEOUT, &mut on_sentence).await
        } else {
            brain.ask(&input, assistant::REPLY_TIMEOUT).await
        };
        if let Err(e) = &asked {
            eprintln!("phone reply summary (warm): {e}{}", if said.is_empty() { "; code made it instead" } else { "" });
        }
        let whole = match (&asked, lane) {
            (Ok(text), Lane::Text) if !text.trim_start().starts_with('{') => assistant::speakable(text),
            _ => None,
        };
        self.with_lane(device_id, lane, |call, _, out| match lane {
            Lane::Voice if !said.is_empty() => call.reply_end(session_id),
            Lane::Text if whole.is_some() => call.reply_ready(session_id, whole.as_deref().unwrap_or_default(), out),
            _ => call.reply_ready(session_id, &reply.spoken, out),
        });
    }

    /// The old way of saying how a turn went. On a call, the
    /// summary is spoken a sentence at a time as the model writes it, so the first sentence is
    /// heard about as soon as it exists instead of after the whole summary. It's the same text
    /// that would have been spoken at once, with the same limits (three sentences, about 300
    /// characters). If the caller talks over it, the rest is dropped. A chat gets the whole
    /// summary in one message, and so does everything when no model writes the summary.
    async fn say_reply_cold(self: &Arc<Self>, session_id: &str, reply: &TurnReply, following: Vec<(String, Lane)>) {
        let model = reply.model.as_deref().and_then(|m| assistant::reply_model(&self.engine, &self.engine.cfg(), m));
        let voice: Vec<String> = following.iter().filter(|(_, l)| *l == Lane::Voice).map(|(d, _)| d.clone()).collect();
        let has_text = following.iter().any(|(_, l)| *l == Lane::Text);
        let mut said: Vec<String> = vec![];
        if let (Some(model), false) = (model.clone(), voice.is_empty()) {
            let since: Vec<u64> = voice.iter().map(|d| self.with_lane(d, Lane::Voice, |c, _, _| c.heard_count()).unwrap_or(0)).collect();
            let mut active = vec![true; voice.len()];
            let mut chars = 0usize;
            let me = self.clone();
            let sid = session_id.to_string();
            let mut on_sentence = |s: String| -> bool {
                let Some(text) = assistant::speakable(&s) else { return true };
                if said.len() >= 3 || chars > 300 {
                    return false;
                }
                chars += text.len();
                said.push(text.clone());
                for (i, d) in voice.iter().enumerate() {
                    if active[i] {
                        active[i] = me.with_lane(d, Lane::Voice, |c, _, out| c.reply_part(&sid, since[i], &text, false, out)).unwrap_or(false);
                    }
                }
                // Carry on while someone is still listening, or a chat needs the whole text.
                has_text || active.iter().any(|a| *a)
            };
            let asked = self.engine.ask_stream(&model, assistant::REPLY_SYSTEM, &assistant::reply_input(&reply.full), assistant::REPLY_TIMEOUT, &mut on_sentence).await;
            if let Err(e) = asked {
                eprintln!("phone reply summary ({model}): {e}{}", if said.is_empty() { "; code made it instead" } else { "" });
            }
        } else if model.is_some() {
            // Only chats: they get one message, like before.
            let spoken = speak_reply(&self.engine, reply).await;
            for (id, lane) in &following {
                self.with_lane(id, *lane, |call, _, out| call.reply_ready(session_id, &spoken, out));
            }
            return;
        }
        // Nothing was streamed (no model, or it failed before a sentence): code's summary.
        let fallback = if said.is_empty() { Some(reply.spoken.clone()) } else { None };
        let whole = if said.is_empty() { reply.spoken.clone() } else { said.join(" ") };
        for (id, lane) in following {
            self.with_lane(&id, lane, |call, _, out| match (lane, &fallback) {
                (Lane::Voice, None) => call.reply_end(session_id),
                (Lane::Voice, Some(f)) => call.reply_ready(session_id, f, out),
                (Lane::Text, _) => call.reply_ready(session_id, &whole, out),
            });
        }
    }

    fn on_dial(self: &Arc<Self>, device_id: &str, call_id: &str) {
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
        let has_approvals = !approvals.is_empty();
        let problem = self.speech_problem();
        self.begin_call(device_id, call_id);
        // With approvals waiting, code asks them first, as always. Otherwise the assistant
        // greets (when there is a warm one), with code's line if it can't.
        let warm = !has_approvals && problem.is_none() && self.with_call(device_id, |call, _, _| call.brain.is_some()).unwrap_or(false);
        self.with_call(device_id, |call, _, out| {
            if !warm {
                if !has_approvals {
                    text.push_str(" What can I do?");
                }
                call.say(text.clone(), out);
            }
            if let Some(p) = &problem {
                call.say(format!("{p} Until then, answer at the PC."), out);
            }
            call.show(ShowKind::Sessions, "recent chats", &sessions.join("\n"), out);
            for (_, info) in approvals {
                call.add_approval(info, out);
            }
        });
        if warm {
            self.greet(device_id, "routee here. What can I do?".into());
        }
    }

    /// Watches the engine's events for things worth ringing about.
    fn on_event(self: &Arc<Self>, ev: UiEvent) {
        if !self.engine.cfg().phone.enabled {
            return;
        }
        match &ev {
            UiEvent::Sessions | UiEvent::Trust | UiEvent::PermissionResolved { .. } => self.push_lists_soon(),
            UiEvent::Queue { session_id, .. } => self.push_queue(session_id),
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
                let info = ApprovalInfo { request_id: request_id.clone(), tool_name, input };
                self.ringer.lock().unwrap().add(request_id.clone(), ring_item(RingReason::Approval, &session_id, &title), Some(info.clone()), now);
                self.asked.lock().unwrap().insert(request_id, session_id.clone());
                let from_phone = self.from_phone.lock().unwrap().contains(&session_id);
                self.notify(RingReason::Approval, &session_id, from_phone);
                // Asked straight away on a call already in progress.
                for id in self.calls() {
                    self.with_call(&id, |call, _, out| call.add_approval(info.clone(), out));
                }
                self.push_lists_soon();
            }
            UiEvent::PermissionResolved { request_id } => {
                self.ringer.lock().unwrap().remove(&request_id);
                let answered = {
                    let mut asked = self.asked.lock().unwrap();
                    asked.remove(&request_id).filter(|s| !asked.values().any(|other| other == s))
                };
                if let Some(session_id) = answered {
                    self.clear_notice(&session_id);
                }
                self.broadcast(Msg::ApprovalResolved { request_id: request_id.clone() }, None);
                for id in self.calls() {
                    self.with_call(&id, |call, _, out| call.resolved_elsewhere(&request_id, out));
                }
            }
            UiEvent::Busy { session_id, busy: true } => {
                self.turns.lock().unwrap().insert(session_id.clone(), TurnFlags::default());
                self.ringer.lock().unwrap().session_restarted(&session_id);
                self.clear_notice(&session_id);
            }
            UiEvent::Busy { session_id, busy: false } => {
                self.live.lock().unwrap().remove(&session_id);
                self.push_live_soon();
                let flags = self.turns.lock().unwrap().remove(&session_id).unwrap_or_default();
                let from_phone = self.from_phone.lock().unwrap().remove(&session_id);
                // Hidden chats (the assistant's, side chats) and deleted ones never ring.
                let hidden = self.engine.session(&session_id).map(|s| s.chat || s.side_of.is_some()).unwrap_or(true);
                // A call or chat that sent this turn hears how it went, instead of a ring.
                let following = self.following(&session_id);
                if !following.is_empty() {
                    let reply = turn_reply(&self.engine, &session_id);
                    for (id, lane) in &following {
                        self.with_lane(id, *lane, |call, _, out| call.turn_ended(&session_id, &reply.full, out));
                    }
                    self.callbacks.lock().unwrap().remove(&session_id);
                    let me = self.clone();
                    spawn(async move { me.say_reply(&session_id, &reply, following).await });
                    return;
                }
                let promised = self.callbacks.lock().unwrap().remove(&session_id);
                if hidden || (flags.clarify && !promised) {
                    return;
                }
                let reason = if flags.clarify {
                    RingReason::Clarify
                } else if flags.failed {
                    RingReason::TurnFailed
                } else {
                    RingReason::TurnFinished
                };
                self.notify(reason, &session_id, from_phone);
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
                    let corrected = self.ringer.lock().unwrap().mark_failed(&session_id, now, Duration::from_secs(10));
                    if corrected {
                        self.notify(RingReason::TurnFailed, &session_id, false);
                    }
                    // A prompt from a call that never started (busy, refused…): say why.
                    for (id, lane) in self.following(&session_id) {
                        self.with_lane(&id, lane, |call, _, out| call.turn_done(&session_id, &format!("That failed: {}", clip_words(&text, 30)), "", out));
                    }
                }
            }
            UiEvent::Entry { session_id, entry: Entry::Clarify { .. } } => {
                self.turns.lock().unwrap().entry(session_id.clone()).or_default().clarify = true;
                let from_phone = self.from_phone.lock().unwrap().contains(&session_id);
                self.notify(RingReason::Clarify, &session_id, from_phone);
                let title = self.session_title(&session_id);
                self.ringer.lock().unwrap().add(format!("clarify:{session_id}"), ring_item(RingReason::Clarify, &session_id, &title), None, now);
            }
            _ => {}
        }
    }

    /// A notification for the app, when it's worth one ([`remote::should_notify`]). Not for the
    /// assistant's hidden chats, nor to a phone on a call, which hears it.
    fn notify(&self, reason: RingReason, session_id: &str, from_phone: bool) {
        let idle = if idle::locked() { Some(Duration::MAX) } else { idle::idle() };
        if !remote::should_notify(from_phone, idle) {
            return;
        }
        let Ok(s) = self.engine.session(session_id) else { return };
        if s.chat {
            return;
        }
        let m = Msg::Notify { reason, session_id: s.id, title: crate::store::clip(&s.title, 120) };
        for c in self.rt.lock().unwrap().conns.values_mut() {
            if c.app >= 2 && c.call.is_none() {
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

    /// Sends the desktop theme to one connected phone, or to all of them (subscribed or not:
    /// the call screen uses it too).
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
        let commands = Engine::claude_commands().into_iter().filter(|c| c.starts_with('/')).collect();
        let catalog = Msg::Catalog { models: remote::Desk::models(&desk), commands, pc: remote::PC_LEVEL };
        for (id, c) in self.rt.lock().unwrap().conns.iter_mut() {
            if c.subscribed && only.is_none_or(|o| o == id) {
                if c.app >= 2 {
                    c.post(catalog.clone());
                }
                c.post(Msg::Sessions { items: remote::list_for_app(all.clone(), c.app), folders: folders.clone() });
                c.post(pending.clone());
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

    /// The calls and chats waiting on a turn of `session_id`.
    fn following(&self, session_id: &str) -> Vec<(String, Lane)> {
        let rt = self.rt.lock().unwrap();
        let mut out = vec![];
        for (id, c) in rt.conns.iter() {
            if c.call.as_ref().is_some_and(|k| k.waiting_on(session_id)) {
                out.push((id.clone(), Lane::Voice));
            }
            if c.chat.as_ref().is_some_and(|k| k.waiting_on(session_id)) {
                out.push((id.clone(), Lane::Text));
            }
        }
        out
    }

    /// Phones with a call in progress.
    fn calls(&self) -> Vec<String> {
        self.rt.lock().unwrap().conns.iter().filter(|(_, c)| c.call.is_some()).map(|(id, _)| id.clone()).collect()
    }

    fn session_title(&self, session_id: &str) -> String {
        self.engine.session(session_id).map(|s| s.title).unwrap_or_else(|_| "a chat".into())
    }

    fn tick(&self) {
        let cfg = self.engine.cfg().phone;
        if !cfg.enabled || self.rt.lock().unwrap().conns.is_empty() {
            return; // no phone to ring: don't use up the items' rings
        }
        // An idle chat closes, and its warm Claude with it.
        for c in self.rt.lock().unwrap().conns.values_mut() {
            if c.chat.is_some() && c.chat_used.elapsed() > CHAT_IDLE {
                c.chat = None;
            }
        }
        // A locked screen is away at once: raise the idle time to the away limit, so the ringer's
        // own rules (unanswered timer, "seen" input) carry on unchanged.
        let away_idle = Policy::from_config(&cfg).away_idle;
        let idle = if idle::locked() { Some(idle::idle().map_or(away_idle, |d| d.max(away_idle))) } else { idle::idle() };
        let minute = {
            let t = jiff::Zoned::now();
            t.hour() as u32 * 60 + t.minute() as u32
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
            assistant: self.assistant_view(),
            call: self.last_call.lock().unwrap().clone(),
        }
    }

    fn assistant_view(&self) -> AssistantView {
        let cfg = self.engine.cfg();
        AssistantView {
            active: assistant::conversation_model(&self.engine, &cfg),
            auto: assistant::auto_model(&self.engine, &cfg),
            options: cfg
                .router
                .catalog
                .iter()
                .filter(|m| m.enabled && !m.unlisted)
                .map(|m| (m.id.clone(), format!("{} · {}{}", m.alias, m.provider, if m.free { " · free" } else { "" })))
                .collect(),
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
            auto_stt: models::stt_name(models::auto_stt()).into(),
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
        if let Some(mut c) = self.rt.lock().unwrap().conns.remove(id) {
            c.uploads.clear();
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

/// What the text chat shows for what a [`Call`] produced, and the `Speak` ids it counts as
/// heard. Speech becomes a reply. A prompt or job read back is shown whole when the read-back
/// line doesn't carry it ("…on your screen. Go?"); a turn's reply and session lists are shown
/// clipped. Approvals and the rest stay out.
fn chat_replies(out: &[Msg]) -> (Vec<String>, Vec<u64>) {
    let (mut replies, mut said) = (vec![], vec![]);
    for m in out {
        match m {
            Msg::Speak { id, text, .. } => {
                said.push(*id);
                replies.push(text.clone());
            }
            Msg::Show { kind: ShowKind::Notice, body, .. } if body.chars().count() > 280 => replies.push(body.clone()),
            Msg::Show { kind: ShowKind::Reply | ShowKind::Sessions, title, body, .. } if !body.trim().is_empty() => {
                replies.push(format!("{title}:\n{}", crate::store::clip(body, CHAT_CHARS)));
            }
            _ => {}
        }
    }
    (replies, said)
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
                folder: talk::folder_of(&s.cwd),
                job: Engine::is_assistant_dir(&s.cwd),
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
        talk::Talk::folders(&EngineTalk(self.engine))
    }

    fn pending(&self) -> Vec<routee_phone_core::proto::PendingItem> {
        self.phone
            .ringer
            .lock()
            .unwrap()
            .approvals()
            .into_iter()
            .filter_map(|(ring, info)| {
                // Still waiting in the engine (the ringer may lag a moment).
                let session_id = self.engine.pending_session(&info.request_id)?;
                let text = approval_text(&info.tool_name, &info.input);
                Some(routee_phone_core::proto::PendingItem {
                    request_id: info.request_id,
                    session_title: self.engine.session(&session_id).map(|s| s.title).unwrap_or(ring.title),
                    session_id,
                    tool_name: info.tool_name,
                    summary: text.spoken.clone(),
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
        // The mode is already the engine's; EngineTalk maps only "default".
        let opts = crate::engine::SendOpts { pin: model.map(String::from), effort, attachments: files.to_vec() };
        EngineTalk(self.engine).start_turn(session_id, text, mode, opts)
    }

    fn stop(&mut self, session_id: &str) {
        talk::Talk::stop(&mut EngineTalk(self.engine), session_id)
    }

    fn rename(&mut self, session_id: &str, title: &str) -> Result<(), String> {
        self.engine.rename_session(session_id, title).map_err(|e| e.to_string())
    }

    fn delete(&mut self, session_id: &str) -> Result<(), String> {
        self.engine.delete_session(session_id).map_err(|e| e.to_string())
    }

    fn queue(&mut self, session_id: &str, text: &str, mode: &str, model: Option<&str>, effort: Option<crate::router::Effort>) -> Result<(), String> {
        let opts = crate::engine::SendOpts { pin: model.map(String::from), effort, ..Default::default() };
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

    fn decide(&mut self, request_id: &str, allow: bool) -> Resolved {
        let info = ApprovalInfo { request_id: request_id.into(), tool_name: String::new(), input: serde_json::Value::Null };
        resolve_from_phone(self.engine, &info, allow)
    }
}

/// How long a call waits on a turn before routee says it'll call back.
const LONG_TURN: Duration = Duration::from_secs(45);

/// routee's side of [`talk::Talk`].
struct EngineTalk<'a>(&'a Arc<Engine>);

impl EngineTalk<'_> {
    fn start_turn(&self, session_id: &str, prompt: &str, mode: &str, opts: crate::engine::SendOpts) -> Result<(), String> {
        if self.0.is_busy(session_id) {
            return Err("that chat is already running".into());
        }
        let engine = self.0.clone();
        let files = opts.attachments.clone();
        let (sid, prompt, mode) = (session_id.to_string(), prompt.to_string(), mode.to_string());
        // As the session view sends it: a failure that stops the turn starting is reported as
        // an error notice, which the call then says.
        spawn(async move {
            if let Err(er) = engine.clone().send(sid.clone(), prompt, talk::engine_mode(&mode).to_string(), opts).await {
                engine.emit(UiEvent::Entry { session_id: sid, entry: Entry::Notice { level: "err".into(), text: er.to_string() } });
            }
            // Uploaded files are for this turn only.
            for f in files {
                let _ = std::fs::remove_file(f);
            }
        });
        Ok(())
    }
}

impl talk::Talk for EngineTalk<'_> {
    fn sessions(&self) -> Vec<talk::SessionRef> {
        let mut list: Vec<_> = crate::store::list().into_iter().filter(|s| !s.chat && !s.archived).collect();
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
        self.start_turn(session_id, prompt, mode, crate::engine::SendOpts::default())
    }

    fn stop(&mut self, session_id: &str) {
        let engine = self.0.clone();
        let sid = session_id.to_string();
        spawn(async move { engine.stop(&sid).await });
    }

    fn last_reply(&self, session_id: &str) -> Option<String> {
        let s = self.0.session(session_id).ok()?;
        let text = s.entries.iter().rev().find_map(|e| if let Entry::Assistant { text, .. } = e { Some(text.as_str()) } else { None })?;
        // Prose only: code blocks never leave for the assistant's provider.
        Some(talk::spoken_summary(text))
    }

    fn remember(&mut self, words: &str) {
        memory::add_note(words);
    }

    fn workspace(&mut self) -> Result<talk::SessionRef, String> {
        let s = self.0.assistant_session().map_err(|e| e.to_string())?;
        Ok(talk::SessionRef { id: s.id, title: s.title, cwd: s.cwd })
    }
}

/// How the last turn of a session went: what code would say, the full reply for the screen,
/// and, for a plain reply, what a model may summarise it from.
#[derive(Debug, Clone, Default)]
struct TurnReply {
    spoken: String,
    full: String,
    /// The model that wrote the reply, when the summary may come from a model.
    model: Option<String>,
}

fn turn_reply(engine: &Engine, session_id: &str) -> TurnReply {
    let Ok(s) = engine.session(session_id) else {
        return TurnReply { spoken: "The turn ended.".into(), ..Default::default() };
    };
    let start = s.entries.iter().rposition(|e| matches!(e, Entry::User { .. })).map_or(0, |i| i + 1);
    let mut reply = String::new();
    let mut model = String::new();
    let mut error = None;
    let mut questions = None;
    for e in &s.entries[start..] {
        match e {
            Entry::Assistant { text, provider } => {
                reply = text.clone();
                model = provider.clone();
            }
            Entry::Notice { level, text } if level == "err" => error = Some(text.clone()),
            Entry::Clarify { questions: q, .. } => questions = Some(q.clone()),
            _ => {}
        }
    }
    if let Some(q) = questions {
        let full = q.join("\n");
        return TurnReply { spoken: format!("Before it starts, routee asks: {} Answer, and I'll send it.", clip_words(&q.join(" "), 60)), full, model: None };
    }
    if let Some(e) = error {
        return TurnReply { spoken: format!("That failed: {}", clip_words(&e, 30)), full: reply, model: None };
    }
    let has_words = !reply.trim().is_empty();
    TurnReply { spoken: talk::spoken_summary(&reply), full: reply, model: has_words.then_some(model) }
}

/// What to say about a turn: a model's summary from the turn's own provider, or code's when
/// there's no such model or it fails.
async fn speak_reply(engine: &Engine, r: &TurnReply) -> String {
    let Some(turn_model) = &r.model else { return r.spoken.clone() };
    let Some(model) = assistant::reply_model(engine, &engine.cfg(), turn_model) else { return r.spoken.clone() };
    match engine.ask_once(&model, assistant::REPLY_SYSTEM, &assistant::reply_input(&r.full), assistant::REPLY_TIMEOUT).await {
        Ok(text) => assistant::speakable(&text).unwrap_or_else(|| r.spoken.clone()),
        Err(e) => {
            eprintln!("phone reply summary ({model}): {e}; code made it instead");
            r.spoken.clone()
        }
    }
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

    #[test]
    fn the_chat_shows_a_long_read_back_whole_and_leaves_approvals_out() {
        let job = "x".repeat(300);
        let mut call = Call::new("chat");
        let mut out = vec![];
        call.show(ShowKind::Notice, "run this job?", &job, &mut out);
        call.say("A job for my workspace, as on your screen. Go?", &mut out);
        out.push(Msg::Approval { call_id: "chat".into(), request_id: "r".into(), tool_name: "Bash".into(), spoken: "s".into(), detail: "d".into(), flags: vec![] });
        let (replies, said) = chat_replies(&out);
        assert_eq!(replies, [job.clone(), "A job for my workspace, as on your screen. Go?".to_string()]);
        assert_eq!(said, [1]);
        // A short one is in the read-back line already.
        let mut out = vec![];
        call.show(ShowKind::Notice, "send this?", "run the tests", &mut out);
        assert!(chat_replies(&out).0.is_empty());
    }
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
