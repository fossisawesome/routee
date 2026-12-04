//! Control messages.
//!
//! Authentication runs once, right after the TLS handshake ([`AuthRequest`] → [`AuthReply`]).
//! After that, both sides exchange [`Msg`]s and audio frames.

use crate::approval::Flag;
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

/// Why routee is ringing the phone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RingReason {
    Approval,
    TurnFinished,
    TurnFailed,
    Clarify,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RingItem {
    pub reason: RingReason,
    pub session_id: String,
    pub title: String,
}

/// What a [`Msg::Show`] puts on the phone screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShowKind {
    Reply,
    Diff,
    Sessions,
    Notice,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Msg {
    Ping { n: u64 },
    Pong { n: u64 },
    /// routee → phone: start ringing. Several pending items share one call.
    Ring { call_id: String, items: Vec<RingItem> },
    /// phone → routee: the user is calling routee.
    Dial { call_id: String },
    /// phone → routee: the user answered a ring.
    Answer { call_id: String },
    /// Either side ends the call.
    Hangup { call_id: String, reason: String },
    /// phone → routee: whether the phone is unlocked. Approving and starting turns need `true`.
    LockState { unlocked: bool },
    /// routee → phone: what Whisper heard, shown on screen. `confidence` is 0–1.
    Heard { call_id: String, text: String, confidence: f32 },
    /// routee → phone: text routee is speaking (also shown as a caption). `id` counts up within
    /// a call; the phone reports it back in [`Msg::Spoken`]. With `audio`, routee streams the
    /// voice as audio frames right after this message, ending with [`Msg::SpeakEnd`]; without
    /// it, the phone says `text` with its own voice.
    Speak { call_id: String, id: u64, text: String, audio: bool },
    /// routee → phone: the audio for `Speak` `id` is complete.
    SpeakEnd { call_id: String, id: u64 },
    /// phone → routee: `Speak` `id` finished playing, or was cut off. An answer to an approval
    /// only counts if it starts after its prompt finished, so routee's own voice (which can
    /// contain "yes") is never taken as the answer.
    Spoken { call_id: String, id: u64 },
    /// routee → phone: stop speaking now (barge-in).
    StopSpeaking { call_id: String },
    /// routee → phone: an approval is waiting. `spoken` is said aloud. `detail` is the exact raw
    /// input shown on screen. If `flags` isn't empty, the user must look at the screen.
    Approval { call_id: String, request_id: String, tool_name: String, spoken: String, detail: String, flags: Vec<Flag> },
    /// phone → routee: the user tapped "I've looked" on the screen for this approval. routee
    /// won't accept a spoken yes to a flagged approval until this arrives, and the phone must
    /// be unlocked.
    Seen { request_id: String },
    /// routee → phone: an approval was answered (by voice, at the PC, or it timed out); clear it
    /// from the screen.
    ApprovalResolved { request_id: String },
    /// routee → phone: something to show (full reply, a diff, the session list…).
    Show { call_id: String, kind: ShowKind, title: String, body: String },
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
}
