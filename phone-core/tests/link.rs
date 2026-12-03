//! End-to-end pairing and reconnection over in-memory streams.

use routee_phone_core::client::{self, Pairing};
use routee_phone_core::frame::{read_frame, recv_msg, send_msg, write_frame, Frame};
use routee_phone_core::proto::Msg;
use routee_phone_core::server::PhoneServer;
use routee_phone_core::{DeviceStore, Error, Identity, MemoryStore, PairingOffer, Secret};
use std::sync::Arc;
use std::time::Duration;

fn server() -> (PhoneServer, Arc<MemoryStore>) {
    let store = Arc::new(MemoryStore::default());
    let s = PhoneServer::new(Identity::generate("routee desktop").unwrap(), store.clone()).unwrap();
    (s, store)
}

fn offer(s: &PhoneServer) -> PairingOffer {
    let o = s.begin_pairing(vec!["100.64.0.1".into()], 47600, Duration::from_secs(300));
    // The phone gets it through the QR code.
    PairingOffer::from_qr(&o.to_qr()).unwrap()
}

async fn pair(s: &PhoneServer, phone: &Identity, o: &PairingOffer) -> (Result<Pairing, Error>, bool) {
    let (a, b) = tokio::io::duplex(1 << 16);
    let (srv, cli) = tokio::join!(s.accept(a), client::pair(b, phone, o, "Pixel 9"));
    (cli.map(|(p, _)| p), srv.is_ok())
}

async fn resume(s: &PhoneServer, phone: &Identity, p: &Pairing) -> (bool, bool) {
    let (a, b) = tokio::io::duplex(1 << 16);
    let (srv, cli) = tokio::join!(s.accept(a), client::connect(b, phone, p));
    (srv.is_ok(), cli.is_ok())
}

#[tokio::test]
async fn pair_then_reconnect_then_talk() {
    let (s, store) = server();
    let phone = Identity::generate("phone").unwrap();
    let o = offer(&s);
    let (p, srv_ok) = pair(&s, &phone, &o).await;
    let p = p.unwrap();
    assert!(srv_ok);
    assert!(!s.pairing_open(), "the token is used up");
    assert_eq!(p.server_fp, s.fingerprint());
    let devices = store.list();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].name, "Pixel 9");
    assert_eq!(devices[0].fingerprint, phone.fingerprint());
    assert_eq!(devices[0].id, p.device_id);

    // Reconnect and exchange messages and audio over the authenticated link.
    let (a, b) = tokio::io::duplex(1 << 16);
    let (srv, cli) = tokio::join!(s.accept(a), client::connect(b, &phone, &p));
    let mut srv = srv.unwrap();
    let mut cli = cli.unwrap();
    assert!(!srv.newly_paired);
    assert_eq!(srv.device.id, p.device_id);

    send_msg(&mut cli, &Msg::Dial { call_id: "c1".into() }).await.unwrap();
    assert_eq!(recv_msg::<_, Msg>(&mut srv.stream).await.unwrap(), Msg::Dial { call_id: "c1".into() });
    write_frame(&mut srv.stream, &Frame::Audio { seq: 7, opus: vec![0xF8, 0xFF, 0xFE] }).await.unwrap();
    assert_eq!(read_frame(&mut cli).await.unwrap(), Frame::Audio { seq: 7, opus: vec![0xF8, 0xFF, 0xFE] });
}

#[tokio::test]
async fn pairing_token_works_once() {
    let (s, store) = server();
    let o = offer(&s);
    assert!(pair(&s, &Identity::generate("p1").unwrap(), &o).await.0.is_ok());
    let (second, srv_ok) = pair(&s, &Identity::generate("p2").unwrap(), &o).await;
    assert!(matches!(second, Err(Error::Denied)));
    assert!(!srv_ok);
    assert_eq!(store.list().len(), 1);
}

#[tokio::test]
async fn wrong_token_is_denied_and_burns_the_offer() {
    let (s, store) = server();
    let real = offer(&s);
    let mut forged = real.clone();
    forged.token = Secret::generate().to_b64();
    assert!(matches!(pair(&s, &Identity::generate("attacker").unwrap(), &forged).await.0, Err(Error::Denied)));
    // The guess used up the window, so even the real offer no longer works.
    assert!(matches!(pair(&s, &Identity::generate("owner").unwrap(), &real).await.0, Err(Error::Denied)));
    assert!(store.list().is_empty());
}

#[tokio::test]
async fn expired_offer_is_denied() {
    let (s, _) = server();
    let o = s.begin_pairing(vec![], 47600, Duration::from_millis(1));
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(matches!(pair(&s, &Identity::generate("late").unwrap(), &o).await.0, Err(Error::Denied)));
}

#[tokio::test]
async fn cancelled_pairing_is_denied() {
    let (s, _) = server();
    let o = offer(&s);
    s.cancel_pairing();
    assert!(matches!(pair(&s, &Identity::generate("p").unwrap(), &o).await.0, Err(Error::Denied)));
}

#[tokio::test]
async fn revoked_device_is_denied() {
    let (s, store) = server();
    let phone = Identity::generate("phone").unwrap();
    let p = pair(&s, &phone, &offer(&s)).await.0.unwrap();
    assert_eq!(resume(&s, &phone, &p).await, (true, true));
    assert!(store.revoke(&p.device_id));
    assert_eq!(resume(&s, &phone, &p).await, (false, false));
}

#[tokio::test]
async fn stolen_key_without_secret_is_denied() {
    let (s, _) = server();
    let phone = Identity::generate("phone").unwrap();
    let mut p = pair(&s, &phone, &offer(&s)).await.0.unwrap();
    p.secret = Secret::generate();
    assert_eq!(resume(&s, &phone, &p).await, (false, false));
}

#[tokio::test]
async fn stolen_secret_without_key_is_denied() {
    let (s, _) = server();
    let phone = Identity::generate("phone").unwrap();
    let p = pair(&s, &phone, &offer(&s)).await.0.unwrap();
    let other = Identity::generate("other").unwrap();
    assert_eq!(resume(&s, &other, &p).await, (false, false));
}

#[tokio::test]
async fn phone_refuses_a_different_routee() {
    let (s, _) = server();
    let (impostor, _) = server();
    let phone = Identity::generate("phone").unwrap();
    let p = pair(&s, &phone, &offer(&s)).await.0.unwrap();
    // Same pairing, but a different server answers: the pinned fingerprint doesn't match.
    let (srv, cli) = resume(&impostor, &phone, &p).await;
    assert!(!srv && !cli);
}

#[tokio::test]
async fn silent_client_times_out() {
    tokio::time::pause();
    let (s, _) = server();
    let (a, _b) = tokio::io::duplex(1 << 16);
    let r = s.accept(a).await;
    assert!(matches!(r, Err(Error::Timeout)));
}
