//! Remote control from the phone app.
//!
//! The app lists sessions and approvals, shows a session's transcript, and sends prompts,
//! stops, new sessions and approval taps. Every rule is checked here, in routee, whatever the
//! app claims:
//! - Sending a prompt, starting, renaming or deleting a session and approving need the phone
//!   unlocked. Stopping and denying always work. A running session can't be deleted.
//! - A prompt goes only to a session routee listed, in a known mode, and isn't too long. The
//!   mode is mapped to the engine's ("default" asks for every change), and untrusted folders
//!   still run read-only in plan mode (the engine sees to that).
//! - A new session starts only in a folder routee offered.
//! - An approval is answered only while it's waiting, only once (never "always allow"), never
//!   approved for an untrusted folder, and a flagged one only after the app showed its full
//!   detail (`Seen`). One tap is enough while unlocked: the user chose that over a fingerprint.
//!
//! This module never touches the engine itself: [`Desk`] does, so every rule is tested directly.

use crate::router::Effort;
use crate::store::{clip, Entry};
use routee_phone_core::proto::{EntryItem, ModelItem, Msg, PendingItem, SessionItem};
use routee_phone_core::question::Reply;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// What came of asking the engine to answer an approval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolved {
    Done,
    /// It wasn't waiting any more (answered at the PC, or timed out).
    Gone,
    /// routee won't take this answer from a phone; the reason is shown to the user.
    Refused(&'static str),
}

/// The engine's name for a mode from the app. "default" is "manual" there: every change and
/// command asks first.
pub fn engine_mode(mode: &str) -> &str {
    if mode == "default" { "manual" } else { mode }
}

/// The last part of a folder path, for showing.
pub fn folder_of(cwd: &str) -> String {
    std::path::Path::new(cwd.trim_end_matches(['/', '\\'])).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Longest name the app may give a session, in characters.
const MAX_TITLE: usize = 120;
/// Longest prompt the app may send, in characters.
pub const MAX_PROMPT: usize = 16_000;
/// Most entries sent when the app opens a session.
pub const TRANSCRIPT_LAST: usize = 60;
/// Most text of one entry, in characters, by kind.
const REPLY_CHARS: usize = 20_000;
const USER_CHARS: usize = 8_000;
const RESULT_CHARS: usize = 600;
const LINE_CHARS: usize = 300;
/// Most bytes of entry text, as sent, in one message: well under the 256 KiB frame limit, so a
/// transcript never holds up call audio on the same link for long.
const MESSAGE_BYTES: usize = 120_000;
const THINKING_CHARS: usize = 8_000;
/// Most of a step sent when it's opened, in characters. At six bytes each at worst, the three
/// together stay within [`MESSAGE_BYTES`].
const STEP_INPUT_CHARS: usize = 4_000;
const STEP_DIFF_CHARS: usize = 8_000;
const STEP_OUTPUT_CHARS: usize = 8_000;
const STEP_DIFF_LINES: usize = 200;
/// Most of an unfinished reply sent as it's written, in characters. It's resent whole.
pub const LIVE_CHARS: usize = 8_000;

pub fn live_tail(text: &str) -> String {
    match text.char_indices().rev().nth(LIVE_CHARS - 1) {
        Some((i, _)) if i > 0 => format!("…{}", &text[i..]),
        _ => text.to_string(),
    }
}

/// routee's side, for the rules here.
pub trait Desk {
    fn sessions(&self) -> Vec<SessionItem>;
    fn folders(&self) -> Vec<String>;
    fn pending(&self) -> Vec<PendingItem>;
    /// The models turned on.
    fn models(&self) -> Vec<ModelItem>;
    /// Starts a session; returns its id.
    fn new_session(&mut self, cwd: &str) -> Result<String, String>;
    /// `mode` is the engine's name for it.
    /// `files`: paths of uploads to send with it, which the turn removes when it is over.
    fn send(&mut self, session_id: &str, text: &str, mode: &str, model: Option<&str>, effort: Option<Effort>, files: &[String]) -> Result<(), String>;
    fn stop(&mut self, session_id: &str);
    fn rename(&mut self, session_id: &str, title: &str) -> Result<(), String>;
    fn delete(&mut self, session_id: &str) -> Result<(), String>;
    fn decide(&mut self, request_id: &str, allow: bool) -> Resolved;
    /// The session of a question still waiting.
    fn question_session(&self, request_id: &str) -> Option<String>;
    /// Answers a question (None dismisses it). Err says why the replies weren't taken.
    fn answer_question(&mut self, request_id: &str, replies: Option<&[Reply]>) -> Result<(), String>;
    /// Puts a prompt behind the chat's running turn.
    fn queue(&mut self, session_id: &str, text: &str, mode: &str, model: Option<&str>, effort: Option<Effort>) -> Result<(), String>;
    /// Takes the queued prompt at `index` off; false when there is none.
    fn unqueue(&mut self, session_id: &str, index: usize) -> bool;
    fn mark(&mut self, session_id: &str, pinned: bool, archived: bool) -> Result<(), String>;
    /// The chats whose prompts or replies hold `query`, best first.
    fn search(&self, query: &str) -> Vec<String>;
    /// The side chat beside a chat, as a session item: it isn't in [`Desk::sessions`].
    fn side_item(&self, session_id: &str) -> Option<SessionItem>;
    /// Opens (returning its id) or clears (returning nothing) the side chat of `parent`.
    fn side(&mut self, parent: &str, open: bool) -> Result<String, String>;
    /// Records a vote that the route of a turn (`route_id`) should have been `higher` or `lower`.
    /// Err says why it wasn't taken (the route isn't in that chat).
    fn route_vote(&mut self, session_id: &str, route_id: &str, direction: &str) -> Result<(), String>;
}

/// What this routee understands of the app's messages, told to it in `Catalog`: 3 adds
/// queueing, pinning, searching and side chats; 4 adds rewind, changes and attachments; 5 adds artifacts;
/// 6 adds route votes, route previews and the route id on `route` entries.
pub const PC_LEVEL: u32 = 6;

/// A draft the phone wants a route preview of.
#[derive(Debug, PartialEq, Eq)]
pub struct EstimateAsk {
    pub session_id: Option<String>,
    pub text: String,
    pub mode: String,
    pub model: Option<String>,
    pub effort: Option<Effort>,
}

/// Whether a route preview may go to the engine, or the `Done` that refuses it. A preview only
/// guesses locally and sends nothing, so it works on a locked phone.
pub fn estimate_check(m: &Msg, desk: &dyn Desk) -> Option<Result<EstimateAsk, Msg>> {
    let Msg::RouteEstimate { req, session_id, text, mode, model, effort } = m else { return None };
    let no = |why: &str| Some(Err(done(*req, false, why, None)));
    let text = text.trim();
    if text.is_empty() {
        return no("There's nothing to estimate.");
    }
    if text.chars().count() > MAX_PROMPT {
        return no("That's too long to send from the phone.");
    }
    let Some(mode) = MODES.iter().find(|x| **x == mode.as_str()) else { return no("That isn't a mode routee knows.") };
    if let Some(id) = session_id {
        if !desk.sessions().iter().any(|s| &s.id == id) && desk.side_item(id).is_none() {
            return no("That chat is gone.");
        }
    }
    let picked = match model {
        Some(id) => match desk.models().into_iter().find(|m| &m.id == id) {
            Some(m) => Some(m),
            None => return no("That model isn't available any more."),
        },
        None => None,
    };
    let effort = match effort {
        Some(e) => match Effort::parse(e).filter(|_| picked.as_ref().is_none_or(|m| m.efforts.contains(e))) {
            Some(e) => Some(e),
            None => return no("That model has no such effort."),
        },
        None => None,
    };
    Some(Ok(EstimateAsk { session_id: session_id.clone(), text: text.into(), mode: engine_mode(mode).into(), model: model.clone(), effort }))
}

/// The answer to a preview: the route picked and its label.
pub fn estimate_msg(req: u64, alias: &str, effort: Effort, cost_usd: Option<f64>) -> Msg {
    Msg::RouteEstimated { req, label: crate::router::estimate_label(alias, effort.as_str(), cost_usd), alias: alias.into(), effort: effort.as_str().into(), cost_usd }
}

/// A rewind the phone may ask the engine for.
#[derive(Debug, PartialEq, Eq)]
pub struct Rewind {
    pub session_id: String,
    pub entry: usize,
    pub ts: i64,
    pub conversation: bool,
    pub code: bool,
}

/// Whether a rewind request may go to the engine, or the `Done` that refuses it. The engine
/// still checks the message, the checkpoint and the folder's trust, and its words reach the app.
pub fn rewind_check(m: &Msg, phone: &Phone, desk: &dyn Desk) -> Option<Result<Rewind, Msg>> {
    let Msg::Rewind { req, session_id, entry, ts, conversation, code } = m else { return None };
    let no = |why: &str, id: Option<String>| Some(Err(done(*req, false, why, id)));
    if !phone.unlocked {
        return no("Unlock your phone first.", None);
    }
    if !(*conversation || *code) {
        return no("Pick what to rewind.", None);
    }
    let Some(s) = desk.sessions().into_iter().find(|s| &s.id == session_id) else {
        return no("That chat is gone.", None);
    };
    if s.busy {
        return no("That chat is still working. Stop it first.", Some(s.id));
    }
    Some(Ok(Rewind { session_id: s.id, entry: *entry as usize, ts: *ts, conversation: *conversation, code: *code }))
}

const CHANGE_FILES: usize = 30;
/// Characters of changed lines in one answer, and in one line: at six bytes each at worst, the
/// answer stays within [`MESSAGE_BYTES`].
const CHANGE_CHARS: usize = 20_000;
const CHANGE_LINE_CHARS: usize = 200;

/// The chat whose folder `Changes` asks about, or the answer that refuses it.
pub fn changes_check(m: &Msg, desk: &dyn Desk) -> Option<Result<String, Msg>> {
    let Msg::Changes { req, session_id } = m else { return None };
    Some(match desk.sessions().into_iter().find(|s| &s.id == session_id) {
        Some(s) => Ok(s.cwd),
        None => Err(Msg::ChangesResult {
            req: *req,
            session_id: session_id.clone(),
            state: "gone".into(),
            message: "That chat is gone.".into(),
            base: String::new(),
            files: vec![],
            more: 0,
        }),
    })
}

/// The desktop's view of a folder as one message: the first files, the changed lines of them
/// cut to fit.
pub fn changes_msg(req: u64, session_id: &str, view: crate::gitview::GitView) -> Msg {
    let mut room = CHANGE_CHARS;
    let more = view.more + view.files.len().saturating_sub(CHANGE_FILES);
    let files = view
        .files
        .into_iter()
        .take(CHANGE_FILES)
        .map(|f| {
            let mut diff = String::new();
            let mut clipped = false;
            'hunks: for (i, hunk) in f.hunks.iter().enumerate() {
                if i > 0 {
                    diff.push_str("…\n");
                }
                for l in hunk {
                    let text = crate::seal::redact(&clip(&l.text, CHANGE_LINE_CHARS));
                    let row = format!("{} {}\n", if l.add { '+' } else { '-' }, text);
                    let cost = row.chars().count();
                    if cost > room {
                        clipped = true;
                        break 'hunks;
                    }
                    room -= cost;
                    diff.push_str(&row);
                }
            }
            let note = match (f.note, clipped) {
                (Some(n), _) => n.to_string(),
                (None, true) => "clipped".to_string(),
                (None, false) => String::new(),
            };
            routee_phone_core::proto::ChangeItem {
                path: clip(&f.path, LINE_CHARS),
                kind: f.kind.to_string(),
                add: f.add as u32,
                del: f.del as u32,
                note,
                diff: diff.trim_end().to_string(),
            }
        })
        .collect();
    Msg::ChangesResult { req, session_id: session_id.into(), state: view.state.into(), message: clip(&view.message, LINE_CHARS), base: clip(&view.base, LINE_CHARS), files, more: more as u32 }
}

