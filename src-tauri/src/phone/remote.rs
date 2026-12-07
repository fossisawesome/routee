//! Remote control from the phone app, outside calls (docs/phone.md, "Remote control").
//!
//! The app lists sessions and approvals, shows a session's transcript, and sends prompts,
//! stops, new sessions and approval taps. Every rule is checked here, in routee, whatever the
//! app claims:
//! - Sending a prompt, starting, renaming or deleting a session and approving need the phone
//!   unlocked. Stopping and denying always work. A running session can't be deleted.
//! - A prompt goes only to a session routee listed, in a known mode, and isn't too long. The
//!   mode is mapped as on a call ("default" asks for every change), and untrusted folders still
//!   run read-only in plan mode (the engine sees to that).
//! - A new session starts only in a folder routee offered.
//! - An approval is answered only while it's waiting, only once (never "always allow"), never
//!   approved for an untrusted folder, and a flagged one only after the app showed its full
//!   detail (`Seen`). One tap is enough while unlocked: the user chose that over a fingerprint.
//!
//! Like [`super::call`], this module never touches the engine itself: [`Desk`] does, so every
//! rule is tested directly.

use super::call::Resolved;
use super::talk;
use crate::router::Effort;
use crate::store::{clip, Entry};
use routee_phone_core::proto::{EntryItem, ModelItem, Msg, PendingItem, SessionItem};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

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
    fn send(&mut self, session_id: &str, text: &str, mode: &str, model: Option<&str>, effort: Option<Effort>) -> Result<(), String>;
    fn stop(&mut self, session_id: &str);
    fn rename(&mut self, session_id: &str, title: &str) -> Result<(), String>;
    fn delete(&mut self, session_id: &str) -> Result<(), String>;
    fn decide(&mut self, request_id: &str, allow: bool) -> Resolved;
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
    pub unlocked: bool,
    pub seen: &'a HashSet<String>,
}

const MODES: &[&str] = &["plan", "default", "accept-edits", "auto"];

fn done(req: u64, ok: bool, message: &str, session_id: Option<String>) -> Msg {
    Msg::Done { req, ok, message: message.into(), session_id }
}

