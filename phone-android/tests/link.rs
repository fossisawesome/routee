//! The Android surface against a real routee-side server on loopback TCP: pairing, reconnecting,
//! routee's voice arriving as PCM, and the phone's microphone and messages reaching routee.
//! This is the part of the Android app that runs without a phone.

use routee_phone::{new_identity, pair, read_offer, visible_text, Link, LinkListener, Message, PhoneError};
use routee_phone_core::audio::{Encoder, FRAME};
use routee_phone_core::frame::{read_frame, send_msg, write_frame, Frame};
use routee_phone_core::proto::Msg;
use routee_phone_core::server::PhoneServer;
use routee_phone_core::{DeviceStore, Identity, MemoryStore};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
struct Heard {
    messages: Mutex<Vec<Message>>,
    samples: Mutex<usize>,
    closed: Mutex<Option<String>>,
}

impl LinkListener for Heard {
    fn on_message(&self, message: Message) {
        self.messages.lock().unwrap().push(message);
    }
    fn on_audio(&self, pcm: Vec<u8>) {
        *self.samples.lock().unwrap() += pcm.len() / 2;
    }
    fn on_closed(&self, reason: String) {
        *self.closed.lock().unwrap() = Some(reason);
    }
}

fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..200 {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("timed out waiting for {what}");
}

#[test]
fn pair_connect_hear_routee_and_talk_back() {
    let (qr_tx, qr_rx) = mpsc::channel::<String>();
    let (got_tx, got_rx) = mpsc::channel::<(usize, Vec<Msg>)>();
    let store = Arc::new(MemoryStore::default());
    let store2 = store.clone();
    // routee's side, on its own runtime.
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async move {
            let server = PhoneServer::new(Identity::generate("routee").unwrap(), store2).unwrap();
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            // A dead address first: the phone has to move on to the next one.
            let offer = server.begin_pairing(vec!["127.0.0.2".into(), "127.0.0.1".into()], port, Duration::from_secs(300));
            qr_tx.send(offer.to_qr()).unwrap();
            let (sock, _) = listener.accept().await.unwrap();
            server.accept(sock).await.expect("pairing");
            let (sock, _) = listener.accept().await.unwrap();
            let mut a = server.accept(sock).await.expect("reconnect");
            assert!(!a.newly_paired);
            // routee speaks: 0.5 s of tone as Opus.
            send_msg(&mut a.stream, &Msg::Speak { call_id: "c".into(), id: 1, text: "hello".into(), audio: true }).await.unwrap();
            let tone: Vec<i16> = (0..FRAME * 25).map(|i| ((i as f32 * 0.05).sin() * 8000.0) as i16).collect();
            let mut enc = Encoder::new().unwrap();
            for (i, opus) in enc.push(&tone).unwrap().into_iter().enumerate() {
                write_frame(&mut a.stream, &Frame::Audio { seq: i as u32 + 1, opus }).await.unwrap();
            }
            send_msg(&mut a.stream, &Msg::SpeakEnd { call_id: "c".into(), id: 1 }).await.unwrap();
            // A ping from routee is answered by the library, not the app.
            send_msg(&mut a.stream, &Msg::Ping { n: 7 }).await.unwrap();
            // The phone talks back.
            let mut frames = 0;
            let mut msgs = vec![];
            while msgs.len() < 3 || frames < 10 {
                match tokio::time::timeout(Duration::from_secs(5), read_frame(&mut a.stream)).await.unwrap().unwrap() {
                    Frame::Audio { .. } => frames += 1,
                    Frame::Control(j) => msgs.push(serde_json::from_slice::<Msg>(&j).unwrap()),
                }
            }
            got_tx.send((frames, msgs)).unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
        });
    });

    let qr = qr_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let offer = read_offer(qr.clone()).unwrap();
    assert_eq!(offer.addrs, ["127.0.0.2", "127.0.0.1"]);
    let me = new_identity("test phone".into()).unwrap();
    let creds = pair(qr.clone(), me.clone(), "test phone".into()).expect("paired");
    assert_eq!(creds.secret.len(), 32);
    assert_eq!(creds.server_fingerprint, offer.fingerprint);
    assert_eq!(store.list()[0].name, "test phone");
    // (A code working only once is tested in phone-core.)
    drop(qr);

    let heard = Arc::new(Heard::default());
    let link = Link::connect(me, creds, heard.clone()).expect("connected");
    wait_for("routee's voice", || heard.messages.lock().unwrap().iter().any(|m| matches!(m, Message::SpeakEnd { .. })));
    let samples = *heard.samples.lock().unwrap();
    assert!(samples >= FRAME * 24, "got {samples} samples of routee's voice");
    assert!(heard.messages.lock().unwrap().iter().all(|m| !matches!(m, Message::Ping { .. })), "pings stay inside the library");

    link.send(Message::Spoken { call_id: "c".into(), id: 1 }).unwrap();
    link.send(Message::LockState { unlocked: true }).unwrap();
    link.send_mic(vec![0; (FRAME * 10 + 100) * 2]).unwrap();
    let (frames, msgs) = got_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(frames, 10, "whole 20 ms frames only");
    assert!(msgs.contains(&Msg::Spoken { call_id: "c".into(), id: 1 }));
    assert!(msgs.contains(&Msg::LockState { unlocked: true }));
    assert!(msgs.contains(&Msg::Pong { n: 7 }));
    wait_for("routee closing", || heard.closed.lock().unwrap().is_some());
    assert!(!link.is_open());
}

