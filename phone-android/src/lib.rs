//! routee's phone core for the Android app, through UniFFI.
//!
//! The Kotlin side stays thin: it scans the QR code, keeps the secrets in Keystore-backed
//! storage and draws the screens. Everything that matters for security or the protocol happens
//! here, in the same code routee itself uses:
//!
//! - [`pair`] and [`Link::connect`]: the post-quantum TLS link, the pinned fingerprint and the
//!   channel-bound proof of the pairing secret.
//! - [`Link`]: frames, answering routee's pings and pinging it, and trying each of routee's
//!   addresses in turn, or going through routee's relay when it uses one.
//! - [`Message`]: the protocol as a typed enum, converted to and from the core's
//!   `proto::Msg` by exhaustive matches, so a protocol change breaks this build rather than
//!   drifting.
//! - [`visible_text`]: an approval's exact input with invisible and bidi characters written out,
//!   since a text view would hide or reorder them.

use routee_phone_core::approval::{is_hidden_or_bidi, Flag};
use routee_phone_core::client::{self, Pairing};
use routee_phone_core::frame::{read_frame, write_frame, Frame};
use routee_phone_core::relay::{self, BoxIo};
use routee_phone_core::proto::{self, Msg, NotifyReason};
use routee_phone_core::question;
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

// ---------- the protocol ----------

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

/// `proto::ArtifactItem`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ArtifactInfo {
    pub id: String,
    pub kind: String,
    pub name: String,
}

/// `proto::RingItem`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct RingInfo {
    pub label: String,
    pub pct: Option<u8>,
    pub text: String,
    pub reset: i64,
    pub tone: String,
}

/// `proto::UsageTab`: one account's rings.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct UsageTabInfo {
    pub name: String,
    pub active: bool,
    pub rings: Vec<RingInfo>,
}

/// `proto::TokenDay`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TokenDayInfo {
    pub day: String,
    pub tokens: u64,
}

/// `proto::TokenSource`: one account's output tokens by day.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct TokenSourceInfo {
    pub name: String,
    pub days: Vec<TokenDayInfo>,
}

/// `proto::ModelItem`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ModelInfo {
    pub id: String,
    pub alias: String,
    pub efforts: Vec<String>,
}

/// `proto::PendingItem`: one approval waiting. `flags`: "hidden_chars", "bidi", "lookalike",
/// "control_chars", "truncated" or "protected_path".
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

/// `question::QuestionOption`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct QuestionOptionInfo {
    pub label: String,
    pub description: Option<String>,
}

/// `question::Question`: one multiple-choice question.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct QuestionInfo {
    pub question: String,
    pub header: String,
    pub options: Vec<QuestionOptionInfo>,
    pub multi_select: bool,
}

/// `proto::QuestionItem`: an agent's questions waiting for an answer. `expires`: unix seconds.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct QuestionItemInfo {
    pub request_id: String,
    pub session_id: String,
    pub session_title: String,
    pub questions: Vec<QuestionInfo>,
    pub expires: i64,
}

/// `question::Reply`: the options picked (by label) and anything typed, for one question.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ReplyInfo {
    pub selected: Vec<String>,
    pub text: String,
}

impl From<proto::QuestionItem> for QuestionItemInfo {
    fn from(i: proto::QuestionItem) -> Self {
        QuestionItemInfo {
            request_id: i.request_id,
            session_id: i.session_id,
            session_title: i.session_title,
            expires: i.expires,
            questions: i
                .questions
                .into_iter()
                .map(|q| QuestionInfo {
                    question: q.question,
                    header: q.header,
                    multi_select: q.multi_select,
                    options: q.options.into_iter().map(|o| QuestionOptionInfo { label: o.label, description: o.description }).collect(),
                })
                .collect(),
        }
    }
}

impl From<QuestionItemInfo> for proto::QuestionItem {
    fn from(i: QuestionItemInfo) -> Self {
        proto::QuestionItem {
            request_id: i.request_id,
            session_id: i.session_id,
            session_title: i.session_title,
            expires: i.expires,
            questions: i
                .questions
                .into_iter()
                .map(|q| question::Question {
                    question: q.question,
                    header: q.header,
                    multi_select: q.multi_select,
                    options: q.options.into_iter().map(|o| question::QuestionOption { label: o.label, description: o.description }).collect(),
                })
                .collect(),
        }
    }
}

fn replies_in(r: Option<Vec<question::Reply>>) -> Option<Vec<ReplyInfo>> {
    r.map(|v| v.into_iter().map(|r| ReplyInfo { selected: r.selected, text: r.text }).collect())
}

