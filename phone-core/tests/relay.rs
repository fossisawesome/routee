//! Pairing and calling through the real relay (docs/relay.md): routee joins with an invite and
//! holds its control socket; the phone pairs and reconnects through it. The post-quantum link
//! runs end to end inside the relay's WebSockets.

use routee_phone_core::client;
use routee_phone_core::frame::{recv_msg, send_msg};
use routee_phone_core::proto::Msg;
use routee_phone_core::relay;
use routee_phone_core::server::PhoneServer;
use routee_phone_core::{Error, Identity, MemoryStore, PairingOffer};
use std::sync::Arc;
use std::time::Duration;

#[tokio::test]
async fn pair_and_talk_through_the_relay() {
    let (app, addr) = routee_relay::testing::start().await;
    let url = format!("ws://{addr}");
    routee_relay::testing::invite(&app, "test-invite-0001");

    let routee = Identity::generate("routee desktop").unwrap();
    let server = Arc::new(PhoneServer::new(routee.clone(), Arc::new(MemoryStore::default())).unwrap());

    // Joining: a wrong invite is refused; the right one gives an id and secret, once.
    assert!(matches!(relay::redeem(&url, "nope", "test pc", &routee).await, Err(Error::Denied)));
    let joined = relay::redeem(&url, "TEST invite 0001", "test pc", &routee).await.unwrap();
    assert!(matches!(relay::redeem(&url, "test-invite-0001", "test pc", &routee).await, Err(Error::Denied)));

    // routee offline: the phone hears so at once.
    let err = relay::connect_phone(&url, &server.fingerprint()).await.err().unwrap();
    assert!(matches!(err, Error::RelayOffline(_)), "{err:?}");

    // routee's host loop, as the desktop app runs it.
    let mut host = relay::Host::open(&url, &joined.instance_id, &joined.secret).await.unwrap();
    assert_eq!(host.name, "test pc");
    let (srv, (url2, id2, secret2)) = (server.clone(), (url.clone(), joined.instance_id.clone(), joined.secret.clone()));
    let host_task = tokio::spawn(async move {
        loop {
            // Ends when the relay refuses routee (revoked, below).
            let Ok(id) = host.next().await else { break };
            let io = relay::accept(&url2, &id2, &secret2, &id).await.unwrap();
            let srv = srv.clone();
            tokio::spawn(async move {
                let Ok(mut a) = srv.accept(io).await else { return };
                // Echo one message back, so the test sees both directions.
                if let Ok(m) = recv_msg::<_, Msg>(&mut a.stream).await {
                    let _ = send_msg(&mut a.stream, &m).await;
                }
            });
        }
    });

    // The phone pairs from the QR code, which names only the relay.
    let phone = Identity::generate("phone").unwrap();
    let offer = server.begin_relay_pairing(url.clone(), Duration::from_secs(300));
    let offer = PairingOffer::from_qr(&offer.to_qr()).unwrap();
    assert!(offer.addrs.is_empty());
    let relay_url = offer.relay.clone().unwrap();
    let io = relay::connect_phone(&relay_url, &offer.server_fp).await.unwrap();
    let (pairing, mut link) = client::pair(io, &phone, &offer, "Pixel 9").await.unwrap();
    assert_eq!(pairing.server_fp, server.fingerprint());
    send_msg(&mut link, &Msg::Dial { call_id: "c0".into() }).await.unwrap();
    assert_eq!(recv_msg::<_, Msg>(&mut link).await.unwrap(), Msg::Dial { call_id: "c0".into() });
    drop(link);

    // Later: reconnect through the relay and talk.
    let io = relay::connect_phone(&relay_url, &pairing.server_fp).await.unwrap();
    let mut link = client::connect(io, &phone, &pairing).await.unwrap();
    send_msg(&mut link, &Msg::Dial { call_id: "c1".into() }).await.unwrap();
    assert_eq!(recv_msg::<_, Msg>(&mut link).await.unwrap(), Msg::Dial { call_id: "c1".into() });

    // A stranger who knows routee's fingerprint gets through the relay but not past the link.
    let stranger = Identity::generate("stranger").unwrap();
    let io = relay::connect_phone(&relay_url, &pairing.server_fp).await.unwrap();
    assert!(client::connect(io, &stranger, &pairing).await.is_err());

    // Revoked on the relay: the host is told, and the secret no longer opens a control socket.
    assert!(app.db.revoke(&joined.instance_id));
    app.hub.kick(&joined.instance_id, "revoked");
    tokio::time::timeout(Duration::from_secs(5), host_task).await.expect("the host hears it's revoked").unwrap();
    let err = relay::Host::open(&url, &joined.instance_id, &joined.secret).await.err().unwrap();
    assert!(matches!(err, Error::RelayRefused(_)), "{err:?}");
}

/// routee's control socket stays open while nothing happens: the relay's pings (every 25 s)
/// keep it alive on both sides. Slow, so run by hand: `cargo test --test relay -- --ignored`.
#[tokio::test]
#[ignore]
async fn idle_control_socket_stays_open() {
    let (app, addr) = routee_relay::testing::start().await;
    let url = format!("ws://{addr}");
    routee_relay::testing::invite(&app, "idle-invite");
    let routee = Identity::generate("routee desktop").unwrap();
    let joined = relay::redeem(&url, "idle-invite", "test pc", &routee).await.unwrap();
    let mut host = relay::Host::open(&url, &joined.instance_id, &joined.secret).await.unwrap();
    let idle = relay::HOST_SILENCE + Duration::from_secs(60);
    assert!(tokio::time::timeout(idle, host.next()).await.is_err(), "the control socket ended while idle");
    // Still connected: a phone gets through.
    let fp = routee.fingerprint();
    let phone = tokio::spawn(async move { relay::connect_phone(&url, &fp).await.map(|_| ()) });
    assert!(tokio::time::timeout(Duration::from_secs(5), host.next()).await.unwrap().is_ok());
    drop(phone);
}
