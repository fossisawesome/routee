//! Desktop notifications: a chat that finished or needs an answer while no routee window is in
//! front. They carry the chat's name and why, never anything a model or a tool wrote.

use crate::engine::{Engine, UiEvent};
use tauri::{AppHandle, Manager, UserAttentionType};
use tauri_plugin_notification::NotificationExt;

/// Why `ev` is worth interrupting for, given how the chat's last turn ended.
fn reason(ev: &UiEvent, last: &str) -> Option<&'static str> {
    match ev {
        UiEvent::Permission { .. } => Some("Needs your approval"),
        UiEvent::Busy { busy: false, .. } => Some(match last {
            "error" => "The turn failed",
            "question" => "Has a question for you",
            _ => "Finished",
        }),
        _ => None,
    }
}

pub fn on_event(engine: &Engine, app: &AppHandle, ev: &UiEvent) {
    let session_id = match ev {
        UiEvent::Permission { session_id, .. } | UiEvent::Busy { session_id, busy: false } => session_id,
        _ => return,
    };
    let windows = app.webview_windows();
    if !engine.cfg().notifications || windows.values().any(|w| w.is_focused().unwrap_or(false)) {
        return;
    }
    // A side chat is part of the chat beside it, and a queued prompt means it isn't done yet.
    let Some((title, last)) = engine.alert_info(session_id) else { return };
    if matches!(ev, UiEvent::Busy { .. }) && (engine.is_busy(session_id) || engine.has_queued(session_id)) {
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
    }
}
