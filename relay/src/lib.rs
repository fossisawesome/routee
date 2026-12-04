//! routee-relay: joins routee and its phones when they can't reach each other directly
//! (docs/relay.md). Both connect out to it over WebSockets behind a reverse proxy; it splices the
//! two streams and reads nothing, because routee's post-quantum link runs end to end inside.
//!
//! Two listeners, both meant for loopback behind the proxy:
//! - the relay (`RELAY_LISTEN`, default :47700): `/v1/*` for routee and phones;
//! - the admin page (`ADMIN_LISTEN`, default :47701): invites, instances, revoking, audit log.
//!
//! The binary is `src/main.rs`; this library exists so phone-core can test its relay transport
//! against the real relay (feature `testing`).

pub mod admin;
pub mod api;
pub mod config;
pub mod db;
pub mod hub;
mod page;
mod totp;
#[cfg(test)]
mod flow_tests;

pub struct App {
    pub cfg: config::Config,
    pub db: db::Db,
    pub hub: hub::Hub,
    pub admin: admin::AdminState,
}

/// Seconds since the Unix epoch.
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// A relay on a random loopback port with an in-memory database, for tests.
#[cfg(any(test, feature = "testing"))]
pub mod testing {
    use super::*;
    use std::net::SocketAddr;
    use std::sync::Arc;

    /// Starts the relay's public endpoints; returns the app and `127.0.0.1:port`.
    pub async fn start() -> (Arc<App>, String) {
        let cfg = config::Config::for_tests(std::env::temp_dir());
        let db = db::Db::memory();
        let admin = admin::AdminState::new(&db);
        let app = Arc::new(App { cfg, db, hub: hub::Hub::default(), admin });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let svc = api::router(app.clone()).into_make_service_with_connect_info::<SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, svc).await.unwrap() });
        (app, format!("127.0.0.1:{}", addr.port()))
    }

    /// Adds an invite that's good for an hour.
    pub fn invite(app: &App, code: &str) {
        app.db.add_invite(code, "for tests", now(), now() + 3600);
    }
}
