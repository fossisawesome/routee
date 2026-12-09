//! routee's phone core for the Android app, through UniFFI (docs/phone.md, "App stack").
//!
//! The Kotlin side stays thin: it scans the QR code, keeps the secrets in Keystore-backed
//! storage, runs the call screen and moves audio between the microphone, the speaker and this
//! library. Everything that matters for security or the protocol happens here, in the same code
//! routee itself uses:
//!
//! - [`pair`] and [`Link::connect`]: the post-quantum TLS link, the pinned fingerprint and the
//!   channel-bound proof of the pairing secret.
//! - [`Link`]: frames, Opus in both directions (20 ms frames, sequence numbers), answering
//!   routee's pings and pinging it, and trying each of routee's addresses in turn, or going
//!   through routee's relay when it uses one (docs/relay.md).
//! - [`Message`]: the call protocol as a typed enum, converted to and from the core's
//!   `proto::Msg` by exhaustive matches, so a protocol change breaks this build rather than
//!   drifting.
//! - [`visible_text`]: an approval's exact input with invisible and bidi characters written out,
//!   since a text view would hide or reorder them.

use routee_phone_core::approval::{is_hidden_or_bidi, Flag};
use routee_phone_core::audio::{Decoder, Encoder};
use routee_phone_core::client::{self, Pairing};
use routee_phone_core::frame::{read_frame, write_frame, Frame};
use routee_phone_core::relay::{self, BoxIo};
use routee_phone_core::proto::{self, Msg, RingItem, RingReason, ShowKind};
use routee_phone_core::{Identity, PairingOffer, Secret};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::runtime::Runtime;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

uniffi::setup_scaffolding!();

/// How long to try one of routee's addresses before the next.
const DIAL_TIMEOUT: Duration = Duration::from_secs(5);
/// The link pings routee this often...
const PING_EVERY: Duration = Duration::from_secs(20);
/// ...and treats it as gone after this long without hearing anything.
const SILENT_FOR: Duration = Duration::from_secs(60);

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum PhoneError {
    /// routee refused: unknown or revoked phone, used or expired pairing code.
    #[error("routee refused this phone")]
    Denied,
    /// None of routee's addresses answered (routee closed, PC asleep, not on the network), or
    /// the relay is down or routee isn't connected to it.
    #[error("routee is offline: {0}")]
    Offline(String),
    #[error("{0}")]
    Failed(String),
}

impl From<routee_phone_core::Error> for PhoneError {
    fn from(e: routee_phone_core::Error) -> Self {
        match e {
            routee_phone_core::Error::Denied => PhoneError::Denied,
            routee_phone_core::Error::RelayOffline(why) => PhoneError::Offline(why),
            other => PhoneError::Failed(other.to_string()),
        }
    }
}

fn rt() -> &'static Runtime {
    static RT: OnceLock<Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("routee-link")
            .enable_all()
            .build()
            .expect("tokio runtime")
    })
}

/// The phone's long-term key and certificate. Kept in Keystore-backed storage by the app.
#[derive(Debug, Clone, uniffi::Record)]
pub struct PhoneIdentity {
    pub cert_der: Vec<u8>,
    pub key_pkcs8: Vec<u8>,
}

/// What a pairing code says, to show before pairing.
#[derive(Debug, Clone, uniffi::Record)]
pub struct OfferInfo {
    pub addrs: Vec<String>,
    pub port: u16,
    /// The relay to go through (`wss://host`); then `addrs` is empty.
    pub relay: Option<String>,
    /// routee's certificate fingerprint (hex SHA-256), to compare with the one routee shows.
    pub fingerprint: String,
    /// Unix seconds.
    pub expires: u64,
}

/// What the phone keeps after pairing. `secret` belongs in Keystore-backed storage.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Credentials {
    pub device_id: String,
    pub server_fingerprint: String,
    pub secret: Vec<u8>,
    pub addrs: Vec<String>,
    pub port: u16,
    /// routee's relay, when it uses one: the phone always goes through it then.
    pub relay: Option<String>,
}

#[uniffi::export]
pub fn new_identity(device_name: String) -> Result<PhoneIdentity, PhoneError> {
    let id = Identity::generate(&device_name)?;
    Ok(PhoneIdentity { cert_der: id.cert_der().to_vec(), key_pkcs8: id.key_pkcs8().to_vec() })
}

