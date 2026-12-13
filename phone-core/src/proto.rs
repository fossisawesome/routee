//! Control messages.
//!
//! Authentication runs once, right after the TLS handshake ([`AuthRequest`] → [`AuthReply`]).
//! After that, both sides exchange [`Msg`]s.

use crate::approval::Flag;
use crate::question::{Question, Reply};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum AuthRequest {
    /// A paired phone reconnecting. `proof` = HMAC(pairing secret, client label ‖ exporter).
    Resume { v: u32, proof: String },
    /// A new phone using the QR code. `proof` = HMAC(token, pairing client label ‖ exporter).
    Pair { v: u32, device_name: String, proof: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum AuthReply {
    /// `proof` = HMAC(pairing secret, server label ‖ exporter), so the phone knows it reached
    /// the routee it paired with.
    Ok { device_id: String, proof: String },
    /// Pairing succeeded. `secret` is the new long-term secret (sent inside the post-quantum TLS
    /// link). `proof` uses the token, and the phone must check it before keeping the secret.
    Paired { device_id: String, secret: String, proof: String },
    /// Deliberately gives no reason.
    Denied,
}

/// Why routee sends the phone a notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotifyReason {
    Approval,
    TurnFinished,
    TurnFailed,
    Clarify,
    /// An agent asked the user a question ([`Msg::Questions`]). Only for an app that says 4.
    Question,
}

/// One session, for the app's sessions list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionItem {
    pub id: String,
    pub title: String,
    /// The folder's last part, for showing.
    pub folder: String,
    pub cwd: String,
    pub busy: bool,
    /// Untrusted folders run read-only in plan mode.
    pub trusted: bool,
    /// Unix seconds.
    pub updated: i64,
    /// The heading it goes under, named as on the desktop. Items of one project are adjacent.
    #[serde(default)]
    pub project: String,
    /// "running", "waiting" (an approval), "question", "error" or "".
    #[serde(default)]
    pub status: String,
    // The rest only for an app that says 3.
    /// Kept at the top of the list.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// Put away. Only an app that says 3 is sent these.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
}

/// One file of a chat's folder that differs from the remote, for the app's changes sheet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeItem {
    pub path: String,
    /// "modified", "new", "deleted" or "renamed".
    pub kind: String,
    pub add: u32,
    pub del: u32,
    /// Why contents are missing or cut: "binary", "large", "link", "unread" or "clipped".
    pub note: String,
    /// Changed lines as `+ text` and `- text`, places in the file apart by a line of `…`.
    pub diff: String,
}

/// One model the app may pick, with the efforts it takes (lowest first).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelItem {
    pub id: String,
    pub alias: String,
    pub efforts: Vec<String>,
}

/// One usage ring for the app: a 5h or weekly window, or the day's spend. routee works it out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RingItem {
    /// "5h", "Week" or "Spend today".
    pub label: String,
    /// 0-100, or None when no cap is known.
    pub pct: Option<u8>,
    /// "40%" or "$43.44/$1,000".
    pub text: String,
    /// When the window resets (unix seconds); 0 when unknown.
    pub reset: i64,
    /// "ok", "warn" or "err".
    pub tone: String,
}

/// One account's usage rings, a tab in the app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageTab {
    pub name: String,
    /// The account the next turn uses: the app opens on it.
    pub active: bool,
    pub rings: Vec<RingItem>,
}

/// One day's output tokens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenDay {
    /// Local date, `YYYY-MM-DD`.
    pub day: String,
    pub tokens: u64,
}

/// One account's or API's output tokens, day by day, for the app's token graph.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenSource {
    pub name: String,
    pub days: Vec<TokenDay>,
}

/// One approval waiting, for the app's approvals list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingItem {
    pub request_id: String,
    pub session_id: String,
    pub session_title: String,
    pub tool_name: String,
    /// Code's one-line summary.
    pub summary: String,
    /// The exact input.
    pub detail: String,
    /// When not empty, routee takes a yes only after [`Msg::Seen`].
    pub flags: Vec<Flag>,
}

/// A question an agent asked, waiting for the user's answer. Only for an app that says 4.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionItem {
    pub request_id: String,
    pub session_id: String,
    pub session_title: String,
    pub questions: Vec<Question>,
    /// When it times out (unix seconds).
    pub expires: i64,
}