/// Most chats a search answers with, and the longest query.
const SEARCH_HITS: usize = 100;
const MAX_QUERY: usize = 200;

/// The chats list as an app sees it: below 3, no archived chats and no pins; from 3, all of
/// it, flagged, in the order routee made (the app sets pinned and archived ones apart).
pub fn list_for_app(mut list: Vec<SessionItem>, app: u32) -> Vec<SessionItem> {
    if app < 3 {
        list.retain(|s| !s.archived);
        list.iter_mut().for_each(|s| s.pinned = false);
    }
    list
}

/// One spelling per folder, as `folderKey` in `src/projects.ts`: Windows paths don't care about
/// case, others do.
fn folder_key(cwd: &str) -> String {
    let p = cwd.replace('\\', "/");
    let trimmed = p.trim_end_matches('/');
    let p = if trimmed.is_empty() || trimmed.ends_with(':') { p.as_str() } else { trimmed };
    let windows = p.starts_with("//") || matches!(p.as_bytes(), [d, b':', ..] if d.is_ascii_alphabetic());
    if windows {
        p.to_lowercase()
    } else {
        p.to_string()
    }
}

/// Names each chat's project and puts one project's chats together, newest project first and
/// chats without a folder last: `groupByProject` in `src/projects.ts`. `list` is newest first.
pub fn by_project(list: Vec<SessionItem>) -> Vec<SessionItem> {
    let mut groups: Vec<(String, Vec<SessionItem>)> = vec![];
    for s in list {
        let key = if s.cwd.is_empty() { String::new() } else { folder_key(&s.cwd) };
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push(s),
            None => groups.push((key, vec![s])),
        }
    }
    groups.sort_by_key(|g| g.0.is_empty());
    let parts = |cwd: &str| cwd.split(['/', '\\']).filter(|p| !p.is_empty()).map(String::from).collect::<Vec<_>>();
    let names: Vec<(String, Option<String>)> = groups
        .iter()
        .map(|(key, chats)| {
            let mut p = parts(&chats[0].cwd);
            if key.is_empty() {
                return ("No folder".into(), None);
            }
            let name = p.pop().unwrap_or_else(|| chats[0].cwd.clone());
            (name, p.pop())
        })
        .collect();
    let mut count: HashMap<&str, usize> = HashMap::new();
    for (name, _) in &names {
        *count.entry(name).or_default() += 1;
    }
    let mut out = vec![];
    for ((_, chats), (name, parent)) in groups.into_iter().zip(&names) {
        let heading = match parent {
            Some(parent) if count[name.as_str()] > 1 => format!("{name} · {parent}"),
            _ => name.clone(),
        };
        out.extend(chats.into_iter().map(|s| SessionItem { project: heading.clone(), ..s }));
    }
    out
}

/// Away from the PC this long, you want to hear about it on the phone.
const AWAY: Duration = Duration::from_secs(60);

/// Whether to notify the app: for a turn it started, or when you aren't at the PC. `idle` is the
/// time since the last input there, None when it can't be told.
pub fn should_notify(from_phone: bool, idle: Option<Duration>) -> bool {
    from_phone || idle.is_none_or(|d| d >= AWAY)
}

/// What the phone has shown about itself.
pub struct Phone<'a> {
    /// What the app said it understands (`Hello`).
    pub app: u32,
    /// The finished uploads of this phone: id to where routee keeps the file.
    pub files: &'a HashMap<String, String>,
    pub unlocked: bool,
    pub seen: &'a HashSet<String>,
}

/// "default" is the name older phone apps send for manual; it stays accepted.
const MODES: &[&str] = &["manual", "plan", "default", "accept-edits", "auto"];

fn done(req: u64, ok: bool, message: &str, session_id: Option<String>) -> Msg {
    Msg::Done { req, ok, message: message.into(), session_id }
}