#[uniffi::export]
pub fn read_offer(qr_text: String) -> Result<OfferInfo, PhoneError> {
    let o = PairingOffer::from_qr(&qr_text)?;
    Ok(OfferInfo { addrs: o.addrs, port: o.port, relay: o.relay, fingerprint: o.server_fp, expires: o.expires })
}

/// The host of a relay address (`wss://relay.example.com` → `relay.example.com`), to show.
#[uniffi::export]
pub fn relay_host(url: String) -> String {
    relay::host_of(&url).to_string()
}

/// A connection to routee: through its relay when it has one, else to its addresses in turn.
async fn reach(addrs: &[String], port: u16, relay: Option<&str>, fingerprint: &str) -> Result<BoxIo, PhoneError> {
    match relay {
        Some(r) => Ok(Box::new(relay::connect_phone(r, fingerprint).await?)),
        None => Ok(Box::new(dial(addrs, port).await?)),
    }
}

async fn dial(addrs: &[String], port: u16) -> Result<TcpStream, PhoneError> {
    let mut last = String::from("no addresses");
    for a in addrs {
        match tokio::time::timeout(DIAL_TIMEOUT, TcpStream::connect((a.as_str(), port))).await {
            Ok(Ok(s)) => {
                let _ = s.set_nodelay(true);
                return Ok(s);
            }
            Ok(Err(e)) => last = format!("{a}: {e}"),
            Err(_) => last = format!("{a}: timed out"),
        }
    }
    Err(PhoneError::Offline(last))
}

/// Pairs with routee using the scanned QR code. Blocks (up to about 20 s): call it off the
/// main thread.
#[uniffi::export]
pub fn pair(qr_text: String, identity: PhoneIdentity, device_name: String) -> Result<Credentials, PhoneError> {
    let offer = PairingOffer::from_qr(&qr_text)?;
    let id = Identity::from_parts(identity.cert_der, identity.key_pkcs8);
    rt().block_on(async {
        let sock = reach(&offer.addrs, offer.port, offer.relay.as_deref(), &offer.server_fp).await?;
        let (p, _) = client::pair(sock, &id, &offer, &device_name).await?;
        Ok(Credentials {
            device_id: p.device_id,
            server_fingerprint: p.server_fp,
            secret: p.secret.as_bytes().to_vec(),
            addrs: offer.addrs.clone(),
            port: offer.port,
            relay: offer.relay.clone(),
        })
    })
}