fn replies_out(r: Option<Vec<ReplyInfo>>) -> Option<Vec<question::Reply>> {
    r.map(|v| v.into_iter().map(|r| question::Reply { selected: r.selected, text: r.text }).collect())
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
    LockState { unlocked: bool },
    Seen { request_id: String },
    ApprovalResolved { request_id: String },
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
    Usage { tabs: Vec<UsageTabInfo> },
    Tokens { sources: Vec<TokenSourceInfo> },
    Unqueue { req: u64, session_id: String, index: u32 },
    Side { req: u64, session_id: String, open: bool },
    Artifacts { req: u64, session_id: String },
    ArtifactList { req: u64, session_id: String, state: String, items: Vec<ArtifactInfo> },
    ArtifactGet { req: u64, session_id: String, id: String },
    ArtifactHead { req: u64, state: String, message: String, kind: String, name: String, parts: u32, trusted: bool },
    ArtifactPart { req: u64, part: u32, data: String },
    Changes { req: u64, session_id: String },
    ChangesResult { req: u64, session_id: String, state: String, message: String, base: String, files: Vec<ChangeInfo>, more: u32 },
    UploadStart { req: u64, name: String, size: u64 },
    UploadReady { req: u64, id: String },
    UploadChunk { req: u64, id: String, data: String },
    UploadEnd { req: u64, id: String },
    UploadDrop { id: String },
    Checkpoints { session_id: String, entries: Vec<u64> },
    Rewind { req: u64, session_id: String, entry: u64, ts: i64, conversation: bool, code: bool },
    RouteVote { req: u64, session_id: String, route_id: String, direction: String },
    RouteEstimate { req: u64, session_id: Option<String>, text: String, mode: String, model: Option<String>, effort: Option<String> },
    RouteEstimated { req: u64, label: String, alias: String, effort: String, cost_usd: Option<f64> },
    Step { session_id: String, n: u64 },
    StepDetail { session_id: String, n: u64, input: String, diff: String, output: String, error: bool, running: bool },
    /// `reason`: "approval", "turn_finished", "turn_failed", "clarify" or "question".
    Notify { reason: String, session_id: String, title: String },
    Clear { session_id: String },
    /// `mode`: "plan", "default", "accept-edits" or "auto".
    SendPrompt { req: u64, session_id: String, text: String, mode: String, model: Option<String>, effort: Option<String>, attachments: Vec<String> },
    StopTurn { req: u64, session_id: String },
    NewSession { req: u64, folder: String },
    Rename { req: u64, session_id: String, title: String },
    Delete { req: u64, session_id: String },
    Decide { req: u64, request_id: String, allow: bool },
    /// Every question an agent waits on.
    Questions { items: Vec<QuestionItemInfo> },
    /// One reply per question, in order; None dismisses.
    Answer { req: u64, request_id: String, replies: Option<Vec<ReplyInfo>> },
    QuestionResolved { request_id: String },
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
            Msg::LockState { unlocked } => Message::LockState { unlocked },
            Msg::Seen { request_id } => Message::Seen { request_id },
            Msg::ApprovalResolved { request_id } => Message::ApprovalResolved { request_id },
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
                    .map(|i| SessionInfo { id: i.id, title: i.title, folder: i.folder, cwd: i.cwd, busy: i.busy, trusted: i.trusted, updated: i.updated, project: i.project, status: i.status, pinned: i.pinned, archived: i.archived })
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
            Msg::Usage { tabs } => Message::Usage {
                tabs: tabs
                    .into_iter()
                    .map(|t| UsageTabInfo {
                        name: t.name,
                        active: t.active,
                        rings: t.rings.into_iter().map(|r| RingInfo { label: r.label, pct: r.pct, text: r.text, reset: r.reset, tone: r.tone }).collect(),
                    })
                    .collect(),
            },
            Msg::Tokens { sources } => Message::Tokens {
                sources: sources
                    .into_iter()
                    .map(|s| TokenSourceInfo { name: s.name, days: s.days.into_iter().map(|d| TokenDayInfo { day: d.day, tokens: d.tokens }).collect() })
                    .collect(),
            },
            Msg::Unqueue { req, session_id, index } => Message::Unqueue { req, session_id, index },
            Msg::Side { req, session_id, open } => Message::Side { req, session_id, open },
            Msg::Artifacts { req, session_id } => Message::Artifacts { req, session_id },
            Msg::ArtifactList { req, session_id, state, items } => Message::ArtifactList {
                req,
                session_id,
                state,
                items: items.into_iter().map(|i| ArtifactInfo { id: i.id, kind: i.kind, name: i.name }).collect(),
            },
            Msg::ArtifactGet { req, session_id, id } => Message::ArtifactGet { req, session_id, id },
            Msg::ArtifactHead { req, state, message, kind, name, parts, trusted } => Message::ArtifactHead { req, state, message, kind, name, parts, trusted },
            Msg::ArtifactPart { req, part, data } => Message::ArtifactPart { req, part, data },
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
            Msg::RouteVote { req, session_id, route_id, direction } => Message::RouteVote { req, session_id, route_id, direction },
            Msg::RouteEstimate { req, session_id, text, mode, model, effort } => Message::RouteEstimate { req, session_id, text, mode, model, effort },
            Msg::RouteEstimated { req, label, alias, effort, cost_usd } => Message::RouteEstimated { req, label, alias, effort, cost_usd },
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
            Msg::Questions { items } => Message::Questions { items: items.into_iter().map(QuestionItemInfo::from).collect() },
            Msg::Answer { req, request_id, replies } => Message::Answer { req, request_id, replies: replies_in(replies) },
            Msg::QuestionResolved { request_id } => Message::QuestionResolved { request_id },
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
            Message::LockState { unlocked } => Msg::LockState { unlocked },
            Message::Seen { request_id } => Msg::Seen { request_id },
            Message::ApprovalResolved { request_id } => Msg::ApprovalResolved { request_id },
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
                    .map(|i| proto::SessionItem { id: i.id, title: i.title, folder: i.folder, cwd: i.cwd, busy: i.busy, trusted: i.trusted, updated: i.updated, project: i.project, status: i.status, pinned: i.pinned, archived: i.archived })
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
            Message::Usage { tabs } => Msg::Usage {
                tabs: tabs
                    .into_iter()
                    .map(|t| proto::UsageTab {
                        name: t.name,
                        active: t.active,
                        rings: t.rings.into_iter().map(|r| proto::RingItem { label: r.label, pct: r.pct, text: r.text, reset: r.reset, tone: r.tone }).collect(),
                    })
                    .collect(),
            },
            Message::Tokens { sources } => Msg::Tokens {
                sources: sources
                    .into_iter()
                    .map(|s| proto::TokenSource { name: s.name, days: s.days.into_iter().map(|d| proto::TokenDay { day: d.day, tokens: d.tokens }).collect() })
                    .collect(),
            },
            Message::Unqueue { req, session_id, index } => Msg::Unqueue { req, session_id, index },
            Message::Side { req, session_id, open } => Msg::Side { req, session_id, open },
            Message::Artifacts { req, session_id } => Msg::Artifacts { req, session_id },
            Message::ArtifactList { req, session_id, state, items } => Msg::ArtifactList {
                req,
                session_id,
                state,
                items: items.into_iter().map(|i| proto::ArtifactItem { id: i.id, kind: i.kind, name: i.name }).collect(),
            },
            Message::ArtifactGet { req, session_id, id } => Msg::ArtifactGet { req, session_id, id },
            Message::ArtifactHead { req, state, message, kind, name, parts, trusted } => Msg::ArtifactHead { req, state, message, kind, name, parts, trusted },
            Message::ArtifactPart { req, part, data } => Msg::ArtifactPart { req, part, data },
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
            Message::RouteVote { req, session_id, route_id, direction } => Msg::RouteVote { req, session_id, route_id, direction },
            Message::RouteEstimate { req, session_id, text, mode, model, effort } => Msg::RouteEstimate { req, session_id, text, mode, model, effort },
            Message::RouteEstimated { req, label, alias, effort, cost_usd } => Msg::RouteEstimated { req, label, alias, effort, cost_usd },
            Message::Step { session_id, n } => Msg::Step { session_id, n },
            Message::StepDetail { session_id, n, input, diff, output, error, running } => {
                Msg::StepDetail { session_id, n, input, diff, output, error, running }
            }
            Message::Notify { reason, session_id, title } => Msg::Notify { reason: parse_name::<NotifyReason>(&reason, "notification reason")?, session_id, title },
            Message::Clear { session_id } => Msg::Clear { session_id },
            Message::SendPrompt { req, session_id, text, mode, model, effort, attachments } => Msg::SendPrompt { req, session_id, text, mode, model, effort, attachments },
            Message::StopTurn { req, session_id } => Msg::StopTurn { req, session_id },
            Message::NewSession { req, folder } => Msg::NewSession { req, folder },
            Message::Rename { req, session_id, title } => Msg::Rename { req, session_id, title },
            Message::Delete { req, session_id } => Msg::Delete { req, session_id },
            Message::Decide { req, request_id, allow } => Msg::Decide { req, request_id, allow },
            Message::Questions { items } => Msg::Questions { items: items.into_iter().map(proto::QuestionItem::from).collect() },
            Message::Answer { req, request_id, replies } => Msg::Answer { req, request_id, replies: replies_out(replies) },
            Message::QuestionResolved { request_id } => Msg::QuestionResolved { request_id },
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
    /// The link ended (routee closed it, the network dropped, or routee went quiet). Not called
    /// after [`Link::disconnect`].
    fn on_closed(&self, reason: String);
}