/// A page or document of a chat the app can open: a long HTML or SVG block of a reply, or an
/// `.html`, `.svg` or `.md` file the agent wrote.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtifactItem {
    /// What to ask for it with in [`Msg::ArtifactGet`]. Not a path: routee works the file out.
    pub id: String,
    /// "html", "svg" or "md".
    pub kind: String,
    pub name: String,
}

/// Most artifacts one [`Msg::ArtifactList`] names, newest first.
pub const ARTIFACT_LIST: usize = 50;

/// Most bytes of a file in one [`Msg::UploadChunk`]: about 64 KiB as base64, well under a frame.
pub const UPLOAD_CHUNK: usize = 48 * 1024;

pub fn b64_encode(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// The bytes of a chunk, or None for text that isn't base64 or holds more than a chunk.
pub fn b64_decode(text: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    if text.len() > UPLOAD_CHUNK / 3 * 4 + 4 {
        return None;
    }
    base64::engine::general_purpose::STANDARD.decode(text).ok().filter(|b| b.len() <= UPLOAD_CHUNK)
}

/// One entry of a session's transcript, made for a small screen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntryItem {
    /// Its place in the session, so appends can't repeat or skip.
    pub n: u64,
    /// "you", "reply", "tool", "result", "notice" or "done"; for an app that says 3, also
    /// "thinking" and "route".
    pub kind: String,
    pub text: String,
    pub error: bool,
    // The rest only for an app that says 3, and left out when empty.
    /// A tool call and its result share one. A tool entry that has it can be opened
    /// ([`Msg::Step`]).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// Lines a file edit adds and removes.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub added: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub removed: u32,
    /// A call made inside a subagent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sub: bool,
    /// When a `you` entry was sent (unix seconds), which a rewind names.
    #[serde(default, skip_serializing_if = "is_zero_time")]
    pub ts: i64,
}