/// An approval's exact input as it should be shown: invisible characters, bidi controls and
/// control characters (other than newline and tab) written out as ⟨U+XXXX⟩, so nothing on screen
/// is hidden or reordered. With `mark_non_ascii` (for a lookalike warning) every non-ASCII
/// letter is written out too.
#[uniffi::export]
pub fn visible_text(text: String, mark_non_ascii: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let hide = is_hidden_or_bidi(c) || (c.is_control() && c != '\n' && c != '\t') || (mark_non_ascii && !c.is_ascii() && c.is_alphabetic());
        if hide {
            out.push_str(&format!("⟨U+{:04X}⟩", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

// ---------- the call protocol ----------

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RingInfo {
    /// "approval", "turn_finished", "turn_failed" or "clarify".
    pub reason: String,
    pub session_id: String,
    pub title: String,
}

/// `proto::SessionItem`: one session in the app's list.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SessionInfo {
    pub id: String,
    pub title: String,
    pub folder: String,
    pub cwd: String,
    pub busy: bool,
    pub trusted: bool,
    pub updated: i64,
    /// The assistant's own workspace, where jobs run.
    pub job: bool,
    pub project: String,
    pub status: String,
    #[uniffi(default = false)]
    pub pinned: bool,
    #[uniffi(default = false)]
    pub archived: bool,
}

/// `proto::ChangeItem`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ChangeInfo {
    pub path: String,
    pub kind: String,
    pub add: u32,
    pub del: u32,
    pub note: String,
    pub diff: String,
}

/// `proto::ModelItem`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ModelInfo {
    pub id: String,
    pub alias: String,
    pub efforts: Vec<String>,
}

/// `proto::PendingItem`: one approval waiting. `flags` as in [`Message::Approval`].
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PendingInfo {
    pub request_id: String,
    pub session_id: String,
    pub session_title: String,
    pub tool_name: String,
    pub summary: String,
    pub detail: String,
    pub flags: Vec<String>,
}

/// `proto::EntryItem`: one transcript entry. `kind`: "you", "reply", "tool", "result",
/// "notice", "done", "thinking" or "route".
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct EntryInfo {
    pub n: u64,
    pub kind: String,
    pub text: String,
    pub error: bool,
    #[uniffi(default = "")]
    pub id: String,
    #[uniffi(default = 0)]
    pub added: u32,
    #[uniffi(default = 0)]
    pub removed: u32,
    #[uniffi(default = false)]
    pub sub: bool,
    #[uniffi(default = 0)]
    pub ts: i64,
}

impl From<proto::EntryItem> for EntryInfo {
    fn from(e: proto::EntryItem) -> Self {
        EntryInfo { n: e.n, kind: e.kind, text: e.text, error: e.error, id: e.id, added: e.added, removed: e.removed, sub: e.sub, ts: e.ts }
    }
}

impl From<EntryInfo> for proto::EntryItem {
    fn from(e: EntryInfo) -> Self {
        proto::EntryItem { n: e.n, kind: e.kind, text: e.text, error: e.error, id: e.id, added: e.added, removed: e.removed, sub: e.sub, ts: e.ts }
    }
}

/// `proto::Msg`, for Kotlin. Enum-valued fields travel as their protocol names.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum Message {
    Ping { n: u64 },
    Pong { n: u64 },
    Ring { call_id: String, items: Vec<RingInfo> },
    Dial { call_id: String },
    Answer { call_id: String },
    Hangup { call_id: String, reason: String },
    LockState { unlocked: bool },
    Heard { call_id: String, text: String, confidence: f32 },
    Speak { call_id: String, id: u64, text: String, audio: bool },
    SpeakEnd { call_id: String, id: u64 },
    Spoken { call_id: String, id: u64 },
    StopSpeaking { call_id: String },
    /// `flags`: "hidden_chars", "bidi", "lookalike", "control_chars", "truncated", "protected_path".
    Approval { call_id: String, request_id: String, tool_name: String, spoken: String, detail: String, flags: Vec<String> },
    Seen { request_id: String },
    ApprovalResolved { request_id: String },
    /// `kind`: "reply", "diff", "sessions" or "notice".
    Show { call_id: String, kind: String, title: String, body: String },
    Hello { app: u32 },
    Catalog { models: Vec<ModelInfo>, commands: Vec<String>, pc: u32 },
    Subscribe { on: bool },
    Sessions { items: Vec<SessionInfo>, folders: Vec<String> },
    Pending { items: Vec<PendingInfo> },
    Watch { session_id: Option<String> },
    Transcript { session_id: String, entries: Vec<EntryInfo>, reset: bool },
    Older { session_id: String, before: u64 },
    Earlier { session_id: String, entries: Vec<EntryInfo> },
    Live { session_id: String, text: String },
    Mark { req: u64, session_id: String, pinned: bool, archived: bool },
    Search { req: u64, query: String },
    Found { req: u64, ids: Vec<String> },
    Queue { session_id: String, items: Vec<String>, returned: Vec<String> },
    Unqueue { req: u64, session_id: String, index: u32 },
    Side { req: u64, session_id: String, open: bool },
    Changes { req: u64, session_id: String },
    ChangesResult { req: u64, session_id: String, state: String, message: String, base: String, files: Vec<ChangeInfo>, more: u32 },
    UploadStart { req: u64, name: String, size: u64 },
    UploadReady { req: u64, id: String },
    UploadChunk { req: u64, id: String, data: String },
    UploadEnd { req: u64, id: String },
    UploadDrop { id: String },
    Checkpoints { session_id: String, entries: Vec<u64> },
    Rewind { req: u64, session_id: String, entry: u64, ts: i64, conversation: bool, code: bool },
    Step { session_id: String, n: u64 },
    StepDetail { session_id: String, n: u64, input: String, diff: String, output: String, error: bool, running: bool },
    /// `reason` as in [`RingInfo`].
    Notify { reason: String, session_id: String, title: String },
    Clear { session_id: String },
    /// `mode`: "plan", "default", "accept-edits" or "auto".
    SendPrompt { req: u64, session_id: String, text: String, mode: String, model: Option<String>, effort: Option<String>, attachments: Vec<String> },
    StopTurn { req: u64, session_id: String },
    NewSession { req: u64, folder: String },
    Rename { req: u64, session_id: String, title: String },
    Delete { req: u64, session_id: String },
    Decide { req: u64, request_id: String, allow: bool },
    Chat { req: u64, text: String },
    ChatReply { text: String },
    Done { req: u64, ok: bool, message: String, session_id: Option<String> },
    /// The desktop's theme colours, each `#rrggbb`.
    Theme {
        name: String,
        bg: String,
        surface: String,
        border: String,
        fg: String,
        dim: String,
        accent: String,
        accent2: String,
        ok: String,
        warn: String,
        err: String,
    },
}