/// Acts on a request from the app. None for messages that aren't requests.
pub fn handle(m: &Msg, phone: &Phone, desk: &mut dyn Desk) -> Option<Msg> {
    Some(match m {
        Msg::SendPrompt { req, session_id, text, mode, model, effort, attachments } => {
            let req = *req;
            let text = text.trim();
            if !phone.unlocked {
                return Some(done(req, false, "Unlock your phone first.", None));
            }
            if text.is_empty() {
                return Some(done(req, false, "There's nothing to send.", None));
            }
            if text.chars().count() > MAX_PROMPT {
                return Some(done(req, false, "That's too long to send from the phone.", None));
            }
            let Some(mode) = MODES.iter().find(|m| **m == mode.as_str()) else {
                return Some(done(req, false, "That isn't a mode routee knows.", None));
            };
            let found = desk.sessions().into_iter().find(|s| &s.id == session_id);
            // A side chat is no list item, but it takes prompts.
            let found = found.or_else(|| desk.side_item(session_id).filter(|_| phone.app >= 3));
            let Some(s) = found else {
                return Some(done(req, false, "That chat is gone.", None));
            };
            if s.busy && phone.app < 3 {
                return Some(done(req, false, "That chat is still working. Stop it first.", Some(s.id)));
            }
            let mut files = vec![];
            for id in attachments {
                match phone.files.get(id) {
                    Some(path) => files.push(path.clone()),
                    None => return Some(done(req, false, "A file you attached isn't ready. Attach it again.", Some(s.id))),
                }
            }
            if !files.is_empty() && s.busy {
                return Some(done(req, false, "Files go with a prompt that runs now. Wait for this turn to finish.", Some(s.id)));
            }
            // The engine would quietly route around a model it can't find, so say so instead.
            let picked = match model {
                Some(id) => match desk.models().into_iter().find(|m| &m.id == id) {
                    Some(m) => Some(m),
                    None => return Some(done(req, false, "That model isn't available any more.", Some(s.id))),
                },
                None => None,
            };
            let effort = match effort {
                Some(e) => match Effort::parse(e).filter(|_| picked.as_ref().is_none_or(|m| m.efforts.contains(e))) {
                    Some(e) => Some(e),
                    None => return Some(done(req, false, "That model has no such effort.", Some(s.id))),
                },
                None => None,
            };
            if s.busy {
                return Some(match desk.queue(&s.id, text, engine_mode(mode), model.as_deref(), effort) {
                    Ok(()) => done(req, true, "Queued. It runs when this turn is done.", Some(s.id)),
                    Err(e) => done(req, false, &e, Some(s.id)),
                });
            }
            match desk.send(&s.id, text, engine_mode(mode), model.as_deref(), effort, &files) {
                Ok(()) => done(req, true, if s.trusted { "Sent." } else { "Sent. This folder isn't trusted, so it runs read-only in plan mode." }, Some(s.id)),
                Err(e) => done(req, false, &e, Some(s.id)),
            }
        }
        Msg::RouteVote { req, session_id, route_id, direction } => {
            let req = *req;
            if !phone.unlocked {
                return Some(done(req, false, "Unlock your phone first.", None));
            }
            if !matches!(direction.as_str(), "higher" | "lower") {
                return Some(done(req, false, "Pick higher or lower.", None));
            }
            let Some(s) = desk.sessions().into_iter().find(|s| &s.id == session_id).or_else(|| desk.side_item(session_id)) else {
                return Some(done(req, false, "That chat is gone.", None));
            };
            match desk.route_vote(&s.id, route_id, direction) {
                Ok(()) => done(req, true, "Noted.", Some(s.id)),
                Err(e) => done(req, false, &e, Some(s.id)),
            }
        }
        Msg::StopTurn { req, session_id } => match desk.sessions().into_iter().find(|s| &s.id == session_id && s.busy) {
            Some(s) => {
                desk.stop(&s.id);
                done(*req, true, "Stopped.", Some(s.id))
            }
            None => done(*req, false, "Nothing is running there.", None),
        },
        Msg::NewSession { req, folder } => {
            if !phone.unlocked {
                return Some(done(*req, false, "Unlock your phone first.", None));
            }
            if !desk.folders().iter().any(|f| f == folder) {
                return Some(done(*req, false, "New folders are added at the PC.", None));
            }
            match desk.new_session(folder) {
                Ok(id) => done(*req, true, "New chat.", Some(id)),
                Err(e) => done(*req, false, &e, None),
            }
        }
        Msg::Rename { req, session_id, title } => {
            let (req, title) = (*req, title.trim());
            if !phone.unlocked {
                return Some(done(req, false, "Unlock your phone first.", None));
            }
            let Some(s) = desk.sessions().into_iter().find(|s| &s.id == session_id) else {
                return Some(done(req, false, "That chat is gone.", None));
            };
            if title.is_empty() {
                return Some(done(req, false, "Give it a name.", Some(s.id)));
            }
            if title.chars().count() > MAX_TITLE {
                return Some(done(req, false, "That name is too long.", Some(s.id)));
            }
            match desk.rename(&s.id, title) {
                Ok(()) => done(req, true, "Renamed.", Some(s.id)),
                Err(e) => done(req, false, &e, Some(s.id)),
            }
        }
        Msg::Delete { req, session_id } => {
            let req = *req;
            if !phone.unlocked {
                return Some(done(req, false, "Unlock your phone first.", None));
            }
            let Some(s) = desk.sessions().into_iter().find(|s| &s.id == session_id) else {
                return Some(done(req, false, "That chat is gone.", None));
            };
            if s.busy {
                return Some(done(req, false, "That chat is still working. Stop it first.", Some(s.id)));
            }
            match desk.delete(&s.id) {
                Ok(()) => done(req, true, "Deleted.", Some(s.id)),
                Err(e) => done(req, false, &e, Some(s.id)),
            }
        }
        Msg::Mark { req, session_id, pinned, archived } => {
            let req = *req;
            if !phone.unlocked {
                return Some(done(req, false, "Unlock your phone first.", None));
            }
            let Some(s) = desk.sessions().into_iter().find(|s| &s.id == session_id) else {
                return Some(done(req, false, "That chat is gone.", None));
            };
            match desk.mark(&s.id, *pinned && !*archived, *archived) {
                Ok(()) => done(req, true, if *archived { "Put away." } else if *pinned { "Pinned." } else { "Done." }, Some(s.id)),
                Err(e) => done(req, false, &e, Some(s.id)),
            }
        }
        Msg::Search { req, query } => {
            let query = query.trim();
            let ids = if query.is_empty() || query.chars().count() > MAX_QUERY {
                vec![]
            } else {
                // Only chats the app is shown.
                let shown: HashSet<String> = list_for_app(desk.sessions(), phone.app).into_iter().map(|s| s.id).collect();
                desk.search(query).into_iter().filter(|id| shown.contains(id)).take(SEARCH_HITS).collect()
            };
            Msg::Found { req: *req, ids }
        }
        Msg::Unqueue { req, session_id, index } => {
            let req = *req;
            if !desk.sessions().iter().any(|s| &s.id == session_id) && desk.side_item(session_id).is_none() {
                return Some(done(req, false, "That chat is gone.", None));
            }
            if desk.unqueue(session_id, *index as usize) {
                done(req, true, "Taken off.", Some(session_id.clone()))
            } else {
                done(req, false, "That one has already started.", Some(session_id.clone()))
            }
        }
        Msg::Side { req, session_id, open } => {
            let req = *req;
            if !phone.unlocked {
                return Some(done(req, false, "Unlock your phone first.", None));
            }
            let Some(s) = desk.sessions().into_iter().find(|s| &s.id == session_id) else {
                return Some(done(req, false, "That chat is gone.", None));
            };
            match desk.side(&s.id, *open) {
                Ok(side) if *open => done(req, true, "Side chat.", Some(side)),
                Ok(_) => done(req, true, "Side chat cleared.", Some(s.id)),
                Err(e) => done(req, false, &e, Some(s.id)),
            }
        }
        Msg::Answer { req, request_id, replies } => {
            let req = *req;
            let Some(session_id) = desk.question_session(request_id) else {
                return Some(done(req, false, "That question isn't waiting any more.", None));
            };
            // An answer is input to the agent, like a prompt; closing it always works.
            if replies.is_some() && !phone.unlocked {
                return Some(done(req, false, "Unlock your phone to answer.", Some(session_id)));
            }
            match desk.answer_question(request_id, replies.as_deref()) {
                Ok(()) => done(req, true, if replies.is_some() { "Answered." } else { "Dismissed." }, Some(session_id)),
                Err(why) => done(req, false, &why, Some(session_id)),
            }
        }
        Msg::Decide { req, request_id, allow } => {
            let (req, allow) = (*req, *allow);
            let Some(p) = desk.pending().into_iter().find(|p| &p.request_id == request_id) else {
                return Some(done(req, false, "That isn't waiting any more.", None));
            };
            if allow && !phone.unlocked {
                return Some(done(req, false, "Unlock your phone to approve.", Some(p.session_id)));
            }
            if allow && !p.flags.is_empty() && !phone.seen.contains(request_id) {
                return Some(done(req, false, "Open it and read the details first.", Some(p.session_id)));
            }
            match desk.decide(request_id, allow) {
                Resolved::Done => done(req, true, if allow { "Approved once." } else { "Denied." }, Some(p.session_id)),
                Resolved::Gone => done(req, false, "That isn't waiting any more.", Some(p.session_id)),
                Resolved::Refused(why) => done(req, false, why, Some(p.session_id)),
            }
        }
        _ => return None,
    })
}

/// A short line for a tool call: its name and the one argument that says what it does.
fn tool_line(name: &str, input: &serde_json::Value) -> String {
    let arg = ["command", "file_path", "path", "pattern", "url", "query", "description", "prompt"]
        .iter()
        .find_map(|k| input.get(*k).and_then(|v| v.as_str()))
        .unwrap_or_default();
    let arg = arg.lines().next().unwrap_or_default();
    clip(&if arg.is_empty() { name.to_string() } else { format!("{name} · {arg}") }, LINE_CHARS)
}

/// The lines a file edit adds and removes.
struct Change<'a> {
    removed: Vec<&'a str>,
    added: Vec<&'a str>,
}

/// What a call changes, in order; empty for anything that isn't a file edit.
fn changes<'a>(name: &str, input: &'a serde_json::Value) -> Vec<Change<'a>> {
    if !matches!(name, "Edit" | "MultiEdit" | "Write") {
        return Vec::new();
    }
    let lines = |v: &'a serde_json::Value, key: &str| v.get(key).and_then(|s| s.as_str()).map(|s| s.lines().collect()).unwrap_or_default();
    let edits: Vec<&serde_json::Value> = match input.get("edits").and_then(|e| e.as_array()) {
        Some(all) => all.iter().collect(),
        None => vec![input],
    };
    edits
        .into_iter()
        .map(|e| {
            let mut added: Vec<&str> = lines(e, "new_string");
            added.extend::<Vec<&str>>(lines(e, "content"));
            Change { removed: lines(e, "old_string"), added }
        })
        .filter(|c| !c.removed.is_empty() || !c.added.is_empty())
        .collect()
}

fn tokens(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{}k", n / 1_000),
        _ => format!("{:.1}M", n as f64 / 1_000_000.0),
    }
}

/// "$0.04 · 12k in · 800 out · work", without what there is nothing to say about.
fn usage(cost: f64, input: u64, output: u64, account: Option<&str>) -> String {
    let mut parts = Vec::new();
    if cost >= 0.005 {
        parts.push(format!("${cost:.2}"));
    } else if cost > 0.0 {
        parts.push("<$0.01".to_string());
    }
    if input > 0 || output > 0 {
        parts.push(format!("{} in", tokens(input)));
        parts.push(format!("{} out", tokens(output)));
    }
    parts.extend(account.map(str::to_string));
    parts.join(" · ")
}

