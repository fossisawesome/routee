//! The whole relay path in one process: redeem an invite, register as a host, connect a phone,
//! and pass bytes both ways. Also the refusals: a used invite, a wrong signature, an offline
//! routee, a revoked instance.

use crate::testing::start;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use ed25519_dalek::pkcs8::EncodePrivateKey;
use ed25519_dalek::Signer;
use futures_util::{SinkExt, StreamExt};
use routee_relay_proto::{self as proto, Control, RedeemReply, RedeemRequest};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

struct Key {
    signing: ed25519_dalek::SigningKey,
    cert: Vec<u8>,
}

fn key() -> Key {
    let signing = ed25519_dalek::SigningKey::from_bytes(&rand::random::<[u8; 32]>());
    let der = signing.to_pkcs8_der().unwrap();
    let kp = rcgen::KeyPair::try_from(der.as_bytes()).unwrap();
    let cert = rcgen::CertificateParams::new(Vec::<String>::new()).unwrap().self_signed(&kp).unwrap();
    Key { signing, cert: cert.der().to_vec() }
}

fn fingerprint(cert: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    proto::hex(&Sha256::digest(cert))
}

/// A tiny HTTP POST, so the tests need no HTTP client.
async fn post(addr: &str, path: &str, body: &str) -> (u16, String) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    let req = format!("POST {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    s.write_all(req.as_bytes()).await.unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    let status = out[9..12].parse().unwrap();
    let body = out.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (status, body)
}

fn redeem_body(k: &Key, invite: &str) -> String {
    let sig = k.signing.sign(&proto::redeem_message(&proto::normalise_invite(invite)));
    serde_json::to_string(&RedeemRequest { invite: invite.into(), name: "test pc".into(), cert: STANDARD.encode(&k.cert), signature: STANDARD.encode(sig.to_bytes()) }).unwrap()
}

#[tokio::test]
async fn invite_host_phone_splice() {
    let (app, addr) = start().await;
    let k = key();
    let fp = fingerprint(&k.cert);
    app.db.add_invite("abcd-efgh-jkmn", "for tests", crate::now(), crate::now() + 3600);

    // A wrong signature is refused, and doesn't use the invite up.
    let other = key();
    let mut forged: RedeemRequest = serde_json::from_str(&redeem_body(&other, "abcd-efgh-jkmn")).unwrap();
    forged.cert = STANDARD.encode(&k.cert);
    let (st, _) = post(&addr, proto::PATH_REDEEM, &serde_json::to_string(&forged).unwrap()).await;
    assert_eq!(st, 400);

    let (st, body) = post(&addr, proto::PATH_REDEEM, &redeem_body(&k, "ABCD efgh jkmn")).await;
    assert_eq!(st, 200, "{body}");
    let reply: RedeemReply = serde_json::from_str(&body).unwrap();
    let secret = STANDARD.decode(&reply.secret).unwrap();
    // Used once.
    let (st, _) = post(&addr, proto::PATH_REDEEM, &redeem_body(&k, "abcd-efgh-jkmn")).await;
    assert_eq!(st, 403);

    // No host yet: a phone is turned away before the upgrade.
    let url = format!("ws://{addr}{}{fp}", proto::PATH_CONNECT);
    assert!(tokio_tungstenite::connect_async(url.as_str()).await.is_err());

    // routee's control socket.
    let (mut ctl, _) = tokio_tungstenite::connect_async(format!("ws://{addr}{}", proto::PATH_HOST)).await.unwrap();
    let Some(Ok(Message::Text(t))) = ctl.next().await else { panic!("no challenge") };
    let Control::Challenge { nonce } = serde_json::from_str(&t).unwrap() else { panic!("not a challenge") };
    let hello = Control::Hello { instance_id: reply.instance_id.clone(), proof: proto::proof(&secret, proto::LABEL_HOST, nonce.as_bytes()) };
    ctl.send(Message::Text(serde_json::to_string(&hello).unwrap().into())).await.unwrap();
    let Some(Ok(Message::Text(t))) = ctl.next().await else { panic!("no ready") };
    assert_eq!(serde_json::from_str::<Control>(&t).unwrap(), Control::Ready { name: "test pc".into() });

    // A phone connects; routee hears about it and accepts.
    let phone = tokio::spawn(async move {
        let (mut ws, _) = tokio_tungstenite::connect_async(url.as_str()).await.unwrap();
        ws.send(Message::Binary(b"hello from the phone".to_vec().into())).await.unwrap();
        let Some(Ok(Message::Binary(b))) = ws.next().await else { panic!("phone got nothing") };
        b.to_vec()
    });
    let Some(Ok(Message::Text(t))) = ctl.next().await else { panic!("no incoming") };
    let Control::Incoming { id } = serde_json::from_str(&t).unwrap() else { panic!("not incoming") };

    // A wrong proof can't take the phone.
    let mut bad = format!("ws://{addr}{}{id}", proto::PATH_ACCEPT).into_client_request().unwrap();
    bad.headers_mut().insert(proto::HEADER_INSTANCE, reply.instance_id.parse().unwrap());
    bad.headers_mut().insert(proto::HEADER_PROOF, "00".repeat(32).parse().unwrap());
    assert!(tokio_tungstenite::connect_async(bad).await.is_err());

    let mut req = format!("ws://{addr}{}{id}", proto::PATH_ACCEPT).into_client_request().unwrap();
    req.headers_mut().insert(proto::HEADER_INSTANCE, reply.instance_id.parse().unwrap());
    req.headers_mut().insert(proto::HEADER_PROOF, proto::proof(&secret, proto::LABEL_ACCEPT, id.as_bytes()).parse().unwrap());
    let (mut host, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    let Some(Ok(Message::Binary(b))) = host.next().await else { panic!("host got nothing") };
    assert_eq!(&b[..], b"hello from the phone");
    host.send(Message::Binary(b"hello from routee".to_vec().into())).await.unwrap();
    assert_eq!(phone.await.unwrap(), b"hello from routee");
    drop(host);

    // Revoking closes the control socket with a reason, and the old secret stops working.
    assert!(app.db.revoke(&reply.instance_id));
    app.hub.kick(&reply.instance_id, "revoked");
    let mut refused = false;
    while let Some(Ok(m)) = ctl.next().await {
        if let Message::Text(t) = m {
            refused |= matches!(serde_json::from_str::<Control>(&t), Ok(Control::Refused { .. }));
        }
    }
    assert!(refused);
    let (mut ctl, _) = tokio_tungstenite::connect_async(format!("ws://{addr}{}", proto::PATH_HOST)).await.unwrap();
    let Some(Ok(Message::Text(t))) = ctl.next().await else { panic!("no challenge") };
    let Control::Challenge { nonce } = serde_json::from_str(&t).unwrap() else { panic!() };
    let hello = Control::Hello { instance_id: reply.instance_id.clone(), proof: proto::proof(&secret, proto::LABEL_HOST, nonce.as_bytes()) };
    ctl.send(Message::Text(serde_json::to_string(&hello).unwrap().into())).await.unwrap();
    let Some(Ok(Message::Text(t))) = ctl.next().await else { panic!("no answer") };
    assert!(matches!(serde_json::from_str::<Control>(&t).unwrap(), Control::Refused { .. }));
}