fn name_of<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
}

fn parse_name<T: serde::de::DeserializeOwned>(s: &str, what: &str) -> Result<T, PhoneError> {
    serde_json::from_value(serde_json::Value::String(s.into())).map_err(|_| PhoneError::Failed(format!("unknown {what} \"{s}\"")))
}

impl From<Msg> for Message {
    fn from(m: Msg) -> Self {
        match m {
            Msg::Ping { n } => Message::Ping { n },
            Msg::Pong { n } => Message::Pong { n },
            Msg::Ring { call_id, items } => Message::Ring {
                call_id,
                items: items.into_iter().map(|i| RingInfo { reason: name_of(&i.reason), session_id: i.session_id, title: i.title }).collect(),
            },
            Msg::Dial { call_id } => Message::Dial { call_id },
            Msg::Answer { call_id } => Message::Answer { call_id },
            Msg::Hangup { call_id, reason } => Message::Hangup { call_id, reason },
            Msg::LockState { unlocked } => Message::LockState { unlocked },
            Msg::Heard { call_id, text, confidence } => Message::Heard { call_id, text, confidence },
            Msg::Speak { call_id, id, text, audio } => Message::Speak { call_id, id, text, audio },
            Msg::SpeakEnd { call_id, id } => Message::SpeakEnd { call_id, id },
            Msg::Spoken { call_id, id } => Message::Spoken { call_id, id },
            Msg::StopSpeaking { call_id } => Message::StopSpeaking { call_id },
            Msg::Approval { call_id, request_id, tool_name, spoken, detail, flags } => {
                Message::Approval { call_id, request_id, tool_name, spoken, detail, flags: flags.iter().map(name_of).collect() }
            }
            Msg::Seen { request_id } => Message::Seen { request_id },
            Msg::ApprovalResolved { request_id } => Message::ApprovalResolved { request_id },
            Msg::Show { call_id, kind, title, body } => Message::Show { call_id, kind: name_of(&kind), title, body },
            Msg::Hello { app } => Message::Hello { app },
            Msg::Catalog { models, commands, pc } => Message::Catalog {
                commands,
                pc,
                models: models.into_iter().map(|m| ModelInfo { id: m.id, alias: m.alias, efforts: m.efforts }).collect(),
            },
            Msg::Subscribe { on } => Message::Subscribe { on },
            Msg::Sessions { items, folders } => Message::Sessions {
                items: items
                    .into_iter()
                    .map(|i| SessionInfo { id: i.id, title: i.title, folder: i.folder, cwd: i.cwd, busy: i.busy, trusted: i.trusted, updated: i.updated, job: i.job, project: i.project, status: i.status, pinned: i.pinned, archived: i.archived })
                    .collect(),
                folders,
            },
            Msg::Pending { items } => Message::Pending {
                items: items
                    .into_iter()
                    .map(|i| PendingInfo {
                        request_id: i.request_id,
                        session_id: i.session_id,
                        session_title: i.session_title,
                        tool_name: i.tool_name,
                        summary: i.summary,
                        detail: i.detail,
                        flags: i.flags.iter().map(name_of).collect(),
                    })
                    .collect(),
            },
            Msg::Watch { session_id } => Message::Watch { session_id },
            Msg::Transcript { session_id, entries, reset } => Message::Transcript {
                session_id,
                entries: entries.into_iter().map(EntryInfo::from).collect(),
                reset,
            },
            Msg::Older { session_id, before } => Message::Older { session_id, before },
            Msg::Earlier { session_id, entries } => Message::Earlier {
                session_id,
                entries: entries.into_iter().map(EntryInfo::from).collect(),
            },
            Msg::Live { session_id, text } => Message::Live { session_id, text },
            Msg::Mark { req, session_id, pinned, archived } => Message::Mark { req, session_id, pinned, archived },
            Msg::Search { req, query } => Message::Search { req, query },
            Msg::Found { req, ids } => Message::Found { req, ids },
            Msg::Queue { session_id, items, returned } => Message::Queue { session_id, items, returned },
            Msg::Unqueue { req, session_id, index } => Message::Unqueue { req, session_id, index },
            Msg::Side { req, session_id, open } => Message::Side { req, session_id, open },
            Msg::Changes { req, session_id } => Message::Changes { req, session_id },
            Msg::ChangesResult { req, session_id, state, message, base, files, more } => Message::ChangesResult {
                req,
                session_id,
                state,
                message,
                base,
                files: files.into_iter().map(|f| ChangeInfo { path: f.path, kind: f.kind, add: f.add, del: f.del, note: f.note, diff: f.diff }).collect(),
                more,
            },
            Msg::UploadStart { req, name, size } => Message::UploadStart { req, name, size },
            Msg::UploadReady { req, id } => Message::UploadReady { req, id },
            Msg::UploadChunk { req, id, data } => Message::UploadChunk { req, id, data },
            Msg::UploadEnd { req, id } => Message::UploadEnd { req, id },
            Msg::UploadDrop { id } => Message::UploadDrop { id },
            Msg::Checkpoints { session_id, entries } => Message::Checkpoints { session_id, entries },
            Msg::Rewind { req, session_id, entry, ts, conversation, code } => Message::Rewind { req, session_id, entry, ts, conversation, code },
            Msg::Step { session_id, n } => Message::Step { session_id, n },
            Msg::StepDetail { session_id, n, input, diff, output, error, running } => {
                Message::StepDetail { session_id, n, input, diff, output, error, running }
            }
            Msg::Notify { reason, session_id, title } => Message::Notify { reason: name_of(&reason), session_id, title },
            Msg::Clear { session_id } => Message::Clear { session_id },
            Msg::SendPrompt { req, session_id, text, mode, model, effort, attachments } => Message::SendPrompt { req, session_id, text, mode, model, effort, attachments },
            Msg::StopTurn { req, session_id } => Message::StopTurn { req, session_id },
            Msg::NewSession { req, folder } => Message::NewSession { req, folder },
            Msg::Rename { req, session_id, title } => Message::Rename { req, session_id, title },
            Msg::Delete { req, session_id } => Message::Delete { req, session_id },
            Msg::Decide { req, request_id, allow } => Message::Decide { req, request_id, allow },
            Msg::Chat { req, text } => Message::Chat { req, text },
            Msg::ChatReply { text } => Message::ChatReply { text },
            Msg::Done { req, ok, message, session_id } => Message::Done { req, ok, message, session_id },
            Msg::Theme { name, bg, surface, border, fg, dim, accent, accent2, ok, warn, err } => {
                Message::Theme { name, bg, surface, border, fg, dim, accent, accent2, ok, warn, err }
            }
        }
    }
}