#[test]
fn a_revoked_or_unknown_phone_is_denied_and_offline_is_offline() {
    let me = new_identity("p".into()).unwrap();
    let creds = routee_phone::Credentials {
        device_id: "x".into(),
        server_fingerprint: "00".repeat(32),
        secret: vec![1; 32],
        addrs: vec!["127.0.0.1".into()],
        port: 1, // nothing listens here
        relay: None,
    };
    let r = Link::connect(me, creds, Arc::new(Heard::default()));
    assert!(matches!(r, Err(PhoneError::Offline(_))), "{:?}", r.err());
}

#[test]
fn every_message_survives_the_trip_through_kotlin_types() {
    use routee_phone_core::approval::Flag;
    use routee_phone_core::proto::{EntryItem, PendingItem, RingItem, RingReason, SessionItem, ShowKind};
    let all = vec![
        Msg::Ping { n: 1 },
        Msg::Pong { n: 2 },
        Msg::Ring { call_id: "c".into(), items: vec![RingItem { reason: RingReason::TurnFailed, session_id: "s".into(), title: "t".into() }] },
        Msg::Dial { call_id: "c".into() },
        Msg::Answer { call_id: "c".into() },
        Msg::Hangup { call_id: "c".into(), reason: "r".into() },
        Msg::LockState { unlocked: false },
        Msg::Heard { call_id: "c".into(), text: "yes".into(), confidence: 0.85 },
        Msg::Speak { call_id: "c".into(), id: 3, text: "hi".into(), audio: true },
        Msg::SpeakEnd { call_id: "c".into(), id: 3 },
        Msg::Spoken { call_id: "c".into(), id: 3 },
        Msg::StopSpeaking { call_id: "c".into() },
        Msg::Approval { call_id: "c".into(), request_id: "r".into(), tool_name: "Bash".into(), spoken: "s".into(), detail: "d".into(), flags: vec![Flag::Bidi, Flag::ProtectedPath] },
        Msg::Seen { request_id: "r".into() },
        Msg::ApprovalResolved { request_id: "r".into() },
        Msg::Show { call_id: "c".into(), kind: ShowKind::Diff, title: "t".into(), body: "b".into() },
        Msg::Subscribe { on: true },
        Msg::Sessions {
            items: vec![SessionItem { id: "s".into(), title: "t".into(), folder: "f".into(), cwd: "C:/f".into(), busy: true, trusted: false, updated: 9, job: true, project: "f".into(), status: "waiting".into(), pinned: true, archived: true }],
            folders: vec!["C:/f".into()],
        },
        Msg::Pending {
            items: vec![PendingItem {
                request_id: "r".into(),
                session_id: "s".into(),
                session_title: "t".into(),
                tool_name: "Bash".into(),
                summary: "run".into(),
                detail: "{}".into(),
                flags: vec![Flag::Lookalike],
            }],
        },
        Msg::Watch { session_id: Some("s".into()) },
        Msg::Watch { session_id: None },
        Msg::Transcript { session_id: "s".into(), entries: vec![EntryItem { n: 4, kind: "tool".into(), text: "ok".into(), error: false, id: "t".into(), added: 3, removed: 1, sub: true, ts: 7 }], reset: true },
        Msg::Mark { req: 1, session_id: "s".into(), pinned: true, archived: false },
        Msg::Search { req: 2, query: "q".into() },
        Msg::Found { req: 2, ids: vec!["s".into()] },
        Msg::Queue { session_id: "s".into(), items: vec!["a".into()], returned: vec!["b".into()] },
        Msg::Unqueue { req: 3, session_id: "s".into(), index: 0 },
        Msg::Side { req: 4, session_id: "s".into(), open: true },
        Msg::Catalog { models: vec![], commands: vec!["/help".into()], pc: 3 },
        Msg::Checkpoints { session_id: "s".into(), entries: vec![1, 4] },
        Msg::Changes { req: 8, session_id: "s".into() },
        Msg::ChangesResult { req: 8, session_id: "s".into(), state: "ok".into(), message: "m".into(), base: "origin/main".into(), files: vec![routee_phone_core::proto::ChangeItem { path: "a".into(), kind: "new".into(), add: 1, del: 0, note: "binary".into(), diff: "+ x".into() }], more: 2 },
        Msg::Rewind { req: 6, session_id: "s".into(), entry: 4, ts: 7, conversation: true, code: true },
        Msg::Step { session_id: "s".into(), n: 4 },
        Msg::StepDetail { session_id: "s".into(), n: 4, input: "ls".into(), diff: "+ a".into(), output: "o".into(), error: true, running: true },
        Msg::SendPrompt { req: 1, session_id: "s".into(), text: "go".into(), mode: "plan".into(), model: Some("sonnet".into()), effort: Some("low".into()), attachments: vec!["ab".into()] },
        Msg::UploadStart { req: 9, name: "a.png".into(), size: 3 },
        Msg::UploadReady { req: 9, id: "ab".into() },
        Msg::UploadChunk { req: 9, id: "ab".into(), data: "AAEC".into() },
        Msg::UploadEnd { req: 9, id: "ab".into() },
        Msg::UploadDrop { id: "ab".into() },
        Msg::StopTurn { req: 2, session_id: "s".into() },
        Msg::NewSession { req: 3, folder: "C:/f".into() },
        Msg::Decide { req: 4, request_id: "r".into(), allow: false },
        Msg::Chat { req: 5, text: "hi".into() },
        Msg::ChatReply { text: "hello".into() },
        Msg::Done { req: 5, ok: true, message: "Sent.".into(), session_id: None },
    ];
    for m in all {
        let k = Message::from(m.clone());
        assert_eq!(Msg::try_from(k).unwrap(), m);
    }
    assert!(Msg::try_from(Message::Show { call_id: "c".into(), kind: "popup".into(), title: "".into(), body: "".into() }).is_err());
}

#[test]
fn hidden_text_is_written_out() {
    assert_eq!(visible_text("rm -rf ./x\u{202E}txt.exe".into(), false), "rm -rf ./x⟨U+202E⟩txt.exe");
    assert_eq!(visible_text("a\u{200B}b\nc\td".into(), false), "a⟨U+200B⟩b\nc\td");
    assert_eq!(visible_text("p\u{0430}ypal".into(), false), "p\u{0430}ypal");
    assert_eq!(visible_text("p\u{0430}ypal".into(), true), "p⟨U+0430⟩ypal");
}
