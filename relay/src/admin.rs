//! The admin page, modelled on another project but much smaller: one owner account (password
//! and authenticator app), created with a one-time setup token from the container's log; invites;
//! routee instances with revoke; the audit log.
//!
//! Security: no scripts (the content security policy forbids them), session cookie HttpOnly and
//! SameSite=Strict, every POST must come from `ADMIN_URL`'s origin, logins are rate-limited per
//! address and the account locks for 15 minutes after 10 failures.

use crate::page::{self, ago, boxed, button_form, esc, until};
use crate::{now, totp, App};
use argon2::password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::extract::{ConnectInfo, Form, Path, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::Router;
use rand::{Rng, RngCore};
use serde::Deserialize;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const COOKIE: &str = "rr_session";
const SESSION_IDLE: i64 = 30 * 60;
const SESSION_MAX: i64 = 12 * 3600;
const LOCK_AFTER: i64 = 10;
const LOCK_FOR: i64 = 15 * 60;
const MIN_PASSWORD: usize = 12;

pub struct AdminState {
    /// Printed in the log while there's no owner; needed to create one.
    setup_token: Mutex<Option<String>>,
    /// Setup step 2: the account waits for its first authenticator code.
    pending: Mutex<Option<PendingSetup>>,
}

struct PendingSetup {
    username: String,
    password_hash: String,
    totp: [u8; 20],
    at: Instant,
}

impl AdminState {
    pub fn new(db: &crate::db::Db) -> Self {
        let token = if db.owner().is_none() {
            let t = random_code(24);
            println!("routee-relay: no owner account yet. Open the admin page and enter this setup token:");
            println!("routee-relay: setup token: {t}");
            Some(t)
        } else {
            None
        };
        Self { setup_token: Mutex::new(token), pending: Mutex::new(None) }
    }
}

/// Lower-case base32 without lookalikes, grouped in fours: "k7qm-…".
fn random_code(len: usize) -> String {
    const A: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let mut r = rand::thread_rng();
    let raw: String = (0..len).map(|_| A[r.gen_range(0..A.len())] as char).collect();
    raw.as_bytes().chunks(4).map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join("-")
}

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/", get(home))
        .route("/healthz", get(|| async { "ok" }))
        .route("/setup", post(setup))
        .route("/setup/confirm", post(setup_confirm))
        .route("/login", post(login))
        .route("/logout", post(logout))
        .route("/invites", post(create_invite))
        .route("/invites/{id}/delete", post(delete_invite))
        .route("/instances/{id}/revoke", get(revoke_page).post(revoke))
        .with_state(app)
}

// ---------- plumbing ----------

fn html(status: StatusCode, body: String) -> Response {
    let mut r = (status, body).into_response();
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; img-src data:; form-action 'self'; frame-ancestors 'none'; base-uri 'none'"),
    );
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("same-origin"));
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    r
}

fn cookie_token(headers: &HeaderMap) -> Option<String> {
    headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|kv| {
        let (k, v) = kv.trim().split_once('=')?;
        (k == COOKIE && !v.is_empty()).then(|| v.to_string())
    })
}

fn signed_in(app: &App, headers: &HeaderMap) -> bool {
    cookie_token(headers).is_some_and(|t| app.db.session_ok(&t, now(), SESSION_IDLE, SESSION_MAX))
}

/// POSTs only from the admin page itself. Scheme and host are case-insensitive, so compare
/// them that way.
fn same_origin(app: &App, headers: &HeaderMap) -> bool {
    origin_matches(&app.cfg.admin_url, headers)
}

fn origin_matches(admin_url: &str, headers: &HeaderMap) -> bool {
    let want = admin_url.to_ascii_lowercase();
    match headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        Some(o) => o.to_ascii_lowercase() == want,
        None => headers.get(header::REFERER).and_then(|v| v.to_str().ok()).map(str::to_ascii_lowercase).is_some_and(|r| r == want || r.starts_with(&format!("{want}/"))),
    }
}

/// Where the browser says the request came from, for the refusal message.
fn sent_from(headers: &HeaderMap) -> String {
    let get = |h| headers.get(h).and_then(|v: &HeaderValue| v.to_str().ok());
    match (get(header::ORIGIN), get(header::REFERER)) {
        (Some(o), _) => o.to_string(),
        (None, Some(r)) => r.to_string(),
        (None, None) => "nowhere (no Origin or Referer header)".into(),
    }
}