/// One entry for the app, or None for what it doesn't show. `app` is what it said it
/// understands: below 3 there's no thinking or routing, and no entry carries more than its text.
pub fn entry_item(n: usize, e: &Entry, app: u32) -> Option<EntryItem> {
    let new = app >= 3;
    let item = |kind: &str, text: String, error: bool| Some(EntryItem { n: n as u64, kind: kind.into(), text, error, ..Default::default() });
    match e {
        Entry::User { text, ts } => {
            let mut out = item("you", clip(text, USER_CHARS), false)?;
            if new {
                out.ts = *ts;
            }
            Some(out)
        }
        Entry::Assistant { text, .. } => {
            let mut reply = item("reply", clip(text, REPLY_CHARS), false)?;
            if new { reply.id = "stronger".into(); }
            Some(reply)
        }
        Entry::ToolUse { id, name, input, subagent } => {
            let mut out = item("tool", tool_line(name, input), false)?;
            if new {
                let changes = changes(name, input);
                out.id = id.clone();
                out.added = changes.iter().map(|c| c.added.len() as u32).sum();
                out.removed = changes.iter().map(|c| c.removed.len() as u32).sum();
                out.sub = *subagent;
            }
            Some(out)
        }
        Entry::ToolResult { tool_use_id, content, is_error } => {
            let mut out = item("result", clip(content, RESULT_CHARS), *is_error)?;
            if new {
                out.id = tool_use_id.clone();
            }
            Some(out)
        }
        Entry::Notice { level, text } => item("notice", clip(text, LINE_CHARS * 2), level == "err"),
        Entry::File { name, bytes, .. } if new => item("file", format!("{name} · {bytes} bytes"), false),
        Entry::File { .. } => None,
        Entry::Subagent { model, prompt, ok, elapsed_ms, .. } if new => {
            let first = prompt.lines().next().unwrap_or_default();
            let line = format!("Subagent · {model} · {}s · {first}", elapsed_ms / 1000);
            let mut out = item("tool", clip(&line, LINE_CHARS), !ok)?;
            // It has no id of its own; this one says it's over and can be opened.
            out.id = format!("sub-{n}");
            Some(out)
        }
        Entry::Subagent { model, output, ok, .. } => item("tool", clip(&format!("subagent {model} · {output}"), LINE_CHARS), !ok),
        Entry::Clarify { questions, .. } => {
            let mut reply = item("reply", clip(&questions.join("\n"), REPLY_CHARS), false)?;
            if new && questions.iter().any(|q| q.contains("(default: ")) { reply.id = "defaults".into(); }
            Some(reply)
        }
        Entry::TurnDone { cost_usd, input_tokens, output_tokens, account } if new => {
            item("done", usage(*cost_usd, *input_tokens, *output_tokens, account.as_deref()), false)
        }
        Entry::TurnDone { .. } => item("done", String::new(), false),
        Entry::Thinking { text, .. } if new => item("thinking", clip(text, THINKING_CHARS), false),
        Entry::Route { decision, account } if new => {
            let mut line = format!("{} · {}", decision.alias, decision.effort.as_str());
            if let Some(a) = account {
                line = format!("{line} · {a}");
            }
            let mut out = item("route", format!("{line}\n{}", clip(&decision.why, LINE_CHARS)), false)?;
            // The vote buttons name the route by it ([`Msg::RouteVote`]).
            if app >= 6 { out.id = decision.log_id.clone().unwrap_or_default(); }
            Some(out)
        }
        _ => None,
    }
}

/// Resolve on the desktop so the phone never has to replay clipped transcript text.
pub fn transcript_action(entries: &[Entry], command: &str) -> Result<String, String> {
    let Some(index) = command.strip_prefix("/routee-result ") else { return Ok(command.into()) };
    let latest = entries.iter().rposition(|e| matches!(e, Entry::User {..} | Entry::Assistant {..} | Entry::Clarify {..}));
    if let Some(i) = latest.filter(|i| Some(*i) == index.parse::<usize>().ok()) {
        match &entries[i] {
            Entry::Assistant {..} => return Ok("/stronger".into()),
            Entry::Clarify { prompt, questions } => {
                if let Some(block) = crate::router::defaults_block(questions) { return Ok(format!("/go {prompt}\n\n{block}")); }
            }
            _ => {}
        }
    }
    Err("This result is no longer current.".into())
}

#[test]
fn transcript_buttons_use_the_current_full_request() {
    let mut rows = vec![Entry::Clarify { prompt: "task".repeat(3000), questions: vec!["Target? (default: staging)".into()] }];
    assert_eq!(entry_item(0, &rows[0], 4).unwrap().id, "defaults");
    assert!(transcript_action(&rows, "/routee-result 0").unwrap().contains(&"task".repeat(3000)));
    rows.push(Entry::Assistant { text: "done".into(), provider: "x".into() });
    assert!(transcript_action(&rows, "/routee-result 0").is_err());
    assert_eq!(transcript_action(&rows, "/routee-result 1").unwrap(), "/stronger");
}

/// Secrets taken out, then cut to size: in that order, so a cut can't leave half of one.
fn shown(text: &str, chars: usize) -> String {
    clip(&crate::seal::redact(&text.replace("\r\n", "\n")), chars)
}

/// The tool step at entry `n`, for the app that has `watched` on screen.
pub fn step(watched: Option<&str>, session_id: &str, entries: &[Entry], n: u64) -> Option<Msg> {
    if watched != Some(session_id) {
        return None;
    }
    let (input, diff, output, error, running) = match entries.get(n as usize)? {
        Entry::ToolUse { id, name, input, .. } => {
            let changes = changes(name, input);
            let mut rows: Vec<String> = changes
                .iter()
                .flat_map(|c| c.removed.iter().map(|l| format!("- {l}")).chain(c.added.iter().map(|l| format!("+ {l}"))))
                .take(STEP_DIFF_LINES + 1)
                .collect();
            if rows.len() > STEP_DIFF_LINES {
                rows[STEP_DIFF_LINES] = "…".into();
            }
            let asked = match input.get("command").and_then(|c| c.as_str()) {
                Some(command) => command.to_string(),
                None => {
                    let mut rest = input.clone();
                    // The change shows these.
                    if let Some(map) = rest.as_object_mut().filter(|_| !changes.is_empty()) {
                        for key in ["old_string", "new_string", "content", "edits"] {
                            map.remove(key);
                        }
                    }
                    serde_json::to_string_pretty(&rest).unwrap_or_default()
                }
            };
            let results: Vec<(&str, bool)> = entries[n as usize + 1..]
                .iter()
                .filter_map(|e| match e {
                    Entry::ToolResult { tool_use_id, content, is_error } if tool_use_id == id => Some((content.as_str(), *is_error)),
                    _ => None,
                })
                .collect();
            let output = results.iter().map(|r| r.0).collect::<Vec<_>>().join("\n");
            (asked, rows.join("\n"), output, results.iter().any(|r| r.1), results.is_empty())
        }
        Entry::Subagent { prompt, output, ok, .. } => (prompt.clone(), String::new(), output.clone(), !ok, false),
        _ => return None,
    };
    Some(Msg::StepDetail {
        session_id: session_id.to_string(),
        n,
        input: shown(&input, STEP_INPUT_CHARS),
        diff: shown(&diff, STEP_DIFF_CHARS),
        output: shown(&output, STEP_OUTPUT_CHARS),
        error,
        running,
    })
}

/// The entries from `from` on, as the app shows them: at most [`TRANSCRIPT_LAST`] (the newest)
/// and what fits in one message.
pub fn entries_from(entries: &[Entry], from: usize, app: u32) -> Vec<EntryItem> {
    newest(entries.iter().enumerate().skip(from), app)
}

/// The same, ending just before entry `before`: one page further back.
pub fn entries_before(entries: &[Entry], before: usize, app: u32) -> Vec<EntryItem> {
    newest(entries.iter().enumerate().take(before), app)
}

fn newest<'a>(entries: impl Iterator<Item = (usize, &'a Entry)>, app: u32) -> Vec<EntryItem> {
    let mut out: Vec<EntryItem> = entries.filter_map(|(n, e)| entry_item(n, e, app)).collect();
    let extra = out.len().saturating_sub(TRANSCRIPT_LAST);
    out.drain(..extra);
    // Keep the newest that fit, and always one.
    let mut total = 0;
    let fit = out.iter().rev().take_while(|e| {
        total += serde_json::to_string(e).map_or(0, |t| t.len());
        total <= MESSAGE_BYTES
    }).count();
    let keep = fit.max(out.len().min(1));
    out.split_off(out.len() - keep)
}

#[cfg(test)]
mod tests {
    use super::*;
    use routee_phone_core::approval::Flag;
    use serde_json::json;

    #[derive(Default)]
    struct FakeDesk {
        sent: Vec<(String, String, String)>,
        picked: Vec<(Option<String>, Option<Effort>)>,
        stopped: Vec<String>,
        renamed: Vec<(String, String)>,
        deleted: Vec<String>,
        decided: Vec<(String, bool)>,
        made: Vec<String>,
        busy: bool,
        untrusted: bool,
        answer: Option<Resolved>,
        queued: Vec<(String, String)>,
        /// What is queued behind the chat.
        waiting: usize,
        marked: Vec<(String, bool, bool)>,
        found: Vec<String>,
        sides: Vec<(String, bool)>,
        files_sent: Vec<String>,
        answered: Vec<(String, Option<Vec<Reply>>)>,
        voted: Vec<(String, String, String)>,
    }