/// Acts on a request from the app. None for messages that aren't requests.
pub fn handle(m: &Msg, phone: &Phone, desk: &mut dyn Desk) -> Option<Msg> {
    Some(match m {
        Msg::SendPrompt { req, session_id, text, mode, model, effort } => {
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
            let Some(s) = desk.sessions().into_iter().find(|s| &s.id == session_id) else {
                return Some(done(req, false, "That session is gone.", None));
            };
            if s.busy {
                return Some(done(req, false, "That session is still working. Stop it first.", Some(s.id)));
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
            match desk.send(&s.id, text, talk::engine_mode(mode), model.as_deref(), effort) {
                Ok(()) => done(req, true, if s.trusted { "Sent." } else { "Sent. This folder isn't trusted, so it runs read-only in plan mode." }, Some(s.id)),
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
                Ok(id) => done(*req, true, "New session.", Some(id)),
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

/// One entry for the app, or None for what it doesn't show (routing, thinking).
pub fn entry_item(n: usize, e: &Entry) -> Option<EntryItem> {
    let item = |kind: &str, text: String, error: bool| Some(EntryItem { n: n as u64, kind: kind.into(), text, error });
    match e {
        Entry::User { text, .. } => item("you", clip(text, USER_CHARS), false),
        Entry::Assistant { text, .. } => item("reply", clip(text, REPLY_CHARS), false),
        Entry::ToolUse { name, input, .. } => item("tool", tool_line(name, input), false),
        Entry::ToolResult { content, is_error, .. } => item("result", clip(content, RESULT_CHARS), *is_error),
        Entry::Notice { level, text } => item("notice", clip(text, LINE_CHARS * 2), level == "err"),
        Entry::Subagent { model, output, ok, .. } => item("tool", clip(&format!("subagent {model} · {output}"), LINE_CHARS), !ok),
        Entry::Clarify { questions, .. } => item("reply", clip(&questions.join("\n"), REPLY_CHARS), false),
        Entry::TurnDone { .. } => item("done", String::new(), false),
        _ => None,
    }
}

/// The entries from `from` on, as the app shows them: at most [`TRANSCRIPT_LAST`] (the newest)
/// and what fits in one message.
pub fn entries_from(entries: &[Entry], from: usize) -> Vec<EntryItem> {
    newest(entries.iter().enumerate().skip(from))
}

/// The same, ending just before entry `before`: one page further back.
pub fn entries_before(entries: &[Entry], before: usize) -> Vec<EntryItem> {
    newest(entries.iter().enumerate().take(before))
}

fn newest<'a>(entries: impl Iterator<Item = (usize, &'a Entry)>) -> Vec<EntryItem> {
    let mut out: Vec<EntryItem> = entries.filter_map(|(n, e)| entry_item(n, e)).collect();
    let extra = out.len().saturating_sub(TRANSCRIPT_LAST);
    out.drain(..extra);
    // Keep the newest that fit, and always one.
    let mut total = 0;
    let fit = out.iter().rev().take_while(|e| {
        total += serde_json::to_string(&e.text).map_or(0, |t| t.len());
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
                job: false,
                project: String::new(),
                status: String::new(),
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
        fn send(&mut self, session_id: &str, text: &str, mode: &str, model: Option<&str>, effort: Option<Effort>) -> Result<(), String> {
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
    }

    fn run(m: Msg, unlocked: bool, seen: &[&str], d: &mut FakeDesk) -> (bool, String) {
        let seen: HashSet<String> = seen.iter().map(|s| s.to_string()).collect();
        match handle(&m, &Phone { unlocked, seen: &seen }, d) {
            Some(Msg::Done { ok, message, .. }) => (ok, message),
            other => panic!("{other:?}"),
        }
    }

    fn prompt(text: &str, mode: &str, session: &str) -> Msg {
        Msg::SendPrompt { req: 1, session_id: session.into(), text: text.into(), mode: mode.into(), model: None, effort: None }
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
        let page = entries_before(&many, 140);
        assert_eq!((page.len(), page[0].n, page.last().unwrap().n), (TRANSCRIPT_LAST, 80, 139));
        assert!(entries_before(&many, 0).is_empty());
        assert_eq!(entries_before(&many, 9_999).last().unwrap().n, 199);
    }

    #[test]
    fn the_longest_entries_still_fit_a_frame() {
        // Four bytes a character, every one at its limit.
        let many: Vec<Entry> = (0..60).map(|_| Entry::Assistant { text: "𝄞".repeat(REPLY_CHARS * 2), provider: "c".into() }).collect();
        for entries in [entries_from(&many, 0), entries_before(&many, 60)] {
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
        let items = entries_from(&entries, 0);
        let kinds: Vec<&str> = items.iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(kinds, ["you", "tool", "result", "reply"]);
        assert_eq!(items[1].text, "Bash · cargo test");
        assert_eq!(items[1].n, 2);
        assert!(items[2].error && items[2].text.chars().count() <= RESULT_CHARS + 1);
        assert_eq!(entries_from(&entries, 4).len(), 1);
        // Long sessions: only the newest, and only what fits in one message.
        let many: Vec<Entry> = (0..500).map(|i| Entry::Assistant { text: format!("{i} {}", "y".repeat(5000)), provider: "c".into() }).collect();
        let items = entries_from(&many, 0);
        assert!(items.len() <= TRANSCRIPT_LAST && !items.is_empty());
        assert_eq!(items.last().unwrap().n, 499);
        assert!(items.iter().map(|e| e.text.len()).sum::<usize>() <= MESSAGE_BYTES);
    }
}