impl TryFrom<Message> for Msg {
    type Error = PhoneError;

    fn try_from(m: Message) -> Result<Self, PhoneError> {
        Ok(match m {
            Message::Ping { n } => Msg::Ping { n },
            Message::Pong { n } => Msg::Pong { n },
            Message::Ring { call_id, items } => Msg::Ring {
                call_id,
                items: items
                    .into_iter()
                    .map(|i| Ok(RingItem { reason: parse_name::<RingReason>(&i.reason, "ring reason")?, session_id: i.session_id, title: i.title }))
                    .collect::<Result<_, PhoneError>>()?,
            },
            Message::Dial { call_id } => Msg::Dial { call_id },
            Message::Answer { call_id } => Msg::Answer { call_id },
            Message::Hangup { call_id, reason } => Msg::Hangup { call_id, reason },
            Message::LockState { unlocked } => Msg::LockState { unlocked },
            Message::Heard { call_id, text, confidence } => Msg::Heard { call_id, text, confidence },
            Message::Speak { call_id, id, text, audio } => Msg::Speak { call_id, id, text, audio },
            Message::SpeakEnd { call_id, id } => Msg::SpeakEnd { call_id, id },
            Message::Spoken { call_id, id } => Msg::Spoken { call_id, id },
            Message::StopSpeaking { call_id } => Msg::StopSpeaking { call_id },
            Message::Approval { call_id, request_id, tool_name, spoken, detail, flags } => Msg::Approval {
                call_id,
                request_id,
                tool_name,
                spoken,
                detail,
                flags: flags.iter().map(|f| parse_name::<Flag>(f, "flag")).collect::<Result<_, _>>()?,
            },
            Message::Seen { request_id } => Msg::Seen { request_id },
            Message::ApprovalResolved { request_id } => Msg::ApprovalResolved { request_id },
            Message::Show { call_id, kind, title, body } => Msg::Show { call_id, kind: parse_name::<ShowKind>(&kind, "show kind")?, title, body },
            Message::Hello { app } => Msg::Hello { app },
            Message::Catalog { models, commands, pc } => Msg::Catalog {
                commands,
                pc,
                models: models.into_iter().map(|m| proto::ModelItem { id: m.id, alias: m.alias, efforts: m.efforts }).collect(),
            },
            Message::Subscribe { on } => Msg::Subscribe { on },
            Message::Sessions { items, folders } => Msg::Sessions {
                items: items
                    .into_iter()
                    .map(|i| proto::SessionItem { id: i.id, title: i.title, folder: i.folder, cwd: i.cwd, busy: i.busy, trusted: i.trusted, updated: i.updated, job: i.job, project: i.project, status: i.status, pinned: i.pinned, archived: i.archived })
                    .collect(),
                folders,
            },
            Message::Pending { items } => Msg::Pending {
                items: items
                    .into_iter()
                    .map(|i| {
                        Ok(proto::PendingItem {
                            flags: i.flags.iter().map(|f| parse_name::<Flag>(f, "flag")).collect::<Result<_, _>>()?,
                            request_id: i.request_id,
                            session_id: i.session_id,
                            session_title: i.session_title,
                            tool_name: i.tool_name,
                            summary: i.summary,
                            detail: i.detail,
                        })
                    })
                    .collect::<Result<_, PhoneError>>()?,
            },
            Message::Watch { session_id } => Msg::Watch { session_id },
            Message::Transcript { session_id, entries, reset } => Msg::Transcript {
                session_id,
                entries: entries.into_iter().map(proto::EntryItem::from).collect(),
                reset,
            },
            Message::Older { session_id, before } => Msg::Older { session_id, before },
            Message::Earlier { session_id, entries } => Msg::Earlier {
                session_id,
                entries: entries.into_iter().map(proto::EntryItem::from).collect(),
            },
            Message::Live { session_id, text } => Msg::Live { session_id, text },
            Message::Mark { req, session_id, pinned, archived } => Msg::Mark { req, session_id, pinned, archived },
            Message::Search { req, query } => Msg::Search { req, query },
            Message::Found { req, ids } => Msg::Found { req, ids },
            Message::Queue { session_id, items, returned } => Msg::Queue { session_id, items, returned },
            Message::Unqueue { req, session_id, index } => Msg::Unqueue { req, session_id, index },
            Message::Side { req, session_id, open } => Msg::Side { req, session_id, open },
            Message::Changes { req, session_id } => Msg::Changes { req, session_id },
            Message::ChangesResult { req, session_id, state, message, base, files, more } => Msg::ChangesResult {
                req,
                session_id,
                state,
                message,
                base,
                files: files.into_iter().map(|f| proto::ChangeItem { path: f.path, kind: f.kind, add: f.add, del: f.del, note: f.note, diff: f.diff }).collect(),
                more,
            },
            Message::UploadStart { req, name, size } => Msg::UploadStart { req, name, size },
            Message::UploadReady { req, id } => Msg::UploadReady { req, id },
            Message::UploadChunk { req, id, data } => Msg::UploadChunk { req, id, data },
            Message::UploadEnd { req, id } => Msg::UploadEnd { req, id },
            Message::UploadDrop { id } => Msg::UploadDrop { id },
            Message::Checkpoints { session_id, entries } => Msg::Checkpoints { session_id, entries },
            Message::Rewind { req, session_id, entry, ts, conversation, code } => Msg::Rewind { req, session_id, entry, ts, conversation, code },
            Message::Step { session_id, n } => Msg::Step { session_id, n },
            Message::StepDetail { session_id, n, input, diff, output, error, running } => {
                Msg::StepDetail { session_id, n, input, diff, output, error, running }
            }
            Message::Notify { reason, session_id, title } => Msg::Notify { reason: parse_name::<RingReason>(&reason, "ring reason")?, session_id, title },
            Message::Clear { session_id } => Msg::Clear { session_id },
            Message::SendPrompt { req, session_id, text, mode, model, effort, attachments } => Msg::SendPrompt { req, session_id, text, mode, model, effort, attachments },
            Message::StopTurn { req, session_id } => Msg::StopTurn { req, session_id },
            Message::NewSession { req, folder } => Msg::NewSession { req, folder },
            Message::Rename { req, session_id, title } => Msg::Rename { req, session_id, title },
            Message::Delete { req, session_id } => Msg::Delete { req, session_id },
            Message::Decide { req, request_id, allow } => Msg::Decide { req, request_id, allow },
            Message::Chat { req, text } => Msg::Chat { req, text },
            Message::ChatReply { text } => Msg::ChatReply { text },
            Message::Done { req, ok, message, session_id } => Msg::Done { req, ok, message, session_id },
            Message::Theme { name, bg, surface, border, fg, dim, accent, accent2, ok, warn, err } => {
                Msg::Theme { name, bg, surface, border, fg, dim, accent, accent2, ok, warn, err }
            }
        })
    }
}