/// An authenticated link to routee.
#[derive(uniffi::Object)]
pub struct Link {
    tx: mpsc::UnboundedSender<Frame>,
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
                loop {
                    let frame = match tokio::time::timeout(SILENT_FOR, read_frame(&mut rd)).await {
                        Ok(Ok(f)) => f,
                        Ok(Err(e)) => return ended(format!("routee closed the link ({e})")),
                        Err(_) => return ended("routee stopped answering".into()),
                    };
                    let Frame::Control(json) = frame;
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
            })
        };
        Ok(Arc::new(Link { tx, closed, tasks: Mutex::new(vec![writer, pinger, reader]) }))
    }

    pub fn send(&self, message: Message) -> Result<(), PhoneError> {
        let m = Msg::try_from(message)?;
        let json = serde_json::to_vec(&m).map_err(|e| PhoneError::Failed(e.to_string()))?;
        self.tx.send(Frame::Control(json)).map_err(|_| PhoneError::Failed("the link is closed".into()))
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
    fn usage_converts_both_ways() {
        let ring = proto::RingItem { label: "5h".into(), pct: Some(40), text: "40%".into(), reset: 99, tone: "ok".into() };
        let m = Msg::Usage { tabs: vec![proto::UsageTab { name: "work".into(), active: true, rings: vec![ring] }] };
        let mine: Message = m.clone().into();
        assert!(matches!(&mine, Message::Usage { tabs } if tabs[0].name == "work" && tabs[0].rings[0].pct == Some(40)));
        assert_eq!(Msg::try_from(mine).unwrap(), m);
    }

    #[test]
    fn tokens_convert_both_ways() {
        let m = Msg::Tokens { sources: vec![proto::TokenSource { name: "work".into(), days: vec![proto::TokenDay { day: "2026-12-12".into(), tokens: 9 }] }] };
        let mine: Message = m.clone().into();
        assert!(matches!(&mine, Message::Tokens { sources } if sources[0].days[0].tokens == 9));
        assert_eq!(Msg::try_from(mine).unwrap(), m);
    }

    #[test]
    fn questions_and_answers_convert_both_ways() {
        let q = question::Question {
            question: "Which one?".into(),
            header: "Pick".into(),
            multi_select: true,
            options: vec![
                question::QuestionOption { label: "A".into(), description: Some("first".into()) },
                question::QuestionOption { label: "B".into(), description: None },
            ],
        };
        let m = Msg::Questions { items: vec![proto::QuestionItem { request_id: "q1".into(), session_id: "s".into(), session_title: "t".into(), questions: vec![q], expires: 9 }] };
        let mine: Message = m.clone().into();
        assert!(matches!(&mine, Message::Questions { items } if items[0].questions[0].multi_select && items[0].questions[0].options[1].description.is_none()));
        assert_eq!(Msg::try_from(mine).unwrap(), m);
        for m in [
            Msg::Answer { req: 1, request_id: "q1".into(), replies: Some(vec![question::Reply { selected: vec!["A".into()], text: "and C".into() }]) },
            Msg::Answer { req: 2, request_id: "q1".into(), replies: None },
            Msg::QuestionResolved { request_id: "q1".into() },
            Msg::Notify { reason: NotifyReason::Question, session_id: "s".into(), title: "t".into() },
        ] {
            let mine: Message = m.clone().into();
            assert_eq!(Msg::try_from(mine).unwrap(), m);
        }
        let n: Message = Msg::Notify { reason: NotifyReason::Question, session_id: "s".into(), title: "t".into() }.into();
        assert!(matches!(n, Message::Notify { reason, .. } if reason == "question"));
    }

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