/// Usually means ADMIN_URL doesn't match the address in the browser, so say both: the admin
/// address isn't secret, and the other one is the visitor's own.
fn forbidden(app: &App, headers: &HeaderMap) -> Response {
    let from = sent_from(headers);
    eprintln!("routee-relay: refused an admin POST from {from}; ADMIN_URL is {}", app.cfg.admin_url);
    let body = format!(
        "<div>That request didn't come from this page.</div><div class=\"dim\">The browser sent it from <b>{}</b>, but ADMIN_URL is <b>{}</b>. If this is your admin page, set ADMIN_URL to the address in the address bar and restart the relay.</div>",
        page::esc(&from),
        page::esc(&app.cfg.admin_url)
    );
    html(StatusCode::FORBIDDEN, page::layout("refused", "", &boxed("refused", "bad", &body), "✗ refused"))
}

fn new_session(app: &App) -> Response {
    let mut t = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut t);
    let token = routee_relay_proto::hex(&t);
    app.db.add_session(&token, now());
    let secure = if app.cfg.admin_url.starts_with("https://") { "; Secure" } else { "" };
    let mut r = Redirect::to("/").into_response();
    r.headers_mut().insert(header::SET_COOKIE, HeaderValue::from_str(&format!("{COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={SESSION_MAX}{secure}")).unwrap());
    r
}

fn hash_password(p: &str) -> String {
    Argon2::default().hash_password(p.as_bytes(), &SaltString::generate(&mut OsRng)).expect("hashing can't fail").to_string()
}

fn password_ok(hash: &str, p: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|h| Argon2::default().verify_password(p.as_bytes(), &h).is_ok())
}

/// A hash to check against when there's nothing to check, so a wrong username takes as long.
fn dummy_hash() -> &'static str {
    static H: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    H.get_or_init(|| hash_password("routee-relay dummy password"))
}

fn ip(app: &App, peer: SocketAddr, headers: &HeaderMap) -> String {
    app.cfg.client_ip(peer, headers).to_string()
}

// ---------- pages ----------

async fn home(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if app.db.owner().is_none() {
        return setup_page(None);
    }
    if !signed_in(&app, &headers) {
        return login_page(None);
    }
    dashboard(&app, None, None)
}

