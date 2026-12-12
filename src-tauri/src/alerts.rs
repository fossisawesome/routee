//! Desktop notifications: a chat that finished or needs an answer while no routee window is in
//! front. They carry the chat's name and why, never anything a model or a tool wrote.

use crate::engine::{Engine, UiEvent};
use tauri::{AppHandle, Manager, UserAttentionType};
use tauri_plugin_notification::NotificationExt;

/// Why `ev` is worth interrupting for, given how the chat's last turn ended.
fn reason(ev: &UiEvent, last: &str) -> Option<&'static str> {
    match ev {
        UiEvent::Permission { .. } => Some("Needs your approval"),
        UiEvent::Question { .. } => Some("Has a question for you"),
        UiEvent::Busy { busy: false, .. } => Some(match last {
            "error" => "The turn failed",
            "question" => "Has a question for you",
            _ => "Finished",
        }),
        _ => None,
    }
}

/// Whether `ev` ends a turn of a chat that isn't done: another turn runs, or a prompt waits.
fn goes_on(ev: &UiEvent, busy: bool, queued: bool) -> bool {
    matches!(ev, UiEvent::Busy { .. }) && (busy || queued)
}

pub fn on_event(engine: &Engine, app: &AppHandle, ev: &UiEvent) {
    let session_id = match ev {
        UiEvent::Permission { session_id, .. } | UiEvent::Question { session_id, .. } | UiEvent::Busy { session_id, busy: false } => session_id,
        _ => return,
    };
    let windows = app.webview_windows();
    if !engine.cfg().notifications || windows.values().any(|w| w.is_focused().unwrap_or(false)) {
        return;
    }
    // A side chat is part of the chat beside it, and a queued prompt means it isn't done yet.
    let Some((title, last)) = engine.alert_info(session_id) else { return };
    if goes_on(ev, engine.is_busy(session_id), engine.has_queued(session_id)) {
        return;
    }
    let Some(why) = reason(ev, last) else { return };
    for w in windows.values() {
        let _ = w.request_user_attention(Some(UserAttentionType::Informational));
    }
    let _ = app.notification().builder().title(title).body(why).show();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_why_and_nothing_else() {
        let done = UiEvent::Busy { session_id: "s".into(), busy: false };
        assert_eq!(reason(&done, ""), Some("Finished"));
        assert_eq!(reason(&done, "error"), Some("The turn failed"));
        assert_eq!(reason(&done, "question"), Some("Has a question for you"));
        assert_eq!(reason(&UiEvent::Busy { session_id: "s".into(), busy: true }, ""), None);
        assert_eq!(reason(&UiEvent::Sessions, ""), None);
        let asked = UiEvent::Question { request_id: "q".into(), session_id: "s".into(), questions: vec![], expires: 0 };
        assert_eq!(reason(&asked, ""), Some("Has a question for you"));
    }

    #[test]
    fn a_chat_that_is_still_going_is_not_called_finished() {
        let done = UiEvent::Busy { session_id: "s".into(), busy: false };
        assert!(goes_on(&done, true, false), "the next turn had already started");
        assert!(goes_on(&done, false, true), "a prompt was waiting");
        assert!(!goes_on(&done, false, false));
        let ask = UiEvent::Permission { request_id: "r".into(), session_id: "s".into(), tool_name: "Bash".into(), input: serde_json::json!({}) };
        assert!(!goes_on(&ask, true, true), "an approval always needs an answer");
    }
}