// ---------- the link ----------

/// Implemented in Kotlin. Called on the link's own threads, never the main thread.
#[uniffi::export(with_foreign)]
pub trait LinkListener: Send + Sync {
    fn on_message(&self, message: Message);
    /// routee's voice: 16 kHz mono 16-bit little-endian PCM (what `AudioTrack` takes), in
    /// order, as it arrives.
    fn on_audio(&self, pcm: Vec<u8>);
    /// The link ended (routee closed it, the network dropped, or routee went quiet). Not called
    /// after [`Link::disconnect`].
    fn on_closed(&self, reason: String);
}

struct Mic {
    enc: Encoder,
    seq: u32,
}

/// An authenticated link to routee.
#[derive(uniffi::Object)]
pub struct Link {
    tx: mpsc::UnboundedSender<Frame>,
    mic: Mutex<Mic>,
    closed: Arc<AtomicBool>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
}

#[uniffi::export]
impl Link {
    /// Connects and authenticates as a paired phone, trying routee's addresses in turn. Blocks
    /// (up to about 20 s per address): call it off the main thread.
    #[uniffi::constructor]
    pub fn connect(identity: PhoneIdentity, credentials: Credentials, listener: Arc<dyn LinkListener>) -> Result<Arc<Link>, PhoneError> {
        let id = Identity::from_parts(identity.cert_der, identity.key_pkcs8);
        let secret: [u8; 32] = credentials.secret.as_slice().try_into().map_err(|_| PhoneError::Failed("the pairing secret is damaged".into()))?;
        let pairing = Pairing { device_id: credentials.device_id, server_fp: credentials.server_fingerprint, secret: Secret::from_bytes(secret) };
        let stream = rt().block_on(async {
            let sock = reach(&credentials.addrs, credentials.port, credentials.relay.as_deref(), &pairing.server_fp).await?;
            client::connect(sock, &id, &pairing).await.map_err(PhoneError::from)
        })?;
        let _guard = rt().enter();
        let (mut rd, mut wr) = tokio::io::split(stream);
        let (tx, mut rx) = mpsc::unbounded_channel::<Frame>();
        let closed = Arc::new(AtomicBool::new(false));
        let ended = {
            let closed = closed.clone();
            let listener = listener.clone();
            move |reason: String| {
                if !closed.swap(true, Ordering::SeqCst) {
                    listener.on_closed(reason);
                }
            }
        };
        let ended = Arc::new(ended);

        let writer = {
            let ended = ended.clone();
            tokio::spawn(async move {
                while let Some(f) = rx.recv().await {
                    if let Err(e) = write_frame(&mut wr, &f).await {
                        ended(format!("couldn't send: {e}"));
                        return;
                    }
                }
            })
        };
        let pinger = {
            let tx = tx.clone();
            tokio::spawn(async move {
                let mut n = 0u64;
                loop {
                    tokio::time::sleep(PING_EVERY).await;
                    n += 1;
                    let Ok(json) = serde_json::to_vec(&Msg::Ping { n }) else { return };
                    if tx.send(Frame::Control(json)).is_err() {
                        return;
                    }
                }
            })
        };
        let reader = {
            let tx = tx.clone();
            let ended = ended.clone();
            tokio::spawn(async move {
                let mut dec = match Decoder::new() {
                    Ok(d) => d,
                    Err(e) => return ended(e.to_string()),
                };
                loop {
                    let frame = match tokio::time::timeout(SILENT_FOR, read_frame(&mut rd)).await {
                        Ok(Ok(f)) => f,
                        Ok(Err(e)) => return ended(format!("routee closed the link ({e})")),
                        Err(_) => return ended("routee stopped answering".into()),
                    };
                    match frame {
                        Frame::Control(json) => {
                            let Ok(m) = serde_json::from_slice::<Msg>(&json) else {
                                continue; // a newer routee's message this app doesn't know
                            };
                            match m {
                                Msg::Ping { n } => {
                                    if let Ok(j) = serde_json::to_vec(&Msg::Pong { n }) {
                                        let _ = tx.send(Frame::Control(j));
                                    }
                                }
                                Msg::Pong { .. } => {}
                                other => listener.on_message(other.into()),
                            }
                        }
                        Frame::Audio { seq, opus } => match dec.decode(seq, &opus) {
                            Ok(pcm) if !pcm.is_empty() => listener.on_audio(pcm.iter().flat_map(|v| v.to_le_bytes()).collect()),
                            Ok(_) => {}
                            Err(e) => return ended(format!("bad audio from routee: {e}")),
                        },
                    }
                }
            })
        };
        let enc = Encoder::new().map_err(|e| PhoneError::Failed(e.to_string()))?;
        Ok(Arc::new(Link { tx, mic: Mutex::new(Mic { enc, seq: 0 }), closed, tasks: Mutex::new(vec![writer, pinger, reader]) }))
    }

