//! The relay transport (docs/relay.md): WebSocket connections to a self-hosted routee-relay, made
//! into byte streams the existing link runs over unchanged. The relay only joins two streams;
//! the post-quantum TLS link with pinned keys and the pairing secret is still end to end.
//!
//! - Phones: [`connect_phone`], then [`crate::client::pair`] or [`crate::client::connect`] on it.
//! - routee: [`redeem`] once to join with an invite, then [`Host::open`] for the control socket, [`Host::next`] for each waiting phone, then
//!   [`accept`] and [`crate::server::PhoneServer::accept`] on it.
//!
//! The WebSocket itself runs over TLS to the reverse proxy in front of the relay, checked against
//! the Mozilla root certificates, preferring X25519MLKEM768 when the proxy offers it. That outer
//! layer only hides metadata; call content doesn't depend on it.

use crate::{Error, Identity, Result};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use futures_util::{Sink, SinkExt, Stream, StreamExt};
use routee_relay_proto::{self as proto, Control};
use rustls::ClientConfig;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{ready, Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
/// How long routee's control socket may hear nothing from the relay, which pings every 25 s.
pub const HOST_SILENCE: Duration = Duration::from_secs(90);

/// A byte stream of any kind, so a link over TCP and a link over the relay can be handled alike.
pub trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}
pub type BoxIo = Box<dyn Io>;

/// TLS for the WebSocket: the default aws-lc-rs groups (X25519MLKEM768 first, classical
/// fallback: this is the reverse proxy's certificate, not routee's), Mozilla's roots.
fn tls() -> Arc<ClientConfig> {
    static CFG: std::sync::OnceLock<Arc<ClientConfig>> = std::sync::OnceLock::new();
    CFG.get_or_init(|| {
        let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        let cfg = ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .expect("TLS 1.3 is supported")
            .with_root_certificates(roots)
            .with_no_client_auth();
        Arc::new(cfg)
    })
    .clone()
}

fn ws_config() -> WebSocketConfig {
    let mut c = WebSocketConfig::default();
    c.max_message_size = Some(proto::MAX_MESSAGE);
    c.max_frame_size = Some(proto::MAX_MESSAGE);
    c
}

/// Opens a WebSocket to `relay` + `path`, with extra headers.
async fn open(relay: &str, path: &str, headers: &[(&str, String)]) -> Result<Ws> {
    let base = proto::normalise_url(relay).map_err(Error::Protocol)?;
    let mut req = format!("{base}{path}").into_client_request().map_err(|e| Error::Protocol(format!("relay address: {e}")))?;
    for (k, v) in headers {
        let name = tungstenite::http::HeaderName::from_bytes(k.as_bytes()).map_err(|e| Error::Protocol(e.to_string()))?;
        req.headers_mut().insert(name, v.parse().map_err(|_| Error::Protocol("bad header value".into()))?);
    }
    let fut = tokio_tungstenite::connect_async_tls_with_config(req, Some(ws_config()), true, Some(Connector::Rustls(tls())));
    match tokio::time::timeout(OPEN_TIMEOUT, fut).await {
        Err(_) => Err(Error::RelayOffline(format!("the relay at {} didn't answer", proto::host_of(&base)))),
        Ok(Ok((ws, _))) => Ok(ws),
        Ok(Err(tungstenite::Error::Http(resp))) => {
            let status = resp.status().as_u16();
            let detail = resp
                .body()
                .as_ref()
                .and_then(|b| serde_json::from_slice::<proto::ErrorReply>(b).ok())
                .map(|e| e.error)
                .unwrap_or_else(|| format!("HTTP {status}"));
            // Never Denied: the relay sends no 403 on these paths, so one comes from the proxy in
            // front (an access list), and Denied would tell the phone to pair again.
            Err(Error::RelayOffline(if status == 403 { format!("the proxy in front of the relay refused the connection ({detail})") } else { detail }))
        }
        Ok(Err(e)) => Err(Error::RelayOffline(format!("can't reach the relay at {}: {e}", proto::host_of(&base)))),
    }
}

