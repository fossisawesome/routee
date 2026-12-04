//! The relay's public endpoints (routee-relay-proto describes them).

use crate::{hub, now, App};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use futures_util::StreamExt;
use rand::RngCore;
use routee_relay_proto::{self as proto, Control, ErrorReply, RedeemReply, RedeemRequest};
use std::net::SocketAddr;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route(proto::PATH_REDEEM, post(redeem))
        .route(proto::PATH_HOST, get(host))
        .route("/v1/accept/{id}", get(accept))
        .route("/v1/connect/{fingerprint}", get(connect))
        .with_state(app)
}

fn refuse(status: StatusCode, msg: &str) -> Response {
    (status, Json(ErrorReply { error: msg.into() })).into_response()
}

// ---------- redeem ----------

async fn redeem(State(app): State<Arc<App>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, body: axum::body::Bytes) -> Response {
    let ip = app.cfg.client_ip(peer, &headers);
    // Invites are long and random; this only stops someone hammering the endpoint.
    if !app.hub.allow(ip, "redeem", 5.0, 5.0) {
        return refuse(StatusCode::TOO_MANY_REQUESTS, "too many attempts; wait a minute");
    }
    let Ok(req) = serde_json::from_slice::<RedeemRequest>(&body) else {
        return refuse(StatusCode::BAD_REQUEST, "not a redeem request");
    };
    let invite = proto::normalise_invite(&req.invite);
    let name: String = req.name.chars().filter(|c| !c.is_control()).take(64).collect::<String>().trim().to_string();
    let name = if name.is_empty() { "routee".to_string() } else { name };
    let fingerprint = match check_signature(&req, &invite) {
        Ok(fp) => fp,
        Err(e) => {
            app.db.audit(now(), &ip.to_string(), "redeem refused", e);
            return refuse(StatusCode::BAD_REQUEST, e);
        }
    };
    match app.db.redeem(&invite, &fingerprint, &name, now()) {
        Ok((instance_id, generation)) => {
            // A re-registration invalidates the old secret: close the old control socket.
            app.hub.kick(&instance_id, "registered again");
            app.db.audit(now(), &ip.to_string(), "instance joined", &format!("{name} ({})", &fingerprint[..16]));
            let secret = app.cfg.instance_secret(&instance_id, generation);
            Json(RedeemReply { instance_id, secret: STANDARD.encode(secret) }).into_response()
        }
        Err(_) => {
            app.db.audit(now(), &ip.to_string(), "redeem refused", "unknown, used or expired invite");
            refuse(StatusCode::FORBIDDEN, "that invite is unknown, already used or expired")
        }
    }
}

/// Checks the Ed25519 signature over the invite and returns the certificate's fingerprint.
fn check_signature(req: &RedeemRequest, invite: &str) -> Result<String, &'static str> {
    use sha2::{Digest, Sha256};
    let cert = STANDARD.decode(&req.cert).map_err(|_| "the certificate isn't base64")?;
    let sig = STANDARD.decode(&req.signature).map_err(|_| "the signature isn't base64")?;
    let (_, parsed) = x509_parser::parse_x509_certificate(&cert).map_err(|_| "not a certificate")?;
    let spki = parsed.public_key();
    // Ed25519 (RFC 8410): OID 1.3.101.112, a bare 32-byte key.
    if spki.algorithm.algorithm.to_id_string() != "1.3.101.112" {
        return Err("routee's key must be Ed25519");
    }
    let key: [u8; 32] = spki.subject_public_key.data.as_ref().try_into().map_err(|_| "bad Ed25519 key")?;
    let key = ed25519_dalek::VerifyingKey::from_bytes(&key).map_err(|_| "bad Ed25519 key")?;
    let sig = ed25519_dalek::Signature::from_slice(&sig).map_err(|_| "bad signature")?;
    key.verify_strict(&proto::redeem_message(invite), &sig).map_err(|_| "the signature doesn't match routee's key")?;
    Ok(proto::hex(&Sha256::digest(&cert)))
}

// ---------- host (routee's control socket) ----------

async fn host(State(app): State<Arc<App>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, ws: WebSocketUpgrade) -> Response {
    let ip = app.cfg.client_ip(peer, &headers);
    if !app.hub.allow(ip, "host", 10.0, 10.0) {
        return refuse(StatusCode::TOO_MANY_REQUESTS, "too many attempts; wait a minute");
    }
    ws.max_message_size(16 * 1024).on_upgrade(move |socket| run_host(app, socket, ip.to_string()))
}

async fn send_ctl(socket: &mut WebSocket, m: &Control) -> bool {
    socket.send(Message::Text(serde_json::to_string(m).expect("control serialises").into())).await.is_ok()
}