    impl Desk for FakeDesk {
        fn sessions(&self) -> Vec<SessionItem> {
            vec![SessionItem {
                id: "s1".into(),
                title: "tests".into(),
                folder: "routee".into(),
                cwd: "C:\\code\\routee".into(),
                busy: self.busy,
                trusted: !self.untrusted,
                updated: 0,
                project: String::new(),
                status: String::new(),
                pinned: false,
                archived: false,
            }]
        }
        fn models(&self) -> Vec<ModelItem> {
            vec![ModelItem { id: "sonnet".into(), alias: "sonnet".into(), efforts: vec!["low".into(), "high".into()] }]
        }
        fn folders(&self) -> Vec<String> {
            vec!["C:\\code\\routee".into()]
        }
        fn pending(&self) -> Vec<PendingItem> {
            let p = |id: &str, flags: Vec<Flag>| PendingItem {
                request_id: id.into(),
                session_id: "s1".into(),
                session_title: "tests".into(),
                tool_name: "Bash".into(),
                summary: "Run a command".into(),
                detail: "{}".into(),
                flags,
            };
            vec![p("r1", vec![]), p("r2", vec![Flag::ProtectedPath])]
        }
        fn new_session(&mut self, cwd: &str) -> Result<String, String> {
            self.made.push(cwd.into());
            Ok("new".into())
        }
        fn send(&mut self, session_id: &str, text: &str, mode: &str, model: Option<&str>, effort: Option<Effort>, files: &[String]) -> Result<(), String> {
            self.files_sent.extend(files.iter().cloned());
            self.sent.push((session_id.into(), text.into(), mode.into()));
            self.picked.push((model.map(String::from), effort));
            Ok(())
        }
        fn rename(&mut self, session_id: &str, title: &str) -> Result<(), String> {
            self.renamed.push((session_id.into(), title.into()));
            Ok(())
        }
        fn delete(&mut self, session_id: &str) -> Result<(), String> {
            self.deleted.push(session_id.into());
            Ok(())
        }
        fn stop(&mut self, session_id: &str) {
            self.stopped.push(session_id.into());
        }
        fn decide(&mut self, request_id: &str, allow: bool) -> Resolved {
            self.decided.push((request_id.into(), allow));
            self.answer.unwrap_or(Resolved::Done)
        }
        fn question_session(&self, request_id: &str) -> Option<String> {
            (request_id == "q1").then(|| "s1".into())
        }
        fn answer_question(&mut self, request_id: &str, replies: Option<&[Reply]>) -> Result<(), String> {
            if replies.is_some_and(|r| r.is_empty()) {
                return Err("expected 1 answers, got 0".into());
            }
            self.answered.push((request_id.into(), replies.map(|r| r.to_vec())));
            Ok(())
        }
        fn queue(&mut self, session_id: &str, text: &str, _: &str, _: Option<&str>, _: Option<Effort>) -> Result<(), String> {
            self.queued.push((session_id.into(), text.into()));
            Ok(())
        }
        fn unqueue(&mut self, _: &str, index: usize) -> bool {
            let found = index < self.waiting;
            if found {
                self.waiting -= 1;
            }
            found
        }
        fn mark(&mut self, session_id: &str, pinned: bool, archived: bool) -> Result<(), String> {
            self.marked.push((session_id.into(), pinned, archived));
            Ok(())
        }
        fn search(&self, _: &str) -> Vec<String> {
            self.found.clone()
        }
        fn side_item(&self, session_id: &str) -> Option<SessionItem> {
            (session_id == "side1").then(|| SessionItem { id: "side1".into(), busy: self.busy, trusted: true, ..Default::default() })
        }
        fn side(&mut self, parent: &str, open: bool) -> Result<String, String> {
            self.sides.push((parent.into(), open));
            Ok(if open { "side1".into() } else { String::new() })
        }
        fn route_vote(&mut self, session_id: &str, route_id: &str, direction: &str) -> Result<(), String> {
            if route_id == "other" {
                return Err("Unknown route".into());
            }
            self.voted.push((session_id.into(), route_id.into(), direction.into()));
            Ok(())
        }
    }

    fn run(m: Msg, unlocked: bool, seen: &[&str], d: &mut FakeDesk) -> (bool, String) {
        run_app(2, m, unlocked, seen, d)
    }

    fn run_app(app: u32, m: Msg, unlocked: bool, seen: &[&str], d: &mut FakeDesk) -> (bool, String) {
        match answer(app, m, unlocked, seen, d) {
            Some(Msg::Done { ok, message, .. }) => (ok, message),
            other => panic!("{other:?}"),
        }
    }

    fn files() -> HashMap<String, String> {
        HashMap::from([("f1".to_string(), "C:\\up\\f1-a.png".to_string())])
    }

    fn answer(app: u32, m: Msg, unlocked: bool, seen: &[&str], d: &mut FakeDesk) -> Option<Msg> {
        let seen: HashSet<String> = seen.iter().map(|s| s.to_string()).collect();
        handle(&m, &Phone { app, files: &files(), unlocked, seen: &seen }, d)
    }

    #[test]
    fn a_busy_chat_queues_for_a_newer_app_and_still_refuses_an_older_one() {
        let mut d = FakeDesk { busy: true, ..Default::default() };
        let (ok, msg) = run(prompt("also lint", "plan", "s1"), true, &[], &mut d);
        assert_eq!((ok, msg.as_str()), (false, "That chat is still working. Stop it first."));
        assert!(d.queued.is_empty() && d.sent.is_empty());
        assert_eq!(run_app(3, prompt("also lint", "plan", "s1"), false, &[], &mut d), (false, "Unlock your phone first.".into()));
        assert!(run_app(3, prompt("also lint", "plan", "s1"), true, &[], &mut d).0);
        assert_eq!(d.queued, [("s1".into(), "also lint".into())]);
        assert!(d.sent.is_empty());
        // A chat that isn't busy just runs.
        d.busy = false;
        assert!(run_app(3, prompt("go", "plan", "s1"), true, &[], &mut d).0);
        assert_eq!(d.sent.len(), 1);
    }

    #[test]
    fn files_go_with_a_prompt_by_id_and_only_to_a_chat_that_is_not_running() {
        let mut d = FakeDesk::default();
        let with = |ids: &[&str]| Msg::SendPrompt {
            req: 1,
            session_id: "s1".into(),
            text: "see this".into(),
            mode: "plan".into(),
            model: None,
            effort: None,
            attachments: ids.iter().map(|s| s.to_string()).collect(),
        };
        assert!(run_app(3, with(&["f1"]), true, &[], &mut d).0);
        assert_eq!(d.files_sent, ["C:\\up\\f1-a.png"]);
        // An id the phone never finished uploading, or made up, or a path: nothing runs.
        for bad in ["f2", "C:\\secret.txt", "../../x"] {
            assert_eq!(run_app(3, with(&[bad]), true, &[], &mut d), (false, "A file you attached isn't ready. Attach it again.".into()));
        }
        assert_eq!(d.sent.len(), 1);
        assert_eq!(run_app(3, with(&["f1"]), false, &[], &mut d), (false, "Unlock your phone first.".into()));
        // A running chat queues text, not files.
        d.busy = true;
        assert_eq!(run_app(3, with(&["f1"]), true, &[], &mut d), (false, "Files go with a prompt that runs now. Wait for this turn to finish.".into()));
        assert!(d.queued.is_empty());
        assert!(run_app(3, with(&[]), true, &[], &mut d).0);
        assert_eq!(d.queued.len(), 1);
    }

    #[test]
    fn a_queued_prompt_comes_off_locked_but_only_if_it_is_still_there() {
        let mut d = FakeDesk { waiting: 2, ..Default::default() };
        let off = |i: u32| Msg::Unqueue { req: 1, session_id: "s1".into(), index: i };
        assert!(run_app(3, off(1), false, &[], &mut d).0);
        assert_eq!(run_app(3, off(1), false, &[], &mut d), (false, "That one has already started.".into()));
        assert_eq!(d.waiting, 1);
        assert_eq!(run_app(3, Msg::Unqueue { req: 1, session_id: "nope".into(), index: 0 }, false, &[], &mut d), (false, "That chat is gone.".into()));
    }

    #[test]
    fn pinning_and_putting_away_need_the_phone_unlocked() {
        let mut d = FakeDesk::default();
        let mark = |pinned, archived| Msg::Mark { req: 1, session_id: "s1".into(), pinned, archived };
        assert_eq!(run_app(3, mark(true, false), false, &[], &mut d), (false, "Unlock your phone first.".into()));
        assert!(run_app(3, mark(true, false), true, &[], &mut d).0);
        // Putting away unpins.
        assert!(run_app(3, mark(true, true), true, &[], &mut d).0);
        assert_eq!(d.marked, [("s1".into(), true, false), ("s1".into(), false, true)]);
        assert_eq!(run_app(3, Msg::Mark { req: 1, session_id: "x".into(), pinned: true, archived: false }, true, &[], &mut d), (false, "That chat is gone.".into()));
    }

    #[test]
    fn the_list_an_older_app_gets_has_no_archived_chats_or_pins() {
        let chat = |id: &str, pinned, archived| SessionItem { id: id.into(), pinned, archived, ..Default::default() };
        let all = || vec![chat("a", false, false), chat("b", false, true), chat("c", true, false), chat("d", false, false)];
        let ids = |l: Vec<SessionItem>| l.into_iter().map(|s| s.id).collect::<Vec<_>>();
        assert_eq!(ids(list_for_app(all(), 3)), ["a", "b", "c", "d"]);
        let old = list_for_app(all(), 2);
        assert_eq!(ids(old.clone()), ["a", "c", "d"]);
        assert!(old.iter().all(|s| !s.pinned && !s.archived));
    }