fn setup_page(error: Option<&str>) -> Response {
    let err = error.map(|e| format!(r#"<div class="err">✗ {}</div>"#, esc(e))).unwrap_or_default();
    let body = format!(
        r#"<div class="col" style="max-width:520px">{}</div>"#,
        boxed(
            "first run · create the owner account",
            "focus",
            &format!(
                r#"<div class="dim">The setup token is in the container's log: <span class="acc">docker compose -f compose.relay.yaml logs relay | grep -i setup</span></div>
{err}
<form method="post" action="/setup" class="kv" style="margin-top:10px">
<label for="t">setup token</label><input class="field" id="t" name="token" autocomplete="off" required>
<label for="u">username</label><input class="field" id="u" name="username" autocomplete="username" required maxlength="32">
<label for="p">password</label><input class="field" id="p" name="password" type="password" autocomplete="new-password" required minlength="{MIN_PASSWORD}">
<label for="p2">again</label><input class="field" id="p2" name="password2" type="password" autocomplete="new-password" required>
<span></span><div class="row"><button class="btn solid" type="submit">next: authenticator</button></div>
</form>"#
            )
        )
    );
    html(StatusCode::OK, page::layout("setup", "", &body, "○ no owner account yet"))
}

fn login_page(error: Option<&str>) -> Response {
    let err = error.map(|e| format!(r#"<div class="err">✗ {}</div>"#, esc(e))).unwrap_or_default();
    let body = format!(
        r#"<div class="col" style="max-width:460px">{}</div>"#,
        boxed(
            "sign in",
            "",
            &format!(
                r#"{err}<form method="post" action="/login" class="kv">
<label for="u">username</label><input class="field" id="u" name="username" autocomplete="username" required>
<label for="p">password</label><input class="field" id="p" name="password" type="password" autocomplete="current-password" required>
<label for="c">code</label><input class="field" id="c" name="code" inputmode="numeric" autocomplete="one-time-code" required maxlength="7" placeholder="from your authenticator app">
<span></span><div class="row"><button class="btn solid" type="submit">sign in</button></div>
</form>"#
            )
        )
    );
    html(StatusCode::OK, page::layout("sign in", "", &body, "○ signed out"))
}

fn dashboard(app: &App, new_invite: Option<(String, String, i64)>, notice: Option<&str>) -> Response {
    let t = now();
    let online = app.hub.online();
    let instances = app.db.instances();
    let invites = app.db.open_invites(t);
    let month = crate::db::month(t);
    let phones: usize = online.values().sum();
    let relay_host = routee_relay_proto::host_of(&app.cfg.relay_url);

    let mut left = String::new();
    left += &boxed(
        "relay",
        "focus",
        &format!(
            r#"<div class="kv"><label>address</label><span class="acc bold">{}</span><label>routee online</label><span>{}</span><label>phones now</label><span>{}</span></div>
<div class="dim">People enter this address and an invite in routee's phone tab ▸ relay.</div>"#,
            esc(relay_host),
            if online.is_empty() { r#"<span class="dim">○ none</span>"#.to_string() } else { format!(r#"<span class="ok">● {}</span>"#, online.len()) },
            phones,
        ),
    );
    if let Some((code, note, expires)) = &new_invite {
        left += &boxed(
            "new invite · shown once",
            "focus",
            &format!(
                r#"<div>Send these to {who}. The invite works once.</div>
<div class="code"><span class="dim">relay  </span>{relay}<br><span class="dim">invite </span><span class="big">{code}</span></div>
<div class="dim">expires {exp}</div>"#,
                who = if note.is_empty() { "the person".to_string() } else { esc(note) },
                relay = esc(relay_host),
                code = esc(code),
                exp = esc(&until(t, *expires)),
            ),
        );
    }
    left += &boxed(
        "invite someone",
        "",
        r#"<form method="post" action="/invites" class="kv">
<label for="n">for</label><input class="field" id="n" name="note" maxlength="64" placeholder="who it's for (shown on this page)">
<label for="h">expires</label><select class="field" id="h" name="hours"><option value="1">in 1 hour</option><option value="24">in 24 hours</option><option value="48" selected>in 48 hours</option><option value="168">in 7 days</option><option value="720">in 30 days</option></select>
<span></span><div class="row"><button class="btn solid" type="submit">create invite</button></div>
</form>"#,
    );
    let inv_rows: String = invites
        .iter()
        .map(|i| {
            format!(
                "<tr><td>{}</td><td class=\"dim\">{}</td><td>{}</td><td>{}</td></tr>",
                if i.note.is_empty() { "<span class=\"dim\">—</span>".into() } else { esc(&i.note) },
                esc(&ago(t, Some(i.created))),
                esc(&until(t, i.expires)),
                button_form(&format!("/invites/{}/delete", i.id), "delete", ""),
            )
        })
        .collect();
    left += &boxed(
        &format!("open invites · {}", invites.len()),
        "",
        &if invites.is_empty() {
            r#"<div class="dim">None. Used and expired invites drop off.</div>"#.to_string()
        } else {
            format!(r#"<div class="scroll-x"><table class="tui"><tr><th>for</th><th>made</th><th>expires</th><th></th></tr>{inv_rows}</table></div>"#)
        },
    );

    let mut right = String::new();
    let inst_rows: String = instances
        .iter()
        .map(|i| {
            let fp = i.fingerprint.chars().take(16).collect::<String>();
            let fp = fp.as_bytes().chunks(4).map(|c| std::str::from_utf8(c).unwrap()).collect::<Vec<_>>().join(" ");
            let status = if i.revoked {
                r#"<span class="err">✗ revoked</span>"#.to_string()
            } else if let Some(p) = online.get(&i.id) {
                format!(r#"<span class="ok">● online</span> <span class="dim">· {p} phone{}</span>"#, if *p == 1 { "" } else { "s" })
            } else {
                r#"<span class="dim">○ offline</span>"#.to_string()
            };
            let action = if i.revoked { String::new() } else { format!(r#"<a href="/instances/{}/revoke">revoke</a>"#, esc(&i.id)) };
            format!(
                r#"<tr><td>{}<div class="dim">{}</div></td><td class="dim">{fp} …</td><td>{status}</td><td class="dim">{}</td><td>{}</td><td>{action}</td></tr>"#,
                esc(&i.name),
                esc(&i.note),
                esc(&ago(t, i.last_seen)),
                esc(&page::bytes(app.db.traffic(&i.id, &month))),
            )
        })
        .collect();
    right += &boxed(
        &format!("routee instances · {}", instances.len()),
        "",
        &if instances.is_empty() {
            r#"<div class="dim">No routee has joined yet. Create an invite and enter it in routee's phone tab.</div>"#.to_string()
        } else {
            format!(r#"<div class="scroll-x"><table class="tui"><tr><th>name</th><th>key</th><th>status</th><th>seen</th><th>this month</th><th></th></tr>{inst_rows}</table></div>"#)
        },
    );
    let audit: String = app
        .db
        .audit_log(40)
        .iter()
        .map(|a| format!(r#"<tr><td class="dim">{}</td><td>{}</td><td>{}</td><td class="dim">{}</td></tr>"#, esc(&page::when(a.at)), esc(&a.action), esc(&a.detail), esc(&a.ip)))
        .collect();
    right += &boxed("audit log", "", &format!(r#"<div class="scroll-x"><table class="tui"><tr><th>when (UTC)</th><th>what</th><th>detail</th><th>from</th></tr>{audit}</table></div>"#));

    let notice = notice.map(|n| format!(r#"<div class="col" style="flex-basis:100%">{}</div>"#, boxed("done", "", &format!("<div class=\"ok\">✓ {}</div>", esc(n))))).unwrap_or_default();
    let body = format!(r#"{notice}<div class="col">{left}</div><div class="col">{right}</div>"#);
    let signout = button_form("/logout", "sign out", "");
    let status = format!("{} · {} routee online · {} phones", if online.is_empty() { "○" } else { "●" }, online.len(), phones);
    html(StatusCode::OK, page::layout("admin", &signout, &body, &esc(&status)))
}

// ---------- setup ----------

#[derive(Deserialize)]
struct SetupForm {
    token: String,
    username: String,
    password: String,
    password2: String,
}

async fn setup(State(app): State<Arc<App>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, Form(f): Form<SetupForm>) -> Response {
    if !same_origin(&app, &headers) {
        return forbidden(&app, &headers);
    }
    if app.db.owner().is_some() {
        return Redirect::to("/").into_response();
    }
    if !app.hub.allow(app.cfg.client_ip(peer, &headers), "setup", 5.0, 5.0) {
        return setup_page(Some("too many attempts; wait a minute"));
    }
    let want = app.admin.setup_token.lock().unwrap().clone().unwrap_or_default();
    if want.is_empty() || routee_relay_proto::normalise_invite(&f.token) != routee_relay_proto::normalise_invite(&want) {
        return setup_page(Some("that setup token is wrong; copy it from the container's log"));
    }
    let username = f.username.trim().to_lowercase();
    if username.is_empty() || username.len() > 32 || !username.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')) {
        return setup_page(Some("a username is letters, digits, dots, dashes and underscores, at most 32"));
    }
    if f.password.chars().count() < MIN_PASSWORD {
        return setup_page(Some("the password needs at least 12 characters"));
    }
    if f.password != f.password2 {
        return setup_page(Some("the two passwords differ"));
    }
    let secret = totp::new_secret();
    let uri = totp::uri(&username, &secret);
    *app.admin.pending.lock().unwrap() = Some(PendingSetup { username: username.clone(), password_hash: hash_password(&f.password), totp: secret, at: Instant::now() });
    confirm_page(&uri, &secret, None)
}

fn confirm_page(uri: &str, secret: &[u8], error: Option<&str>) -> Response {
    let qr = qrcode::QrCode::new(uri.as_bytes())
        .map(|c| c.render::<qrcode::render::svg::Color>().min_dimensions(200, 200).quiet_zone(false).build())
        .unwrap_or_default();
    let err = error.map(|e| format!(r#"<div class="err">✗ {}</div>"#, esc(e))).unwrap_or_default();
    let body = format!(
        r#"<div class="col" style="max-width:520px">{}</div>"#,
        boxed(
            "first run · authenticator",
            "focus",
            &format!(
                r#"<div>Scan this with your authenticator app, then enter the code it shows.</div>
<div class="qr">{qr}</div>
<div class="dim">or enter the key by hand:</div><div class="code">{key}</div>
{err}
<form method="post" action="/setup/confirm" class="kv">
<label for="c">code</label><input class="field" id="c" name="code" inputmode="numeric" autocomplete="one-time-code" required maxlength="7">
<span></span><div class="row"><button class="btn solid" type="submit">create the account</button></div>
</form>"#,
                key = esc(&totp::base32(secret)),
            )
        )
    );
    html(StatusCode::OK, page::layout("setup", "", &body, "○ no owner account yet"))
}

#[derive(Deserialize)]
struct CodeForm {
    code: String,
}

async fn setup_confirm(State(app): State<Arc<App>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, Form(f): Form<CodeForm>) -> Response {
    if !same_origin(&app, &headers) {
        return forbidden(&app, &headers);
    }
    let mut pending = app.admin.pending.lock().unwrap();
    let Some(p) = pending.as_ref().filter(|p| p.at.elapsed() < Duration::from_secs(600)) else {
        *pending = None;
        drop(pending);
        return setup_page(Some("that took too long; start again"));
    };
    let Some(step) = totp::check(&p.totp, &f.code, now(), 0) else {
        let uri = totp::uri(&p.username, &p.totp);
        let secret = p.totp;
        drop(pending);
        return confirm_page(&uri, &secret, Some("that code is wrong; check the phone's clock and try the next one"));
    };
    let sealed = totp::seal(&app.cfg.totp_key(), &p.totp);
    if !app.db.create_owner(&p.username, &p.password_hash, &sealed, step, now()) {
        drop(pending);
        return Redirect::to("/").into_response();
    }
    let who = p.username.clone();
    *pending = None;
    drop(pending);
    *app.admin.setup_token.lock().unwrap() = None;
    app.db.audit(now(), &ip(&app, peer, &headers), "owner created", &who);
    println!("routee-relay: owner account {who} created; the setup token no longer works");
    new_session(&app)
}

// ---------- sign in / out ----------

#[derive(Deserialize)]
struct LoginForm {
    username: String,
    password: String,
    code: String,
}

async fn login(State(app): State<Arc<App>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, Form(f): Form<LoginForm>) -> Response {
    if !same_origin(&app, &headers) {
        return forbidden(&app, &headers);
    }
    let from = ip(&app, peer, &headers);
    if !app.hub.allow(app.cfg.client_ip(peer, &headers), "login", 10.0, 5.0) {
        return login_page(Some("too many attempts from here; wait a few minutes"));
    }
    let Some(owner) = app.db.owner() else { return Redirect::to("/").into_response() };
    let t = now();
    if owner.locked_until > t {
        let _ = password_ok(dummy_hash(), &f.password);
        return login_page(Some("this account is locked after too many failed sign-ins; try again in 15 minutes"));
    }
    let user_ok = f.username.trim().to_lowercase() == owner.username;
    let pass_ok = password_ok(if user_ok { &owner.password_hash } else { dummy_hash() }, &f.password) && user_ok;
    let step = totp::open(&app.cfg.totp_key(), &owner.totp_sealed).and_then(|s| totp::check(&s, &f.code, t, owner.totp_last_step));
    match (pass_ok, step) {
        (true, Some(step)) => {
            app.db.login_ok(step);
            app.db.audit(t, &from, "signed in", &owner.username);
            new_session(&app)
        }
        _ => {
            app.db.login_failed(LOCK_AFTER, t + LOCK_FOR);
            app.db.audit(t, &from, "sign-in failed", "");
            login_page(Some("wrong username, password or code"))
        }
    }
}

async fn logout(State(app): State<Arc<App>>, headers: HeaderMap) -> Response {
    if !same_origin(&app, &headers) {
        return forbidden(&app, &headers);
    }
    if let Some(t) = cookie_token(&headers) {
        app.db.end_session(&t);
    }
    let mut r = Redirect::to("/").into_response();
    r.headers_mut().insert(header::SET_COOKIE, HeaderValue::from_static("rr_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0"));
    r
}

// ---------- invites and instances ----------

#[derive(Deserialize)]
struct InviteForm {
    #[serde(default)]
    note: String,
    hours: i64,
}

async fn create_invite(State(app): State<Arc<App>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, Form(f): Form<InviteForm>) -> Response {
    if !same_origin(&app, &headers) {
        return forbidden(&app, &headers);
    }
    if !signed_in(&app, &headers) {
        return login_page(None);
    }
    let hours = f.hours.clamp(1, 720);
    let note: String = f.note.chars().filter(|c| !c.is_control()).take(64).collect::<String>().trim().to_string();
    let code = random_code(20);
    let t = now();
    let expires = t + hours * 3600;
    app.db.add_invite(&code, &note, t, expires);
    app.db.audit(t, &ip(&app, peer, &headers), "invite created", &format!("for {}, {hours} h", if note.is_empty() { "—" } else { &note }));
    dashboard(&app, Some((code, note, expires)), None)
}

async fn delete_invite(State(app): State<Arc<App>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if !same_origin(&app, &headers) {
        return forbidden(&app, &headers);
    }
    if !signed_in(&app, &headers) {
        return login_page(None);
    }
    if app.db.delete_invite(&id) {
        app.db.audit(now(), &ip(&app, peer, &headers), "invite deleted", "");
    }
    Redirect::to("/").into_response()
}

async fn revoke_page(State(app): State<Arc<App>>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if !signed_in(&app, &headers) {
        return login_page(None);
    }
    let Some(inst) = app.db.instance(&id).filter(|i| !i.revoked) else { return Redirect::to("/").into_response() };
    let body = format!(
        r#"<div class="col" style="max-width:560px">{}</div>"#,
        boxed(
            &format!("revoke {}?", inst.name),
            "bad",
            &format!(
                r#"<div>routee on that PC is cut off at once, and its phones can't reach it through this relay. It can only join again with a new invite.</div>
<div class="row" style="margin-top:10px"><a class="btn" href="/" style="text-decoration:none;display:inline-flex;align-items:center">cancel</a>{}</div>"#,
                button_form(&format!("/instances/{}/revoke", inst.id), "revoke", "danger")
            )
        )
    );
    html(StatusCode::OK, page::layout("revoke", "", &body, "revoking"))
}

async fn revoke(State(app): State<Arc<App>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if !same_origin(&app, &headers) {
        return forbidden(&app, &headers);
    }
    if !signed_in(&app, &headers) {
        return login_page(None);
    }
    let name = app.db.instance(&id).map(|i| i.name).unwrap_or_default();
    if app.db.revoke(&id) {
        app.hub.kick(&id, "revoked by the relay's owner");
        app.db.audit(now(), &ip(&app, peer, &headers), "instance revoked", &name);
        return dashboard(&app, None, Some(&format!("{name} is revoked")));
    }
    Redirect::to("/").into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_grouped() {
        let c = random_code(20);
        assert_eq!(c.len(), 24);
        assert_eq!(c.matches('-').count(), 4);
        assert!(!c.contains(['0', '1', 'o', 'l', 'i']));
    }

    #[test]
    fn origin_check() {
        let h = |k: header::HeaderName, v: &str| {
            let mut m = HeaderMap::new();
            m.insert(k, HeaderValue::from_str(v).unwrap());
            m
        };
        let url = "https://relay-admin.example.com";
        assert!(origin_matches(url, &h(header::ORIGIN, "https://relay-admin.example.com")));
        assert!(origin_matches(url, &h(header::ORIGIN, "https://Relay-Admin.Example.com")));
        assert!(origin_matches(url, &h(header::REFERER, "https://relay-admin.example.com/setup")));
        assert!(!origin_matches(url, &h(header::ORIGIN, "https://relay-admin.lan.example.com")));
        assert!(!origin_matches(url, &h(header::ORIGIN, "http://relay-admin.example.com")));
        assert!(!origin_matches(url, &h(header::REFERER, "https://relay-admin.example.com.evil.net/")));
        assert!(!origin_matches(url, &HeaderMap::new()));
        assert_eq!(sent_from(&HeaderMap::new()), "nowhere (no Origin or Referer header)");
    }

    #[test]
    fn passwords_hash_and_verify() {
        let h = hash_password("correct horse battery");
        assert!(password_ok(&h, "correct horse battery"));
        assert!(!password_ok(&h, "wrong"));
    }
}
