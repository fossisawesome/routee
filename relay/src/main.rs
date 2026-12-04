//! routee-relay: joins routee and its phones when they can't reach each other directly
//! (docs/relay.md). Both connect out to it over WebSockets behind a reverse proxy; it splices the
//! two streams and reads nothing, because routee's post-quantum link runs end to end inside.
//! The service itself is in the library (src/lib.rs).
//!
//! Two listeners, both meant for loopback behind the proxy:
//! - the relay (`RELAY_LISTEN`, default :47700): `/v1/*` for routee and phones;
//! - the admin page (`ADMIN_LISTEN`, default :47701): invites, instances, revoking, audit log.

use routee_relay::{admin, api, config, db, hub, App};
use std::net::SocketAddr;
use std::sync::Arc;

#[tokio::main]
async fn main() {
    // The image has no shell or curl: docker's healthcheck runs the binary itself.
    if std::env::args().nth(1).as_deref() == Some("--healthcheck") {
        std::process::exit(if healthy().await { 0 } else { 1 });
    }
    let cfg = match config::Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("routee-relay: {e}");
            std::process::exit(2);
        }
    };
    let db = match db::Db::open(&cfg.data_dir.join("relay.sqlite3")) {
        Ok(d) => d,
        Err(e) => {
            eprintln!(
                "routee-relay: can't open the database in {}: {e}. The folder must exist and be writable by the container's user (sudo chown 65532:65532 on the host folder).",
                cfg.data_dir.display()
            );
            std::process::exit(2);
        }
    };
    let admin = admin::AdminState::new(&db);
    let app = Arc::new(App { cfg, db, hub: hub::Hub::default(), admin });

    let relay_addr = app.cfg.relay_listen;
    let admin_addr = app.cfg.admin_listen;
    let relay = tokio::net::TcpListener::bind(relay_addr).await.unwrap_or_else(|e| fail(&format!("can't listen on {relay_addr}: {e}")));
    let admin = tokio::net::TcpListener::bind(admin_addr).await.unwrap_or_else(|e| fail(&format!("can't listen on {admin_addr}: {e}")));
    println!("routee-relay: relay on {relay_addr} (public address {}), admin page on {admin_addr} ({})", app.cfg.relay_url, app.cfg.admin_url);

    hub::spawn_flusher(app.clone());
    let relay_app = api::router(app.clone()).into_make_service_with_connect_info::<SocketAddr>();
    let admin_app = admin::router(app.clone()).into_make_service_with_connect_info::<SocketAddr>();
    let r = tokio::spawn(async move { axum::serve(relay, relay_app).with_graceful_shutdown(stop()).await });
    let a = tokio::spawn(async move { axum::serve(admin, admin_app).with_graceful_shutdown(stop()).await });
    let _ = tokio::join!(r, a);
    app.hub.flush(&app.db);
    println!("routee-relay: stopped");
}

fn fail(msg: &str) -> ! {
    eprintln!("routee-relay: {msg}");
    std::process::exit(2);
}

/// Docker sends SIGTERM on stop.
async fn stop() {
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).expect("signal handler");
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}

/// GET /healthz on the relay port.
async fn healthy() -> bool {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let port = std::env::var("RELAY_LISTEN").ok().and_then(|v| v.rsplit(':').next().and_then(|p| p.parse::<u16>().ok())).unwrap_or(47700);
    let check = async {
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.ok()?;
        s.write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").await.ok()?;
        let mut buf = vec![0u8; 64];
        let n = s.read(&mut buf).await.ok()?;
        Some(buf[..n].starts_with(b"HTTP/1.1 200"))
    };
    matches!(tokio::time::timeout(std::time::Duration::from_secs(3), check).await, Ok(Some(true)))
}