async fn run_host(app: Arc<App>, mut socket: WebSocket, ip: String) {
    let mut nonce = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut nonce);
    let nonce = proto::hex(&nonce);
    if !send_ctl(&mut socket, &Control::Challenge { nonce: nonce.clone() }).await {
        return;
    }
    let hello = tokio::time::timeout(Duration::from_secs(10), socket.next()).await;
    let Ok(Some(Ok(Message::Text(t)))) = hello else { return };
    let Ok(Control::Hello { instance_id, proof }) = serde_json::from_str::<Control>(&t) else { return };
    let inst = app.db.instance(&instance_id).filter(|i| !i.revoked);
    let ok = inst.as_ref().is_some_and(|i| proto::verify(&app.cfg.instance_secret(&i.id, i.generation), proto::LABEL_HOST, nonce.as_bytes(), &proof));
    let Some(inst) = inst.filter(|_| ok) else {
        let _ = send_ctl(&mut socket, &Control::Refused { reason: "this relay doesn't know routee any more: join it again with a new invite".into() }).await;
        app.db.audit(now(), &ip, "host refused", &instance_id.chars().take(36).collect::<String>());
        close_politely(socket).await;
        return;
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Option<Control>>();
    let conn = app.hub.next_conn();
    app.hub.add_host(&inst.fingerprint, hub::Host { instance_id: inst.id.clone(), tx, conn, phones: Default::default() });
    app.db.seen(&inst.id, now());
    if !send_ctl(&mut socket, &Control::Ready { name: inst.name.clone() }).await {
        app.hub.remove_host(&inst.fingerprint, conn);
        return;
    }
    let mut ping = tokio::time::interval_at(tokio::time::Instant::now() + Duration::from_secs(25), Duration::from_secs(25));
    let mut last_heard = tokio::time::Instant::now();
    loop {
        tokio::select! {
            out = rx.recv() => match out {
                Some(Some(m)) => if !send_ctl(&mut socket, &m).await { break },
                // Replaced by a newer socket, or revoked.
                Some(None) | None => break,
            },
            m = socket.next() => match m {
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => last_heard = tokio::time::Instant::now(),
            },
            _ = ping.tick() => {
                if last_heard.elapsed() > Duration::from_secs(90) {
                    break;
                }
                if socket.send(Message::Ping(Default::default())).await.is_err() {
                    break;
                }
                app.db.seen(&inst.id, now());
            }
        }
    }
    app.hub.remove_host(&inst.fingerprint, conn);
    app.db.seen(&inst.id, now());
    close_politely(socket).await;
}

/// Sends a close and waits briefly for the other side's, so what was sent before it (a refusal)
/// isn't lost: closing a socket with unread data resets it on some systems.
pub async fn close_politely(mut socket: WebSocket) {
    let _ = socket.send(Message::Close(None)).await;
    let _ = tokio::time::timeout(Duration::from_secs(2), async {
        while let Some(Ok(m)) = socket.next().await {
            if matches!(m, Message::Close(_)) {
                break;
            }
        }
    })
    .await;
}

// ---------- accept (routee's half of one phone connection) ----------

async fn accept(State(app): State<Arc<App>>, Path(id): Path<String>, headers: HeaderMap, ws: WebSocketUpgrade) -> Response {
    let instance_id = headers.get(proto::HEADER_INSTANCE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let proof = headers.get(proto::HEADER_PROOF).and_then(|v| v.to_str().ok()).unwrap_or("");
    let inst = app.db.instance(&instance_id).filter(|i| !i.revoked);
    let ok = inst.as_ref().is_some_and(|i| proto::verify(&app.cfg.instance_secret(&i.id, i.generation), proto::LABEL_ACCEPT, id.as_bytes(), proof));
    if !ok || !app.hub.is_waiting(&id, &instance_id) {
        return refuse(StatusCode::FORBIDDEN, "no phone is waiting for that");
    }
    ws.max_message_size(proto::MAX_MESSAGE).on_upgrade(move |socket| async move { app.hub.deliver(&id, &instance_id, socket) })
}

// ---------- connect (a phone) ----------

async fn connect(State(app): State<Arc<App>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, Path(fingerprint): Path<String>, ws: WebSocketUpgrade) -> Response {
    let ip = app.cfg.client_ip(peer, &headers);
    if !app.hub.allow(ip, "connect", 20.0, 30.0) {
        return refuse(StatusCode::TOO_MANY_REQUESTS, "too many connections; wait a minute");
    }
    if !proto::is_fingerprint(&fingerprint) {
        return refuse(StatusCode::NOT_FOUND, "routee isn't connected to this relay");
    }
    let Some((instance_id, notify, phones)) = app.hub.host_for(&fingerprint) else {
        return refuse(StatusCode::SERVICE_UNAVAILABLE, "routee isn't connected to this relay");
    };
    if phones.load(Ordering::Relaxed) >= app.cfg.max_phones {
        return refuse(StatusCode::TOO_MANY_REQUESTS, "too many phones are connected to this routee");
    }
    ws.max_message_size(proto::MAX_MESSAGE).on_upgrade(move |phone| async move {
        let id = uuid::Uuid::new_v4().to_string();
        let take = app.hub.wait(&id, &instance_id);
        if notify.send(Some(Control::Incoming { id: id.clone() })).is_err() {
            app.hub.stop_waiting(&id);
            return;
        }
        let host = tokio::time::timeout(Duration::from_secs(proto::ACCEPT_WINDOW_SECS), take).await;
        let Ok(Ok(host)) = host else {
            app.hub.stop_waiting(&id);
            let mut phone = phone;
            let _ = phone.send(Message::Close(None)).await;
            return;
        };
        phones.fetch_add(1, Ordering::Relaxed);
        hub::splice(app.clone(), instance_id, phone, host).await;
        phones.fetch_sub(1, Ordering::Relaxed);
    })
}