    #[test]
    fn search_answers_only_with_chats_the_app_is_shown() {
        let mut d = FakeDesk { found: vec!["gone".into(), "s1".into()], ..Default::default() };
        let ask = |q: &str| Msg::Search { req: 7, query: q.into() };
        assert_eq!(answer(3, ask(" race "), false, &[], &mut d), Some(Msg::Found { req: 7, ids: vec!["s1".into()] }));
        assert_eq!(answer(3, ask("  "), false, &[], &mut d), Some(Msg::Found { req: 7, ids: vec![] }));
        assert_eq!(answer(3, ask(&"x".repeat(201)), false, &[], &mut d), Some(Msg::Found { req: 7, ids: vec![] }));
        d.found = (0..500).map(|i| format!("c{i}")).chain(["s1".to_string()]).collect();
        assert_eq!(answer(3, ask("x"), false, &[], &mut d), Some(Msg::Found { req: 7, ids: vec!["s1".into()] }));
    }

    #[test]
    fn a_rewind_needs_an_unlocked_phone_a_choice_and_a_chat_that_isn_t_running() {
        let mut d = FakeDesk::default();
        let ask = |conversation, code| Msg::Rewind { req: 1, session_id: "s1".into(), entry: 4, ts: 99, conversation, code };
        let seen = HashSet::new();
        let check = |m: &Msg, unlocked, d: &FakeDesk| rewind_check(m, &Phone { app: 3, files: &HashMap::new(), unlocked, seen: &seen }, d).unwrap();
        let why = |r: Result<Rewind, Msg>| match r {
            Err(Msg::Done { ok: false, message, .. }) => message,
            other => panic!("{other:?}"),
        };
        assert_eq!(why(check(&ask(true, false), false, &d)), "Unlock your phone first.");
        assert_eq!(why(check(&ask(false, false), true, &d)), "Pick what to rewind.");
        assert_eq!(
            check(&ask(true, true), true, &d),
            Ok(Rewind { session_id: "s1".into(), entry: 4, ts: 99, conversation: true, code: true })
        );
        d.busy = true;
        assert_eq!(why(check(&ask(true, false), true, &d)), "That chat is still working. Stop it first.");
        let gone = Msg::Rewind { req: 1, session_id: "x".into(), entry: 0, ts: 0, conversation: true, code: false };
        assert_eq!(why(check(&gone, true, &d)), "That chat is gone.");
        assert!(rewind_check(&Msg::Ping { n: 1 }, &Phone { app: 3, files: &HashMap::new(), unlocked: true, seen: &seen }, &d).is_none());
    }

    fn file(path: &str, lines: usize, width: usize, note: Option<&'static str>) -> crate::gitview::File {
        let hunk = (0..lines).map(|n| crate::gitview::Line { n, add: n % 2 == 0, text: "x".repeat(width) }).collect();
        crate::gitview::File { path: path.into(), from: None, kind: "modified", add: lines, del: 0, note, hunks: vec![hunk, vec![crate::gitview::Line { n: 99, add: true, text: "tail".into() }]] }
    }

    #[test]
    fn changes_are_for_a_chat_that_exists_and_come_back_clipped() {
        let d = FakeDesk::default();
        assert_eq!(changes_check(&Msg::Changes { req: 1, session_id: "s1".into() }, &d), Some(Ok("C:\\code\\routee".into())));
        match changes_check(&Msg::Changes { req: 1, session_id: "x".into() }, &d) {
            Some(Err(Msg::ChangesResult { state, files, .. })) => assert_eq!((state.as_str(), files.len()), ("gone", 0)),
            other => panic!("{other:?}"),
        }
        let view = crate::gitview::GitView {
            state: "ok",
            base: "origin/main".into(),
            files: vec![file("a.rs", 3, 5, None), file("b.bin", 0, 0, Some("binary"))],
            ..Default::default()
        };
        let Msg::ChangesResult { files, base, more, .. } = changes_msg(5, "s1", view) else { panic!() };
        assert_eq!((base.as_str(), more), ("origin/main", 0));
        assert_eq!(files[0].diff, "+ xxxxx\n- xxxxx\n+ xxxxx\n…\n+ tail");
        assert_eq!((files[1].note.as_str(), files[1].kind.as_str()), ("binary", "modified"));
    }

    #[test]
    fn the_worst_changes_still_fit_one_message() {
        let files: Vec<_> = (0..80).map(|i| file(&format!("f{i}"), 400, 900, None)).collect();
        let view = crate::gitview::GitView { state: "ok", files, more: 5, ..Default::default() };
        let msg = changes_msg(1, "s", view);
        let Msg::ChangesResult { files, more, .. } = &msg else { panic!() };
        assert_eq!((files.len(), *more), (CHANGE_FILES, 55));
        assert_eq!(files[0].note, "clipped");
        let total: usize = files.iter().map(|f| f.diff.chars().count()).sum();
        assert!(total <= CHANGE_CHARS, "{total}");
        assert!(serde_json::to_vec(&msg).unwrap().len() < 130_000);
    }

    #[test]
    fn your_messages_carry_their_time_for_a_newer_app_only() {
        let entries = vec![Entry::User { text: "go".into(), ts: 1234 }];
        assert_eq!(entries_from(&entries, 0, 3)[0].ts, 1234);
        assert_eq!(entries_from(&entries, 0, 2)[0].ts, 0);
    }

    #[test]
    fn a_side_chat_opens_unlocked_and_takes_prompts_only_from_a_newer_app() {
        let mut d = FakeDesk::default();
        let side = |open| Msg::Side { req: 1, session_id: "s1".into(), open };
        assert_eq!(run_app(3, side(true), false, &[], &mut d), (false, "Unlock your phone first.".into()));
        match answer(3, side(true), true, &[], &mut d) {
            Some(Msg::Done { ok: true, session_id: Some(id), .. }) => assert_eq!(id, "side1"),
            other => panic!("{other:?}"),
        }
        assert!(run_app(3, side(false), true, &[], &mut d).0);
        assert_eq!(d.sides, [("s1".into(), true), ("s1".into(), false)]);
        // A side chat can't have one of its own: it isn't a listed chat.
        assert_eq!(run_app(3, Msg::Side { req: 1, session_id: "side1".into(), open: true }, true, &[], &mut d), (false, "That chat is gone.".into()));
        assert!(run_app(3, prompt("what is x?", "auto", "side1"), true, &[], &mut d).0);
        assert_eq!(run(prompt("what is x?", "plan", "side1"), true, &[], &mut d), (false, "That chat is gone.".into()));
    }

    fn prompt(text: &str, mode: &str, session: &str) -> Msg {
        Msg::SendPrompt { req: 1, session_id: session.into(), text: text.into(), mode: mode.into(), model: None, effort: None, attachments: vec![] }
    }

    #[test]
    fn a_picked_model_and_effort_must_be_ones_routee_offers() {
        let mut d = FakeDesk::default();
        let pick = |model: Option<&str>, effort: Option<&str>| Msg::SendPrompt {
            req: 1,
            session_id: "s1".into(),
            text: "go".into(),
            mode: "default".into(),
            model: model.map(String::from),
            effort: effort.map(String::from),
            attachments: vec![],
        };
        assert_eq!(run(pick(Some("opus"), None), true, &[], &mut d), (false, "That model isn't available any more.".into()));
        assert_eq!(run(pick(Some("sonnet"), Some("max")), true, &[], &mut d), (false, "That model has no such effort.".into()));
        assert_eq!(run(pick(None, Some("huge")), true, &[], &mut d), (false, "That model has no such effort.".into()));
        assert!(d.sent.is_empty());
        assert!(run(pick(Some("sonnet"), Some("high")), true, &[], &mut d).0);
        assert!(run(pick(None, Some("max")), true, &[], &mut d).0);
        assert!(run(pick(None, None), true, &[], &mut d).0);
        assert_eq!(d.picked, [(Some("sonnet".into()), Some(Effort::High)), (None, Some(Effort::Max)), (None, None)]);
    }

    #[test]
    fn prompts_need_an_unlocked_phone_a_known_session_and_mode() {
        let mut d = FakeDesk::default();
        assert_eq!(run(prompt("run the tests", "default", "s1"), false, &[], &mut d), (false, "Unlock your phone first.".into()));
        assert!(!run(prompt("run the tests", "bypass", "s1"), true, &[], &mut d).0);
        assert!(!run(prompt("run the tests", "default", "nope"), true, &[], &mut d).0);
        assert!(!run(prompt("   ", "default", "s1"), true, &[], &mut d).0);
        assert!(!run(prompt(&"x".repeat(MAX_PROMPT + 1), "default", "s1"), true, &[], &mut d).0);
        assert!(d.sent.is_empty());
        // "default" asks for every change: the engine calls that manual.
        assert!(run(prompt(" run the tests ", "default", "s1"), true, &[], &mut d).0);
        assert!(run(prompt("plan it", "plan", "s1"), true, &[], &mut d).0);
        assert_eq!(d.sent, [("s1".into(), "run the tests".into(), "manual".into()), ("s1".into(), "plan it".into(), "plan".into())]);
        // The app's own name for manual, as desktop has it.
        assert!(run(prompt("manual one", "manual", "s1"), true, &[], &mut d).0);
        assert_eq!(d.sent.last(), Some(&("s1".into(), "manual one".into(), "manual".into())));
        d.busy = true;
        assert!(!run(prompt("again", "default", "s1"), true, &[], &mut d).0);
        d.busy = false;
        d.untrusted = true;
        assert!(run(prompt("look", "auto", "s1"), true, &[], &mut d).1.contains("plan mode"));
    }