    pub fn send(&self, message: Message) -> Result<(), PhoneError> {
        let m = Msg::try_from(message)?;
        let json = serde_json::to_vec(&m).map_err(|e| PhoneError::Failed(e.to_string()))?;
        self.tx.send(Frame::Control(json)).map_err(|_| PhoneError::Failed("the link is closed".into()))
    }

    /// Microphone audio, 16 kHz mono 16-bit little-endian PCM (what `AudioRecord` gives), any
    /// length. Sent as 20 ms Opus frames; a partial frame waits for the next call.
    pub fn send_mic(&self, pcm: Vec<u8>) -> Result<(), PhoneError> {
        let pcm: Vec<i16> = pcm.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        let mut mic = self.mic.lock().unwrap();
        let packets = mic.enc.push(&pcm).map_err(|e| PhoneError::Failed(e.to_string()))?;
        for opus in packets {
            mic.seq = mic.seq.wrapping_add(1);
            self.tx.send(Frame::Audio { seq: mic.seq, opus }).map_err(|_| PhoneError::Failed("the link is closed".into()))?;
        }
        Ok(())
    }

    pub fn is_open(&self) -> bool {
        !self.closed.load(Ordering::SeqCst)
    }

    /// Ends the link. Named so it doesn't clash with the `close()` UniFFI gives every object
    /// in Kotlin, which frees it.
    pub fn disconnect(&self) {
        self.closed.store(true, Ordering::SeqCst);
        for t in self.tasks.lock().unwrap().drain(..) {
            t.abort();
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.disconnect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_converts_both_ways() {
        let m = Msg::Theme {
            name: "paper".into(), bg: "#f4efe6".into(), surface: "#fbf8f2".into(), border: "#d9d0c1".into(),
            fg: "#2b2620".into(), dim: "#6b6257".into(), accent: "#9c4a00".into(), accent2: "#2b5f8a".into(),
            ok: "#2e7d32".into(), warn: "#a15c00".into(), err: "#b3261e".into(),
        };
        let mine: Message = m.clone().into();
        assert!(matches!(&mine, Message::Theme { name, accent, .. } if name == "paper" && accent == "#9c4a00"));
        assert_eq!(Msg::try_from(mine).unwrap(), m);
    }
}