/// A relay address as the user typed it, made into `wss://host[:port]`; an error says what's
/// wrong with it.
pub fn normalise(input: &str) -> std::result::Result<String, String> {
    proto::normalise_url(input)
}

/// The host part of a relay address, for messages.
pub fn host_of(url: &str) -> &str {
    proto::host_of(url)
}

/// What joining a relay gives routee: its id there and the secret that proves it. The secret goes
/// in the keychain.
pub struct Joined {
    pub instance_id: String,
    pub secret: Vec<u8>,
}

/// Joins a relay with an invite from its admin page: proves routee's identity key by signing the
/// invite, and gets an id and secret back. [`Error::Denied`] for an unknown, used or expired
/// invite. Joining again with the same identity replaces the old secret.
pub async fn redeem(relay: &str, invite: &str, name: &str, identity: &Identity) -> Result<Joined> {
    let base = proto::normalise_url(relay).map_err(Error::Protocol)?;
    let invite = proto::normalise_invite(invite);
    if invite.is_empty() {
        return Err(Error::Protocol("enter the invite".into()));
    }
    let req = proto::RedeemRequest {
        invite: invite.clone(),
        name: name.into(),
        cert: STANDARD.encode(identity.cert_der()),
        signature: STANDARD.encode(identity.sign(&proto::redeem_message(&invite))?),
    };
    let body = serde_json::to_vec(&req).expect("serialises");
    let (status, reply) = tokio::time::timeout(OPEN_TIMEOUT, post(&base, proto::PATH_REDEEM, &body))
        .await
        .map_err(|_| Error::RelayOffline(format!("the relay at {} didn't answer", proto::host_of(&base))))??;
    if status == 200 {
        let r: proto::RedeemReply = serde_json::from_slice(&reply).map_err(|_| Error::Protocol("the relay's answer didn't make sense: is that a routee relay?".into()))?;
        let secret = STANDARD.decode(&r.secret).map_err(|_| Error::Protocol("the relay sent a bad secret".into()))?;
        return Ok(Joined { instance_id: r.instance_id, secret });
    }
    let detail = serde_json::from_slice::<proto::ErrorReply>(&reply).map(|e| e.error).unwrap_or_else(|_| format!("HTTP {status}: is that a routee relay?"));
    Err(match status {
        403 => Error::Denied,
        400 => Error::Protocol(detail),
        _ => Error::RelayOffline(detail),
    })
}