    #[test]
    fn stopping_works_locked_and_new_sessions_only_in_offered_folders() {
        let mut d = FakeDesk::default();
        assert!(!run(Msg::StopTurn { req: 1, session_id: "s1".into() }, false, &[], &mut d).0);
        d.busy = true;
        assert!(run(Msg::StopTurn { req: 1, session_id: "s1".into() }, false, &[], &mut d).0);
        assert_eq!(d.stopped, ["s1"]);
        assert!(!run(Msg::NewSession { req: 1, folder: "C:\\code\\routee".into() }, false, &[], &mut d).0);
        assert!(!run(Msg::NewSession { req: 1, folder: "C:\\Windows".into() }, true, &[], &mut d).0);
        assert!(run(Msg::NewSession { req: 1, folder: "C:\\code\\routee".into() }, true, &[], &mut d).0);
        assert_eq!(d.made, ["C:\\code\\routee"]);
    }

    #[test]
    fn approvals_take_one_tap_unlocked_and_a_look_when_flagged() {
        let mut d = FakeDesk::default();
        let decide = |id: &str, allow: bool| Msg::Decide { req: 1, request_id: id.into(), allow };
        // Locked: no yes, but a no is fine.
        assert!(!run(decide("r1", true), false, &[], &mut d).0);
        assert!(run(decide("r1", false), false, &[], &mut d).0);
        // Flagged: a yes only after the details were seen.
        assert_eq!(run(decide("r2", true), true, &[], &mut d), (false, "Open it and read the details first.".into()));
        assert!(run(decide("r2", true), true, &["r2"], &mut d).0);
        assert!(run(decide("r1", true), true, &[], &mut d).0);
        assert!(!run(decide("gone", true), true, &[], &mut d).0);
        assert_eq!(d.decided, [("r1".into(), false), ("r2".into(), true), ("r1".into(), true)]);
        // routee's own refusal (an untrusted folder) is passed on.
        d.answer = Some(Resolved::Refused("That folder isn't trusted, so it can only be approved at the PC."));
        assert!(run(decide("r1", true), true, &[], &mut d).1.contains("isn't trusted"));
    }

    #[test]
    fn questions_are_answered_unlocked_and_dismissed_any_time() {
        let mut d = FakeDesk::default();
        let pick = Some(vec![Reply { selected: vec!["A".into()], text: String::new() }]);
        let ans = |replies: Option<Vec<Reply>>| Msg::Answer { req: 1, request_id: "q1".into(), replies };
        // Locked: an answer waits, closing it doesn't.
        assert_eq!(run(ans(pick.clone()), false, &[], &mut d), (false, "Unlock your phone to answer.".into()));
        assert_eq!(run(ans(None), false, &[], &mut d), (true, "Dismissed.".into()));
        assert_eq!(run(ans(pick.clone()), true, &[], &mut d), (true, "Answered.".into()));
        // routee's reason for refusing the replies is passed on.
        assert_eq!(run(ans(Some(vec![])), true, &[], &mut d), (false, "expected 1 answers, got 0".into()));
        let gone = Msg::Answer { req: 1, request_id: "old".into(), replies: None };
        assert_eq!(run(gone, true, &[], &mut d), (false, "That question isn't waiting any more.".into()));
        assert_eq!(d.answered, [("q1".to_string(), None), ("q1".to_string(), pick)]);
    }

    #[test]
    fn chats_are_grouped_by_folder_as_on_the_desktop() {
        let chat = |id: &str, cwd: &str| SessionItem { id: id.into(), cwd: cwd.into(), ..FakeDesk::default().sessions().remove(0) };
        // Newest first, as routee lists them.
        let out = by_project(vec![
            chat("1", ""),
            chat("2", r"C:\a\App"),
            chat("3", "/work/api"),
            chat("4", "c:/a/app/"),
            chat("5", "/home/api"),
        ]);
        let got: Vec<(&str, &str)> = out.iter().map(|s| (s.id.as_str(), s.project.as_str())).collect();
        assert_eq!(got, [("2", "App"), ("4", "App"), ("3", "api · work"), ("5", "api · home"), ("1", "No folder")]);
    }

    #[test]
    fn a_long_unfinished_reply_keeps_its_newest_part() {
        assert_eq!(live_tail("short"), "short");
        assert_eq!(live_tail(&"x".repeat(LIVE_CHARS)), "x".repeat(LIVE_CHARS));
        // Two bytes a character: cut between them, never inside.
        let long = format!("{}end", "é".repeat(LIVE_CHARS));
        let tail = live_tail(&long);
        assert!(tail.starts_with('…') && tail.ends_with("end"));
        assert_eq!(tail.chars().count(), LIVE_CHARS + 1);
    }

    #[test]
    fn older_entries_come_a_page_at_a_time() {
        let many: Vec<Entry> = (0..200).map(|i| Entry::Assistant { text: i.to_string(), provider: "c".into() }).collect();
        let page = entries_before(&many, 140, 2);
        assert_eq!((page.len(), page[0].n, page.last().unwrap().n), (TRANSCRIPT_LAST, 80, 139));
        assert!(entries_before(&many, 0, 2).is_empty());
        assert_eq!(entries_before(&many, 9_999, 2).last().unwrap().n, 199);
    }

    #[test]
    fn the_longest_entries_still_fit_a_frame() {
        // Four bytes a character, every one at its limit.
        let many: Vec<Entry> = (0..60).map(|_| Entry::Assistant { text: "𝄞".repeat(REPLY_CHARS * 2), provider: "c".into() }).collect();
        for entries in [entries_from(&many, 0, 2), entries_before(&many, 60, 2)] {
            assert!(!entries.is_empty());
            let m = Msg::Earlier { session_id: "s".into(), entries };
            assert!(serde_json::to_vec(&m).unwrap().len() < 250_000);
        }
    }

    #[test]
    fn renaming_and_deleting_need_an_unlocked_phone_and_a_listed_chat() {
        let mut d = FakeDesk::default();
        let rename = |id: &str, title: &str| Msg::Rename { req: 1, session_id: id.into(), title: title.into() };
        let delete = |id: &str| Msg::Delete { req: 1, session_id: id.into() };
        assert_eq!(run(rename("s1", "x"), false, &[], &mut d), (false, "Unlock your phone first.".into()));
        assert_eq!(run(delete("s1"), false, &[], &mut d), (false, "Unlock your phone first.".into()));
        assert_eq!(run(rename("nope", "x"), true, &[], &mut d), (false, "That chat is gone.".into()));
        assert_eq!(run(delete("nope"), true, &[], &mut d), (false, "That chat is gone.".into()));
        assert_eq!(run(rename("s1", "  "), true, &[], &mut d), (false, "Give it a name.".into()));
        assert_eq!(run(rename("s1", &"x".repeat(121)), true, &[], &mut d), (false, "That name is too long.".into()));
        d.busy = true;
        assert_eq!(run(delete("s1"), true, &[], &mut d), (false, "That chat is still working. Stop it first.".into()));
        assert!(d.renamed.is_empty() && d.deleted.is_empty());
        // A running chat can be renamed.
        assert!(run(rename("s1", " flaky test "), true, &[], &mut d).0);
        d.busy = false;
        assert!(run(delete("s1"), true, &[], &mut d).0);
        assert_eq!(d.renamed, [("s1".into(), "flaky test".into())]);
        assert_eq!(d.deleted, ["s1"]);
    }

    #[test]
    fn notifications_are_for_when_you_are_not_looking() {
        let secs = |s| Some(Duration::from_secs(s));
        assert!(should_notify(true, secs(0)));
        assert!(!should_notify(false, secs(0)));
        assert!(!should_notify(false, secs(59)));
        assert!(should_notify(false, secs(60)));
        // No way to tell whether you're at the PC: say it.
        assert!(should_notify(false, None));
    }

    #[test]
    fn transcripts_show_what_matters_and_stay_small() {
        let entries = vec![
            Entry::User { text: "run the tests".into(), ts: 0 },
            Entry::Thinking { text: "hmm".into(), provider: "claude".into() },
            Entry::ToolUse { id: "t".into(), name: "Bash".into(), input: json!({"command": "cargo test\n--all"}), subagent: false },
            Entry::ToolResult { tool_use_id: "t".into(), content: "x".repeat(5000), is_error: true },
            Entry::Assistant { text: "All pass.".into(), provider: "claude".into() },
        ];
        let items = entries_from(&entries, 0, 2);
        let kinds: Vec<&str> = items.iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(kinds, ["you", "tool", "result", "reply"]);
        assert_eq!(items[1].text, "Bash · cargo test");
        assert_eq!(items[1].n, 2);
        assert!(items[2].error && items[2].text.chars().count() <= RESULT_CHARS + 1);
        assert_eq!(entries_from(&entries, 4, 2).len(), 1);
        // Long sessions: only the newest, and only what fits in one message.
        let many: Vec<Entry> = (0..500).map(|i| Entry::Assistant { text: format!("{i} {}", "y".repeat(5000)), provider: "c".into() }).collect();
        let items = entries_from(&many, 0, 2);
        assert!(items.len() <= TRANSCRIPT_LAST && !items.is_empty());
        assert_eq!(items.last().unwrap().n, 499);
        assert!(items.iter().map(|e| e.text.len()).sum::<usize>() <= MESSAGE_BYTES);
    }

    fn route() -> Entry {
        let decision = serde_json::from_value(json!({
            "level": "strong", "effort": "high", "model": "claude-opus", "alias": "Opus", "provider": "claude",
            "axes": {}, "why": "a race to track down", "source": "judge", "elapsed_ms": 900, "judge_error": null,
        }))
        .unwrap();
        Entry::Route { decision, account: Some("work".into()) }
    }

    fn call(id: &str, name: &str, input: serde_json::Value) -> Entry {
        Entry::ToolUse { id: id.into(), name: name.into(), input, subagent: false }
    }