fn is_zero_time(n: &i64) -> bool {
    *n == 0
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Msg {
    Ping { n: u64 },
    Pong { n: u64 },
    /// phone → routee: whether the phone is unlocked. Approving and starting turns need `true`.
    LockState { unlocked: bool },
    /// phone → routee: the user tapped "I've looked" on the screen for this approval. routee
    /// won't accept a yes to a flagged approval until this arrives, and the phone must be
    /// unlocked.
    Seen { request_id: String },
    /// routee → phone: an approval was answered (on the phone, at the PC, or it timed out); clear
    /// it from the screen.
    ApprovalResolved { request_id: String },

    // ---- remote control ----
    /// phone → routee: what the app understands. routee sends the messages added after the
    /// first release (`Catalog` on) only to an app that says 2 or more.
    Hello { app: u32 },
    /// routee → phone: the models turned on, sent with the lists.
    /// `commands`: the slash commands the app may offer, each starting with `/`.
    Catalog {
        models: Vec<ModelItem>,
        #[serde(default)]
        commands: Vec<String>,
        /// What routee understands of the app's messages (3: queue, mark, search, side chats).
        /// 0 from a routee too old to say.
        #[serde(default)]
        pc: u32,
    },
    /// phone → routee: the app is open (`on`) and wants [`Msg::Sessions`] and [`Msg::Pending`]
    /// as they change, or is going to the background.
    Subscribe { on: bool },
    /// routee → phone: every session, newest first, and the folders a new one can start in.
    Sessions { items: Vec<SessionItem>, folders: Vec<String> },
    /// routee → phone: every approval waiting.
    Pending { items: Vec<PendingItem> },
    /// phone → routee: send this session's transcript, then its new entries; None stops.
    Watch { session_id: Option<String> },
    /// routee → phone: entries of the watched session. `reset` replaces what's shown; otherwise
    /// they're added at the end.
    Transcript { session_id: String, entries: Vec<EntryItem>, reset: bool },
    /// phone → routee: the entries before number `before`, to scroll back.
    Older { session_id: String, before: u64 },
    /// routee → phone: the answer, to go in front. Empty: there is nothing earlier.
    Earlier { session_id: String, entries: Vec<EntryItem> },
    /// routee → phone: the end of the watched session's reply that is still being written; the
    /// whole of it each time, empty once its entry has arrived.
    Live { session_id: String, text: String },
    /// phone → routee: pin or put away a chat. Needs the phone unlocked.
    Mark { req: u64, session_id: String, pinned: bool, archived: bool },
    /// phone → routee: the chats whose prompts or replies hold `query`.
    Search { req: u64, query: String },
    /// routee → phone: the answer, best first.
    Found { req: u64, ids: Vec<String> },
    /// routee → phone: what waits behind the running turn of the watched chat, and prompts
    /// that were taken off the queue unrun.
    Queue { session_id: String, items: Vec<String>, returned: Vec<String> },
    /// routee → phone: the usage rings, sent to an app that says 6 or more, whenever they change.
    /// Empty: nothing to show.
    Usage { tabs: Vec<UsageTab> },
    /// routee → phone: output tokens per day for each account or API, sent with the usage rings.
    Tokens { sources: Vec<TokenSource> },
    /// phone → routee: take the queued prompt at `index` off. Needs no unlock.
    Unqueue { req: u64, session_id: String, index: u32 },
    /// phone → routee: open the read-only side chat of a chat (the answer names it), or clear it.
    /// Needs the phone unlocked.
    Side { req: u64, session_id: String, open: bool },
    /// phone → routee: the pages and documents of a chat. Read only; needs an app that says 5.
    Artifacts { req: u64, session_id: String },
    /// routee → phone: the answer, newest first. `state`: "ok" or "gone".
    ArtifactList { req: u64, session_id: String, state: String, items: Vec<ArtifactItem> },
    /// phone → routee: one of them, by the id [`Msg::ArtifactList`] gave.
    ArtifactGet { req: u64, session_id: String, id: String },
    /// routee → phone: what comes next. `state`: "ok", "gone", "outside", "too_big" or "error"
    /// (then `message` says why). On "ok", `parts` [`Msg::ArtifactPart`]s of the same `req` follow in
    /// order. `trusted`: false when the chat's folder isn't trusted, so the app shows the code only.
    ArtifactHead { req: u64, state: String, message: String, kind: String, name: String, parts: u32, trusted: bool },
    /// routee → phone: the next bytes of the artifact (at most [`UPLOAD_CHUNK`]), base64.
    ArtifactPart { req: u64, part: u32, data: String },
    /// phone → routee: what differs from the remote in a chat's folder. Read only, and only
    /// where the desktop would look (a trusted folder).
    Changes { req: u64, session_id: String },
    /// routee → phone: the answer. `state`: "ok", "gone", "no_folder", "untrusted",
    /// "untrusted_repo", "no_git", "not_repo" or "error"; `base`: what it is compared with.
    ChangesResult { req: u64, session_id: String, state: String, message: String, base: String, files: Vec<ChangeItem>, more: u32 },
    /// routee → phone: the prompts of the watched chat whose files can be rewound too (a
    /// checkpoint exists and the folder is trusted).
    Checkpoints { session_id: String, entries: Vec<u64> },
    /// phone → routee: rewind a chat to before the prompt at `entry`, sent at `ts`: its
    /// conversation, its files, or both. Needs the phone unlocked.
    Rewind { req: u64, session_id: String, entry: u64, ts: i64, conversation: bool, code: bool },
    /// phone → routee: a file to send with a prompt is coming: its name (only its last part is
    /// used) and size in bytes. Needs the phone unlocked. Answered by
    /// [`Msg::UploadReady`], or `Done` when refused.
    UploadStart { req: u64, name: String, size: u64 },
    /// routee → phone: send the file's bytes in [`Msg::UploadChunk`]s under this id.
    UploadReady { req: u64, id: String },
    /// phone → routee: the next bytes (at most [`UPLOAD_CHUNK`]), base64. A failure is answered
    /// by `Done` with the request of `UploadStart`.
    UploadChunk { req: u64, id: String, data: String },
    /// phone → routee: that was all of it. Answered by `Done`; the id then goes in `SendPrompt`.
    UploadEnd { req: u64, id: String },
    /// phone → routee: forget an upload (and delete it).
    UploadDrop { id: String },
    /// phone → routee: the tool step at entry `n` of the watched session.
    Step { session_id: String, n: u64 },
    /// routee → phone: its input, the change it makes (lines starting `-` or `+`) and what came
    /// back, each clipped. `running`: no result yet.
    StepDetail { session_id: String, n: u64, input: String, diff: String, output: String, error: bool, running: bool },
    /// routee → phone: something to put in a notification. Never rings and never answers.
    Notify { reason: NotifyReason, session_id: String, title: String },
    /// routee → phone: that session's notification is out of date.
    Clear { session_id: String },
    /// phone → routee: start a turn. `mode` is plan, default, accept-edits or auto. Needs the
    /// phone unlocked.
    /// `model` is a [`ModelItem`] id and `effort` one of its efforts; None lets routee route.
    SendPrompt {
        req: u64,
        session_id: String,
        text: String,
        mode: String,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        effort: Option<String>,
        /// Ids of finished uploads to send with it ([`Msg::UploadStart`]).
        #[serde(default)]
        attachments: Vec<String>,
    },
    /// phone → routee: say the route picked for a turn should have been `higher` or `lower`
    /// (the desktop's Higher and Lower buttons). `route_id` is the `id` of the turn's `route`
    /// entry. Needs the phone unlocked and an app that sees pc level 6; answered with [`Msg::Done`].
    RouteVote { req: u64, session_id: String, route_id: String, direction: String },
    /// phone → routee: what route the draft `text` would get, without sending it. Answered
    /// with [`Msg::RouteEstimated`], or a failed [`Msg::Done`]. `session_id` None is a new chat.
    /// routee only guesses locally (no judge call), so it is cheap enough to ask while typing.
    RouteEstimate {
        req: u64,
        session_id: Option<String>,
        text: String,
        mode: String,
        #[serde(default)]
        model: Option<String>,
        #[serde(default)]
        effort: Option<String>,
    },
    /// routee → phone: the answer to [`Msg::RouteEstimate`]. `label` is the line to show, the
    /// same one the desktop shows ("Estimate: Opus · high · ~$0.012"); `cost_usd` is None when
    /// the model isn't billed per token.
    RouteEstimated { req: u64, label: String, alias: String, effort: String, cost_usd: Option<f64> },
    /// phone → routee: stop a session's running turn.
    StopTurn { req: u64, session_id: String },
    /// phone → routee: start a session in one of the offered folders. Needs the phone unlocked.
    NewSession { req: u64, folder: String },
    /// phone → routee: name a session. Needs the phone unlocked.
    Rename { req: u64, session_id: String, title: String },
    /// phone → routee: delete a session that isn't running. Needs the phone unlocked.
    Delete { req: u64, session_id: String },
    /// phone → routee: answer an approval with a tap. Approving needs the phone unlocked (and
    /// [`Msg::Seen`] first for a flagged one), is only ever once, and is refused for untrusted
    /// folders. Denying always works.
    Decide { req: u64, request_id: String, allow: bool },
    /// routee → phone: every question an agent is waiting on, sent like [`Msg::Pending`] (on
    /// subscribing, so a phone that was away gets them when it's back). Only to an app that says 4.
    Questions { items: Vec<QuestionItem> },
    /// phone → routee: the answer to a question: one [`Reply`] per question, in order. None
    /// dismisses it. Answering needs the phone unlocked; dismissing always works.
    Answer { req: u64, request_id: String, replies: Option<Vec<Reply>> },
    /// routee → phone: a question was answered (here, at the PC), dismissed or timed out.
    QuestionResolved { request_id: String },
    /// routee → phone: how request `req` went. `session_id` is the session it made or used.
    Done { req: u64, ok: bool, message: String, session_id: Option<String> },
    /// routee → phone: the desktop's theme, so the phone looks the same. Colours only, as
    /// `#rrggbb`. Sent on connect and whenever the theme changes; an older phone skips it.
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

/// Whether a control message that didn't parse is still well-formed: JSON with a type tag. A
/// newer phone may send messages this routee doesn't know; those are skipped, not fatal.
pub fn is_unknown_kind(bytes: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(bytes).is_ok_and(|v| v.get("t").is_some_and(|t| t.is_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_use_a_type_tag() {
        let m = Msg::LockState { unlocked: true };
        let j = serde_json::to_string(&m).unwrap();
        assert_eq!(j, r#"{"t":"lock_state","unlocked":true}"#);
        assert_eq!(serde_json::from_str::<Msg>(&j).unwrap(), m);
        assert!(serde_json::from_str::<Msg>(r#"{"t":"rm_rf"}"#).is_err());
    }

    #[test]
    fn unknown_kinds_are_told_apart_from_garbage() {
        assert!(is_unknown_kind(br#"{"t":"from_the_future","x":1}"#));
        assert!(!is_unknown_kind(b"not json"));
        assert!(!is_unknown_kind(br#"{"x":1}"#));
        let m = Msg::Watch { session_id: None };
        assert_eq!(serde_json::to_string(&m).unwrap(), r#"{"t":"watch","session_id":null}"#);
        let m = Msg::Subscribe { on: true };
        assert_eq!(serde_json::from_str::<Msg>(r#"{"t":"subscribe","on":true}"#).unwrap(), m);
    }

    #[test]
    fn a_list_from_an_older_routee_still_parses() {
        let j = r#"{"id":"s1","title":"t","folder":"f","cwd":"c","busy":false,"trusted":true,"updated":0,"job":false}"#;
        let s: SessionItem = serde_json::from_str(j).unwrap();
        assert_eq!((s.project.as_str(), s.status.as_str()), ("", ""));
    }

    #[test]
    fn a_plain_entry_is_sent_as_before_and_steps_round_trip() {
        let e = EntryItem { n: 1, kind: "you".into(), text: "hi".into(), ..Default::default() };
        let j = r#"{"n":1,"kind":"you","text":"hi","error":false}"#;
        assert_eq!(serde_json::to_string(&e).unwrap(), j);
        assert_eq!(serde_json::from_str::<EntryItem>(j).unwrap(), e);
        for m in [
            Msg::Step { session_id: "s".into(), n: 3 },
            Msg::Checkpoints { session_id: "s".into(), entries: vec![2, 5] },
            Msg::UploadStart { req: 1, name: "a.png".into(), size: 9 },
            Msg::UploadReady { req: 1, id: "ab".into() },
            Msg::UploadChunk { req: 1, id: "ab".into(), data: b64_encode(b"hi") },
            Msg::UploadEnd { req: 1, id: "ab".into() },
            Msg::UploadDrop { id: "ab".into() },
            Msg::Artifacts { req: 3, session_id: "s".into() },
            Msg::ArtifactList { req: 3, session_id: "s".into(), state: "ok".into(), items: vec![ArtifactItem { id: "4:0".into(), kind: "html".into(), name: "Page".into() }] },
            Msg::ArtifactGet { req: 4, session_id: "s".into(), id: "4:0".into() },
            Msg::ArtifactHead { req: 4, state: "ok".into(), message: String::new(), kind: "html".into(), name: "Page".into(), parts: 2, trusted: true },
            Msg::ArtifactPart { req: 4, part: 1, data: b64_encode(b"<p>") },
            Msg::Changes { req: 2, session_id: "s".into() },
            Msg::ChangesResult { req: 2, session_id: "s".into(), state: "ok".into(), message: String::new(), base: "origin/main".into(), files: vec![ChangeItem { path: "a".into(), kind: "new".into(), add: 1, del: 0, note: String::new(), diff: "+ x".into() }], more: 0 },
            Msg::Rewind { req: 1, session_id: "s".into(), entry: 2, ts: 99, conversation: true, code: false },
            Msg::RouteVote { req: 1, session_id: "s".into(), route_id: "r1".into(), direction: "higher".into() },
            Msg::RouteEstimate { req: 2, session_id: None, text: "fix it".into(), mode: "auto".into(), model: None, effort: Some("high".into()) },
            Msg::RouteEstimated { req: 2, label: "Estimate: Opus · high".into(), alias: "Opus".into(), effort: "high".into(), cost_usd: None },
            Msg::StepDetail { session_id: "s".into(), n: 3, input: "ls".into(), diff: String::new(), output: "a".into(), error: false, running: true },
        ] {
            assert_eq!(serde_json::from_str::<Msg>(&serde_json::to_string(&m).unwrap()).unwrap(), m);
        }
    }

    #[test]
    fn route_votes_and_previews_have_a_stable_wire_shape() {
        let vote = Msg::RouteVote { req: 1, session_id: "s".into(), route_id: "r".into(), direction: "lower".into() };
        assert_eq!(serde_json::to_string(&vote).unwrap(), r#"{"t":"route_vote","req":1,"session_id":"s","route_id":"r","direction":"lower"}"#);
        // model and effort may be left out, as in SendPrompt.
        let ask: Msg = serde_json::from_str(r#"{"t":"route_estimate","req":2,"session_id":null,"text":"hi","mode":"auto"}"#).unwrap();
        assert_eq!(ask, Msg::RouteEstimate { req: 2, session_id: None, text: "hi".into(), mode: "auto".into(), model: None, effort: None });
    }

    fn theme() -> Msg {
        Msg::Theme {
            name: "nothing".into(), bg: "#000000".into(), surface: "#111111".into(), border: "#222222".into(),
            fg: "#ffffff".into(), dim: "#8a8a8a".into(), accent: "#d71921".into(), accent2: "#ffffff".into(),
            ok: "#4caf50".into(), warn: "#f5a623".into(), err: "#d71921".into(),
        }
    }

    #[test]
    fn upload_chunks_decode_only_when_whole_and_small() {
        let bytes = vec![7u8; UPLOAD_CHUNK];
        assert_eq!(b64_decode(&b64_encode(&bytes)), Some(bytes));
        assert_eq!(b64_decode(&b64_encode(&vec![7u8; UPLOAD_CHUNK + 1])), None);
        assert_eq!(b64_decode("not base64!"), None);
        assert_eq!(b64_decode(&"A".repeat(1_000_000)), None);
        assert_eq!(b64_decode(""), Some(vec![]));
    }

    #[test]
    fn theme_round_trips() {
        let j = serde_json::to_string(&theme()).unwrap();
        assert!(j.starts_with(r#"{"t":"theme","name":"nothing""#), "{j}");
        assert_eq!(serde_json::from_str::<Msg>(&j).unwrap(), theme());
    }

    #[test]
    fn usage_round_trips() {
        let ring = RingItem { label: "Spend today".into(), pct: None, text: "$2.00".into(), reset: 0, tone: "ok".into() };
        let m = Msg::Usage { tabs: vec![UsageTab { name: "work".into(), active: true, rings: vec![ring] }] };
        let j = serde_json::to_string(&m).unwrap();
        assert!(j.starts_with(r#"{"t":"usage","tabs":[{"name":"work","active":true,"rings":[{"label":"Spend today""#), "{j}");
        assert_eq!(serde_json::from_str::<Msg>(&j).unwrap(), m);
    }

    #[test]
    fn tokens_round_trip() {
        let m = Msg::Tokens { sources: vec![TokenSource { name: "work".into(), days: vec![TokenDay { day: "2026-12-12".into(), tokens: 9 }] }] };
        let j = serde_json::to_string(&m).unwrap();
        assert!(j.starts_with(r#"{"t":"tokens","sources":[{"name":"work","days":[{"day":"2026-12-12","tokens":9}"#), "{j}");
        assert_eq!(serde_json::from_str::<Msg>(&j).unwrap(), m);
    }

    #[test]
    fn questions_and_answers_round_trip() {
        let qs: Vec<Question> = serde_json::from_value(serde_json::json!([
            {"question": "Which one?", "header": "Pick", "multiSelect": false, "options": [{"label": "A", "description": "first"}, {"label": "B"}]}
        ]))
        .unwrap();
        let m = Msg::Questions { items: vec![QuestionItem { request_id: "q1".into(), session_id: "s".into(), session_title: "t".into(), questions: qs, expires: 9 }] };
        let j = serde_json::to_string(&m).unwrap();
        assert!(j.starts_with(r#"{"t":"questions","items":[{"request_id":"q1""#), "{j}");
        assert!(j.contains(r#""multiSelect":false"#), "{j}");
        assert_eq!(serde_json::from_str::<Msg>(&j).unwrap(), m);
        for m in [
            Msg::Answer { req: 2, request_id: "q1".into(), replies: Some(vec![Reply { selected: vec!["A".into()], text: String::new() }]) },
            Msg::Answer { req: 3, request_id: "q1".into(), replies: None },
            Msg::QuestionResolved { request_id: "q1".into() },
            Msg::Notify { reason: NotifyReason::Question, session_id: "s".into(), title: "t".into() },
        ] {
            assert_eq!(serde_json::from_str::<Msg>(&serde_json::to_string(&m).unwrap()).unwrap(), m);
        }
        assert_eq!(serde_json::to_string(&Msg::Answer { req: 3, request_id: "q".into(), replies: None }).unwrap(), r#"{"t":"answer","req":3,"request_id":"q","replies":null}"#);
        // An app that predates questions skips them rather than dropping the link.
        assert!(is_unknown_kind(j.as_bytes()));
    }

    #[test]
    fn a_phone_that_predates_themes_skips_the_message() {
        // An older decoder fails to parse the new kind but sees a well-formed message to skip.
        assert!(is_unknown_kind(br##"{"t":"theme","name":"x","bg":"#000000"}"##));
    }
}