/// A minimal HTTP/1.0 POST (1.0, so the answer is never chunked), over the same TLS as the
/// WebSockets. Returns the status and body.
async fn post(base: &str, path: &str, body: &[u8]) -> Result<(u16, Vec<u8>)> {
    let secure = base.starts_with("wss://");
    let authority = proto::host_of(base);
    let (host, port) = match authority.rsplit_once(':').filter(|(_, p)| p.parse::<u16>().is_ok() && !authority.ends_with(']')) {
        Some((h, p)) => (h.to_string(), p.parse::<u16>().unwrap()),
        None => (authority.to_string(), if secure { 443 } else { 80 }),
    };
    let unreachable = |e: std::io::Error| Error::RelayOffline(format!("can't reach the relay at {authority}: {e}"));
    let tcp = TcpStream::connect((host.trim_start_matches('[').trim_end_matches(']'), port)).await.map_err(unreachable)?;
    let head = format!("POST {path} HTTP/1.0\r\nHost: {authority}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
    let mut raw = Vec::new();
    if secure {
        let name = rustls::pki_types::ServerName::try_from(host.trim_start_matches('[').trim_end_matches(']').to_string()).map_err(|_| Error::Protocol("bad relay host name".into()))?;
        let mut tls = tokio_rustls::TlsConnector::from(tls()).connect(name, tcp).await.map_err(unreachable)?;
        tls.write_all(head.as_bytes()).await?;
        tls.write_all(body).await?;
        tls.flush().await?;
        read_all(&mut tls, &mut raw).await?;
    } else {
        let mut tcp = tcp;
        tcp.write_all(head.as_bytes()).await?;
        tcp.write_all(body).await?;
        read_all(&mut tcp, &mut raw).await?;
    }
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(|| Error::RelayOffline("the relay's answer was cut off".into()))?;
    let status = std::str::from_utf8(&raw[..split]).ok().and_then(|h| h.split(' ').nth(1)).and_then(|c| c.parse().ok()).ok_or_else(|| Error::RelayOffline("not an HTTP answer: is that a routee relay?".into()))?;
    Ok((status, raw[split + 4..].to_vec()))
}

/// Reads to the end, up to 64 KiB. A TLS peer that closes without close_notify still counts as
/// the end: the body length is checked by parsing it.
async fn read_all<S: AsyncRead + Unpin>(s: &mut S, out: &mut Vec<u8>) -> Result<()> {
    let mut buf = [0u8; 4096];
    loop {
        match s.read(&mut buf).await {
            Ok(0) => return Ok(()),
            Ok(n) => {
                out.extend_from_slice(&buf[..n]);
                if out.len() > 64 * 1024 {
                    return Err(Error::Protocol("the relay's answer is too long".into()));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(e.into()),
        }
    }
}

/// A phone's connection to routee through the relay. Pair or reconnect over it as usual.
pub async fn connect_phone(relay: &str, routee_fingerprint: &str) -> Result<WsIo> {
    if !proto::is_fingerprint(routee_fingerprint) {
        return Err(Error::Protocol("not a routee fingerprint".into()));
    }
    Ok(WsIo::new(open(relay, &format!("{}{routee_fingerprint}", proto::PATH_CONNECT), &[]).await?))
}

/// routee's half of the connection for a waiting phone ([`Host::next`]).
pub async fn accept(relay: &str, instance_id: &str, secret: &[u8], id: &str) -> Result<WsIo> {
    let proof = proto::proof(secret, proto::LABEL_ACCEPT, id.as_bytes());
    let ws = open(relay, &format!("{}{id}", proto::PATH_ACCEPT), &[(proto::HEADER_INSTANCE, instance_id.to_string()), (proto::HEADER_PROOF, proof)]).await?;
    Ok(WsIo::new(ws))
}

/// routee's control socket on the relay.
pub struct Host {
    ws: Ws,
    /// The name the relay has for this routee.
    pub name: String,
}

impl Host {
    /// Connects and proves the relay secret. [`Error::RelayRefused`] when the relay no longer
    /// knows this routee (revoked, or registered again from elsewhere).
    pub async fn open(relay: &str, instance_id: &str, secret: &[u8]) -> Result<Self> {
        let mut ws = open(relay, proto::PATH_HOST, &[]).await?;
        let nonce = match next_control(&mut ws, OPEN_TIMEOUT).await? {
            Control::Challenge { nonce } => nonce,
            Control::Refused { reason } => return Err(Error::RelayRefused(reason)),
            other => return Err(Error::Protocol(format!("unexpected from the relay: {other:?}"))),
        };
        let hello = Control::Hello { instance_id: instance_id.into(), proof: proto::proof(secret, proto::LABEL_HOST, nonce.as_bytes()) };
        ws.send(Message::text(serde_json::to_string(&hello).expect("serialises"))).await.map_err(io)?;
        match next_control(&mut ws, OPEN_TIMEOUT).await? {
            Control::Ready { name } => Ok(Self { ws, name }),
            Control::Refused { reason } => Err(Error::RelayRefused(reason)),
            other => Err(Error::Protocol(format!("unexpected from the relay: {other:?}"))),
        }
    }

    /// Waits for the next phone and returns its id for [`accept`], for as long as it takes.
    /// Errors when the socket ends, or when the relay has sent nothing at all (it pings every
    /// 25 s) for [`HOST_SILENCE`]. Ping replies go out while this is waiting.
    pub async fn next(&mut self) -> Result<String> {
        loop {
            let m = tokio::time::timeout(HOST_SILENCE, self.ws.next()).await.map_err(|_| Error::RelayOffline("the relay went quiet".into()))?;
            match m {
                Some(Ok(Message::Text(t))) => match serde_json::from_str(t.as_str()).map_err(|e| Error::Protocol(format!("relay message: {e}")))? {
                    Control::Incoming { id } => return Ok(id),
                    Control::Refused { reason } => return Err(Error::RelayRefused(reason)),
                    _ => {}
                },
                Some(Ok(Message::Close(_))) | None => return Err(Error::RelayOffline("the relay closed the connection".into())),
                Some(Ok(_)) => {} // pings (answered by the library), pongs
                Some(Err(e)) => return Err(io(e)),
            }
        }
    }
}

async fn next_control(ws: &mut Ws, wait: Duration) -> Result<Control> {
    let deadline = tokio::time::Instant::now() + wait;
    loop {
        let m = tokio::time::timeout_at(deadline, ws.next()).await.map_err(|_| Error::RelayOffline("the relay went quiet".into()))?;
        match m {
            Some(Ok(Message::Text(t))) => return serde_json::from_str(t.as_str()).map_err(|e| Error::Protocol(format!("relay message: {e}"))),
            Some(Ok(Message::Close(_))) | None => return Err(Error::RelayOffline("the relay closed the connection".into())),
            Some(Ok(_)) => {} // pings (answered by the library), pongs
            Some(Err(e)) => return Err(io(e)),
        }
    }
}

fn io(e: tungstenite::Error) -> Error {
    match e {
        tungstenite::Error::Io(e) => Error::Io(e),
        other => Error::RelayOffline(format!("relay connection: {other}")),
    }
}

/// A WebSocket as a byte stream: writes become binary messages, binary messages are read back
/// as bytes. Anything else from the relay is skipped; a close is the end of the stream.
pub struct WsIo {
    ws: Ws,
    buf: Vec<u8>,
    pos: usize,
}

impl WsIo {
    fn new(ws: Ws) -> Self {
        Self { ws, buf: Vec::new(), pos: 0 }
    }
}

fn to_io(e: tungstenite::Error) -> std::io::Error {
    match e {
        tungstenite::Error::Io(e) => e,
        tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed => std::io::ErrorKind::BrokenPipe.into(),
        other => std::io::Error::other(other),
    }
}

impl AsyncRead for WsIo {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, out: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        loop {
            if self.pos < self.buf.len() {
                let n = (self.buf.len() - self.pos).min(out.remaining());
                let start = self.pos;
                out.put_slice(&self.buf[start..start + n]);
                self.pos += n;
                return Poll::Ready(Ok(()));
            }
            match ready!(Pin::new(&mut self.ws).poll_next(cx)) {
                Some(Ok(Message::Binary(b))) => {
                    self.buf = b.to_vec();
                    self.pos = 0;
                }
                Some(Ok(Message::Close(_))) | None => return Poll::Ready(Ok(())), // end of stream
                Some(Ok(_)) => {}
                Some(Err(tungstenite::Error::ConnectionClosed)) => return Poll::Ready(Ok(())),
                Some(Err(e)) => return Poll::Ready(Err(to_io(e))),
            }
        }
    }
}

impl AsyncWrite for WsIo {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, data: &[u8]) -> Poll<std::io::Result<usize>> {
        ready!(Pin::new(&mut self.ws).poll_ready(cx)).map_err(to_io)?;
        let n = data.len().min(proto::MAX_MESSAGE);
        Pin::new(&mut self.ws).start_send(Message::binary(data[..n].to_vec())).map_err(to_io)?;
        Poll::Ready(Ok(n))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.ws).poll_flush(cx).map_err(to_io)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.ws).poll_close(cx).map_err(to_io)
    }
}