    fn back(id: &str, content: &str, is_error: bool) -> Entry {
        Entry::ToolResult { tool_use_id: id.into(), content: content.into(), is_error }
    }

    fn done(cost: f64, input: u64, output: u64, account: Option<&str>) -> Entry {
        Entry::TurnDone { cost_usd: cost, input_tokens: input, output_tokens: output, account: account.map(Into::into) }
    }

    #[test]
    fn a_newer_app_also_gets_thinking_the_route_steps_and_usage() {
        let entries = vec![
            route(),
            Entry::Thinking { text: "hmm\nmaybe".into(), provider: "claude".into() },
            Entry::ToolUse { id: "e".into(), name: "Edit".into(), input: json!({"file_path": "a.ts", "old_string": "a", "new_string": "b\nc\nd\n"}), subagent: true },
            back("e", "ok", false),
            Entry::Subagent { model: "haiku".into(), prompt: "find it\nplease".into(), output: "found".into(), ok: false, elapsed_ms: 12_400 },
            done(0.0412, 12_345, 800, Some("work")),
        ];
        let items = entries_from(&entries, 0, 3);
        let kinds: Vec<&str> = items.iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(kinds, ["route", "thinking", "tool", "result", "tool", "done"]);
        assert_eq!(items[0].text, "Opus · high · work\na race to track down");
        assert_eq!(items[1].text, "hmm\nmaybe");
        assert_eq!((items[2].id.as_str(), items[2].added, items[2].removed, items[2].sub), ("e", 3, 1, true));
        assert_eq!(items[3].id, "e");
        assert_eq!((items[4].text.as_str(), items[4].id.as_str(), items[4].error), ("Subagent · haiku · 12s · find it", "sub-4", true));
        assert_eq!(items[5].text, "$0.04 · 12k in · 800 out · work");
        // Nothing to say about a turn that cost nothing and counted nothing.
        assert_eq!(entry_item(0, &done(0.0, 0, 0, None), 3).unwrap().text, "");
        assert_eq!(entry_item(0, &done(0.001, 1_200_000, 5, None), 3).unwrap().text, "<$0.01 · 1.2M in · 5 out");
        // An app that says 2 gets what it always got.
        let old = entries_from(&entries, 0, 2);
        assert_eq!(old.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(), ["tool", "result", "tool", "done"]);
        assert!(old.iter().all(|e| e.id.is_empty() && e.added == 0 && e.removed == 0 && !e.sub));
        assert_eq!(old[2].text, "subagent haiku · found");
        assert_eq!(old[3].text, "");
    }

    #[test]
    fn a_route_entry_carries_its_id_for_the_vote_buttons() {
        let Entry::Route { mut decision, account } = route() else { unreachable!() };
        decision.log_id = Some("r-42".into());
        let e = Entry::Route { decision, account };
        assert_eq!(entry_item(0, &e, 6).unwrap().id, "r-42");
        // An older app is sent what it always got.
        assert_eq!(entry_item(0, &e, 5).unwrap().id, "");
        assert_eq!(entry_item(0, &route(), 6).unwrap().id, "");
    }

    #[test]
    fn a_vote_needs_an_unlocked_phone_and_a_known_chat_and_reaches_the_log() {
        let mut d = FakeDesk::default();
        let vote = |id: &str, route: &str, dir: &str| Msg::RouteVote { req: 1, session_id: id.into(), route_id: route.into(), direction: dir.into() };
        assert_eq!(run(vote("s1", "r1", "higher"), false, &[], &mut d), (false, "Unlock your phone first.".into()));
        assert_eq!(run(vote("s1", "r1", "sideways"), true, &[], &mut d), (false, "Pick higher or lower.".into()));
        assert_eq!(run(vote("nope", "r1", "lower"), true, &[], &mut d), (false, "That chat is gone.".into()));
        assert_eq!(run(vote("s1", "other", "lower"), true, &[], &mut d), (false, "Unknown route".into()));
        assert!(d.voted.is_empty());
        assert_eq!(run(vote("s1", "r1", "lower"), true, &[], &mut d), (true, "Noted.".into()));
        assert_eq!(d.voted, [("s1".into(), "r1".into(), "lower".into())]);
    }

    #[test]
    fn a_route_preview_is_checked_before_the_engine_guesses() {
        let d = FakeDesk::default();
        let ask = |text: &str, session: Option<&str>, model: Option<&str>, effort: Option<&str>| {
            estimate_check(&Msg::RouteEstimate { req: 3, session_id: session.map(Into::into), text: text.into(), mode: "default".into(), model: model.map(Into::into), effort: effort.map(Into::into) }, &d).unwrap()
        };
        let why = |r: Result<EstimateAsk, Msg>| match r {
            Err(Msg::Done { ok: false, message, req: 3, .. }) => message,
            other => panic!("{other:?}"),
        };
        assert_eq!(why(ask("  ", None, None, None)), "There's nothing to estimate.");
        assert_eq!(why(ask("x", Some("nope"), None, None)), "That chat is gone.");
        assert_eq!(why(ask("x", None, Some("gone"), None)), "That model isn't available any more.");
        assert_eq!(why(ask("x", None, Some("sonnet"), Some("max"))), "That model has no such effort.");
        assert_eq!(why(ask(&"x".repeat(MAX_PROMPT + 1), None, None, None)), "That's too long to send from the phone.");
        // A locked phone may still preview: it sends nothing.
        let ok = ask(" fix it ", Some("s1"), Some("sonnet"), Some("high")).unwrap();
        assert_eq!(ok, EstimateAsk { session_id: Some("s1".into()), text: "fix it".into(), mode: "manual".into(), model: Some("sonnet".into()), effort: Some(Effort::High) });
        assert!(estimate_check(&Msg::Ping { n: 1 }, &d).is_none());
    }

    #[test]
    fn the_preview_answer_carries_the_label_the_desktop_shows() {
        match estimate_msg(3, "Opus", Effort::High, Some(0.0123)) {
            Msg::RouteEstimated { req: 3, label, alias, effort, cost_usd } => {
                assert_eq!((label.as_str(), alias.as_str(), effort.as_str(), cost_usd), ("Estimate: Opus · high · ~$0.012", "Opus", "high", Some(0.0123)));
            }
            other => panic!("{other:?}"),
        }
    }

    fn detail(entries: &[Entry], n: u64) -> (String, String, String, bool, bool) {
        match step(Some("s"), "s", entries, n) {
            Some(Msg::StepDetail { input, diff, output, error, running, .. }) => (input, diff, output, error, running),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_step_opens_only_in_the_watched_chat() {
        let entries = vec![
            Entry::User { text: "go".into(), ts: 0 },
            call("a", "Bash", json!({"command": "cargo test\n--all"})),
            call("b", "Edit", json!({"file_path": "a.ts", "old_string": "x\ny", "new_string": "z"})),
            back("b", "edited", false),
            call("c", "Grep", json!({"pattern": "foo"})),
            back("c", "boom", true),
            Entry::Subagent { model: "haiku".into(), prompt: "find it".into(), output: "found".into(), ok: true, elapsed_ms: 1 },
        ];
        assert_eq!(step(None, "s", &entries, 1), None);
        assert_eq!(step(Some("other"), "s", &entries, 1), None);
        assert_eq!(step(Some("s"), "s", &entries, 0), None);
        assert_eq!(step(Some("s"), "s", &entries, 99), None);
        assert_eq!(detail(&entries, 1), ("cargo test\n--all".into(), String::new(), String::new(), false, true));
        let (input, diff, output, error, running) = detail(&entries, 2);
        assert!(input.contains("a.ts") && !input.contains("old_string"), "{input}");
        assert_eq!((diff.as_str(), output.as_str(), error, running), ("- x\n- y\n+ z", "edited", false, false));
        let (input, diff, output, error, running) = detail(&entries, 4);
        assert!(input.contains("\"pattern\"") && diff.is_empty(), "{input}");
        assert_eq!((output.as_str(), error, running), ("boom", true, false));
        assert_eq!(detail(&entries, 6), ("find it".into(), String::new(), "found".into(), false, false));
    }

    #[test]
    fn a_step_is_redacted_and_fits_a_frame() {
        let secret = "export API_KEY=abcdefgh12345678";
        let entries = vec![call("a", "Bash", json!({"command": secret})), back("a", secret, false)];
        let (input, _, output, ..) = detail(&entries, 0);
        assert!(input.contains("[redacted]") && !input.contains("abcdefgh"), "{input}");
        assert!(output.contains("[redacted]") && !output.contains("abcdefgh"), "{output}");
        // The worst there is: every character six bytes as JSON.
        let bad = "\u{1}".repeat(500_000);
        let entries = vec![call("w", "Write", json!({"file_path": bad, "content": bad})), back("w", &bad, true)];
        let sent = serde_json::to_vec(&step(Some("s"), "s", &entries, 0).unwrap()).unwrap();
        assert!(sent.len() < 130_000, "{}", sent.len());
        let entries = vec![call("a", "Bash", json!({"command": "dir"})), back("a", "one\r\ntwo", false)];
        assert_eq!(detail(&entries, 0).2, "one\ntwo");
        // A long edit stops after 200 lines.
        let entries = vec![call("w", "Write", json!({"file_path": "a", "content": "l\n".repeat(900)}))];
        let diff = detail(&entries, 0).1;
        assert_eq!(diff.lines().count(), 201);
        assert!(diff.ends_with("\n…"));
    }
}
