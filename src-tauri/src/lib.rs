//! routee: a minimal, TUI-style harness around Claude Code and Codex.

mod accounts;
mod artificial_analysis;
mod alerts;
mod agent_tools;
mod artifacts;
mod browse;
mod checkpoint;
mod claude;
mod codex;
mod config;
mod design;
mod engine;
mod gitview;
#[allow(dead_code)] // wired into the agent loop in the next part of step 2
mod guard;
mod llm;
mod mcp;
mod memory;
mod net;
pub mod mcp_server;
mod optimize;
mod phone;
mod proc_util;
mod judge_eval;
mod questions;
mod ranking;
mod router;
mod redact;
mod router_log;
mod router_heuristic;
mod router_stats;
mod seal;
mod skills;
mod store;
mod themes;
mod usage;
mod trust;

use config::{Account, Config, McpServer};
use engine::{Engine, PermReply, UiEvent};
use serde::Serialize;
use std::sync::Arc;
use tauri::{Manager, State};
use tauri_plugin_window_state::StateFlags;

type Eng<'a> = State<'a, Arc<Engine>>;
type Res<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

// ---------- config ----------

#[tauri::command]
fn get_config(e: Eng) -> Config {
    e.cfg()
}

#[tauri::command]
fn save_config(e: Eng, cfg: Config) -> Res<()> {
    // Trusted folders change only through the trust commands, so a settings save made from an
    // older copy of the config can't bring back trust the user has since removed.
    e.update_cfg(|c| {
        let trusted = std::mem::take(&mut c.trusted_folders);
        // Phone settings change only through the phone commands, for the same reason: a stale
        // copy must not turn the phone link back on or change where routee listens.
        let phone = std::mem::take(&mut c.phone);
        *c = cfg;
        c.trusted_folders = trusted;
        c.phone = phone;
    })
    .map_err(err)?;
    e.emit(UiEvent::Accounts);
    // Other windows pick the change up too.
    e.emit(UiEvent::Config { summary: String::new() });
    Ok(())
}

#[derive(Serialize)]
struct ToolStatus {
    claude_path: Option<String>,
    claude_version: Option<String>,
    codex_path: Option<String>,
    codex_version: Option<String>,
    routee_home: String,
}

#[tauri::command]
async fn check_tools(e: Eng<'_>) -> Res<ToolStatus> {
    let cfg = e.cfg();
    Ok(ToolStatus {
        claude_path: proc_util::resolve_program(&cfg.claude_path).map(|p| p.display().to_string()),
        claude_version: proc_util::version(&cfg.claude_path).await,
        codex_path: proc_util::resolve_program(&cfg.codex.path).map(|p| p.display().to_string()),
        codex_version: proc_util::version(&cfg.codex.path).await,
        routee_home: config::routee_home().display().to_string(),
    })
}

// ---------- sessions ----------

#[tauri::command]
fn list_sessions(e: Eng) -> Vec<store::SessionSummary> {
    let mut list = store::list();
    for s in &mut list {
        if let Some(live) = e.live_status(&s.id) {
            s.status = live.into();
        }
    }
    list
}

#[tauri::command]
fn get_session(e: Eng, id: String) -> Res<store::Session> {
    e.session(&id).map_err(err)
}

#[tauri::command]
fn new_session(e: Eng, cwd: Option<String>) -> Res<store::Session> {
    e.new_session(cwd.unwrap_or_default()).map_err(err)
}

#[tauri::command]
fn set_session_cwd(e: Eng, id: String, cwd: String) -> Res<store::Session> {
    e.set_session_cwd(&id, cwd).map_err(err)
}

/// What is in a folder, for routee's own file picker. Read-only.
#[tauri::command]
async fn list_dir(path: Option<String>) -> Res<browse::Listing> {
    browse::list(path.as_deref())
}

#[tauri::command]
fn new_scratch_folder(e: Eng) -> Res<String> {
    e.new_scratch_folder().map_err(err)
}

#[tauri::command]
fn delete_session(e: Eng, id: String) -> Res<()> {
    e.delete_session(&id).map_err(err)
}

#[tauri::command]
fn set_session_route_rule(e: Eng, id: String, rule: Option<router::RouteRule>) -> Res<()> {
    e.set_session_route_rule(&id, rule).map_err(err)
}

#[tauri::command]
fn rename_session(e: Eng, id: String, title: String) -> Res<()> {
    e.rename_session(&id, &title).map_err(err)
}

#[tauri::command]
fn mark_session(e: Eng, id: String, pinned: bool, archived: bool) -> Res<()> {
    e.mark_session(&id, pinned, archived).map_err(err)
}

#[tauri::command]
async fn search_chats(query: String) -> Res<Vec<String>> {
    tauri::async_runtime::spawn_blocking(move || store::search(&query)).await.map_err(|x| x.to_string())
}

#[tauri::command]
async fn rewind_session(e: Eng<'_>, id: String, entry: usize, ts: Option<i64>, conversation: bool, code: bool) -> Res<()> {
    e.inner().clone().rewind(&id, entry, ts, conversation, code).await.map_err(err)
}

#[tauri::command]
fn is_busy(e: Eng, id: String) -> bool {
    e.is_busy(&id)
}

/// Runs the prompt, or queues it when the session is busy. Returns true when it was queued.
/// `model` and `effort` are the model and effort pickers; `attachments` are absolute file paths.
#[tauri::command]
fn send_prompt(
    e: Eng,
    session_id: String,
    prompt: String,
    mode: String,
    model: Option<String>,
    effort: Option<String>,
    attachments: Option<Vec<String>>,
) -> Res<bool> {
    let effort = match effort.as_deref().filter(|s| !s.is_empty()) {
        Some(s) => Some(router::Effort::parse(s).ok_or_else(|| format!("unknown effort '{s}'"))?),
        None => None,
    };
    let opts = engine::SendOpts { pin: model, effort, attachments: attachments.unwrap_or_default() };
    Ok(e.submit(session_id, prompt, mode, opts))
}

#[tauri::command]
async fn stop_turn(e: Eng<'_>, session_id: String) -> Res<()> {
    e.stop(&session_id).await;
    Ok(())
}

/// The prompts waiting behind a session's running turn.
#[tauri::command]
fn queued_prompts(e: Eng, session_id: String) -> Vec<String> {
    e.queued(&session_id)
}

/// Takes one waiting prompt off the queue without running it.
#[tauri::command]
fn unqueue_prompt(e: Eng, session_id: String, index: usize) -> bool {
    e.unqueue(&session_id, index)
}

/// Prompts taken off a session's queue without running (a stop, an error, a question), for its
/// prompt box. Taking them clears them, so only one window gets them.
#[tauri::command]
fn take_returned(e: Eng, session_id: String) -> Vec<String> {
    e.take_returned(&session_id)
}

/// The slash commands Claude Code offered on its last run, for the `/` menu.
#[tauri::command]
fn claude_commands() -> Vec<String> {
    Engine::claude_commands()
}

/// Opens another routee window. Every window shares one engine, so they all stay in step.
/// Async on purpose: building a window from a sync command deadlocks on Windows (WebView2).
#[tauri::command]
async fn new_window(app: tauri::AppHandle) -> Res<()> {
    open_window(&app).map_err(err)
}

fn open_window(app: &tauri::AppHandle) -> tauri::Result<()> {
    let n = app.webview_windows().len();
    let label = (n..).map(|i| format!("main-{i}")).find(|l| app.get_webview_window(l).is_none()).unwrap_or_default();
    let window = tauri::WebviewWindowBuilder::new(app, label, tauri::WebviewUrl::App("index.html".into()))
        .title("routee")
        .inner_size(1280.0, 820.0)
        .min_inner_size(720.0, 480.0)
        .background_color(tauri::window::Color(0x0d, 0x0f, 0x12, 0xff));
    // The page draws the title bar (as tauri.conf.json and tauri.macos.conf.json do for the first
    // window).
    #[cfg(not(target_os = "macos"))]
    let window = window.decorations(false);
    #[cfg(target_os = "macos")]
    let window = window.title_bar_style(tauri::TitleBarStyle::Overlay).hidden_title(true);
    window.build()?;
    Ok(())
}

/// Questions agents are waiting on, for a window that opens or reloads while one waits.
#[tauri::command]
fn pending_questions(e: Eng) -> Vec<questions::Asked> {
    e.pending_questions()
}

/// The user's answer to a question: one reply per question, in order. None dismisses it.
#[tauri::command]
fn answer_question(e: Eng, request_id: String, replies: Option<Vec<routee_phone_core::question::Reply>>) -> Res<()> {
    e.answer_question(&request_id, replies)
}

#[tauri::command]
fn respond_permission(e: Eng, request_id: String, allow: bool, always: bool, message: Option<String>) {
    e.resolve_permission(&request_id, PermReply { allow, always, message: message.unwrap_or_default() });
}

// ---------- router ----------

#[tauri::command]
async fn route_preview(e: Eng<'_>, prompt: String, mode: String, session_id: Option<String>) -> Res<router::Decision> {
    let session = session_id.as_deref().map(|id| e.session(id)).transpose().map_err(err)?;
    Ok(e.route_for(&prompt, &mode, 0, &[], 0, None, None, session.as_ref(), true).await.0)
}

#[tauri::command]
async fn route_estimate(e: Eng<'_>, prompt: String, mode: String, session_id: Option<String>, model: Option<String>, effort: Option<router::Effort>) -> Res<serde_json::Value> {
    let session = session_id.as_deref().map(|id| e.session(id)).transpose().map_err(err)?;
    let (d, _, _) = e.route_with_options(&prompt, &mode, 0, &[], 0, model.as_deref(), effort, session.as_ref(), true, true).await;
    let m = Engine::model_entry(&e.cfg(), &d.model);
    let input = session.as_ref().map(|s| router::conversation_tokens(&s.entries).max(s.context_tokens)).unwrap_or(0) + (prompt.chars().count() as u64).div_ceil(4);
    let cost = match (m.price_in, m.price_out) {
        (Some(i), Some(o)) if m.provider != "claude" && m.provider != "codex" => Some(router::api_cost(Some(i), Some(o), input, 1000)),
        _ => None,
    };
    Ok(serde_json::json!({"decision": d, "cost_usd": cost}))
}

#[tauri::command]
fn route_feedback(e: Eng<'_>, session_id: String, route_id: String, direction: String) -> Res<()> {
    e.route_feedback(&session_id, &route_id, &direction).map_err(err)
}

#[tauri::command]
fn judge_health(e: Eng<'_>) -> serde_json::Value {
    let cfg = e.cfg();
    let chain = e.judge_chain(&cfg);
    let rows: Vec<_> = e.state().model_stats.into_iter().filter(|(_, s)| s.judge_calls > 0).map(|(model, s)| serde_json::json!({"model":model,"calls":s.judge_calls,"failures":s.judge_failures,"avg_ms":s.judge_ms / u64::from(s.judge_calls)})).collect();
    serde_json::json!({"chain":chain,"models":rows})
}

#[tauri::command]
async fn export_route_log(model: String) -> Res<Option<String>> {
    let rows = tauri::async_runtime::spawn_blocking(crate::router_stats::load_rows).await.map_err(err)?;
    let text = rows.iter().filter(|r| model.is_empty() || r.decision["model"] == model).map(|r| serde_json::json!({"decision":r.decision,"outcome":r.outcome,"followup":r.followup}).to_string()).collect::<Vec<_>>().join("\n");
    let dir = config::routee_home().join("outputs").join("78f09c0e-4ce0-4cf2-88f8-f3bd302f42b7");
    std::fs::create_dir_all(&dir).map_err(err)?;
    let file = dir.join(format!("route-log-{}.jsonl", uuid::Uuid::new_v4()));
    std::fs::write(&file, text).map_err(err)?;
    Ok(Some(file.display().to_string()))
}

/// Extension for a pasted image: only the formats the models take; anything else becomes png.
fn pasted_ext(ext: &str) -> &'static str {
    match ext.trim().trim_start_matches('.').to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => "jpg",
        "gif" => "gif",
        "webp" => "webp",
        _ => "png",
    }
}

const MAX_IMAGE_BYTES: usize = 25 * 1024 * 1024;

/// Saves an image pasted into the prompt box so it can be attached like a picked file.
/// Body is the raw bytes; the `ext` header names the format.
#[tauri::command]
fn save_pasted_image(request: tauri::ipc::Request<'_>) -> Res<String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else { return Err("expected raw image bytes".into()) };
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return Err("image is empty or too large".into());
    }
    let ext = request.headers().get("ext").and_then(|v| v.to_str().ok()).unwrap_or("png");
    let dir = config::routee_home().join("pasted");
    std::fs::create_dir_all(&dir).map_err(err)?;
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let path = dir.join(format!("pasted-{ms}.{}", pasted_ext(ext)));
    std::fs::write(&path, bytes).map_err(err)?;
    Ok(path.to_string_lossy().into_owned())
}

/// Bytes of an attached image, for the thumbnail. Image files only, size-capped.
#[tauri::command]
fn read_image_file(path: String) -> Res<tauri::ipc::Response> {
    let ext = std::path::Path::new(&path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "gif" | "webp") {
        return Err("not an image".into());
    }
    let bytes = std::fs::read(&path).map_err(err)?;
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err("image too large for a preview".into());
    }
    Ok(tauri::ipc::Response::new(bytes))
}

#[cfg(test)]
mod pasted_tests {
    use super::pasted_ext;

    #[test]
    fn pasted_ext_keeps_known_formats_and_defaults_to_png() {
        assert_eq!(pasted_ext("JPEG"), "jpg");
        assert_eq!(pasted_ext(".webp"), "webp");
        assert_eq!(pasted_ext("gif"), "gif");
        assert_eq!(pasted_ext("../../x.exe"), "png");
        assert_eq!(pasted_ext(""), "png");
    }
}

#[tauri::command]
fn router_stats() -> router_stats::Stats {
    router_stats::load()
}

#[tauri::command]
async fn refresh_benchmarks(e: Eng<'_>) -> Res<usize> {
    e.refresh_benchmarks().await.map_err(err)
}

#[tauri::command]
fn get_judge_prompt() -> String {
    Engine::judge_prompt()
}

#[tauri::command]
async fn save_judge_prompt(e: Eng<'_>, text: String) -> Res<Option<String>> {
    let check = !text.trim().is_empty() && text != Engine::judge_prompt();
    let p = Engine::judge_prompt_path();
    std::fs::create_dir_all(p.parent().unwrap()).map_err(err)?;
    let text = if text.trim().is_empty() { router::DEFAULT_JUDGE_PROMPT.to_string() } else { text };
    std::fs::write(p, &text).map_err(err)?;
    Ok(if check { e.validate_judge_prompt(&text).await.err().map(|e| e.to_string()) } else { None })
}

// ---------- accounts ----------

#[derive(Serialize)]
struct AccountView {
    account: Account,
    config_dir: String,
    signed_in: bool,
    active: bool,
    limited_until: Option<i64>,
    last_error: Option<String>,
    window_tokens: u64,
    window_cost: f64,
    window_reset: i64,
    week_tokens: u64,
    pct: Option<u8>,
    week_pct: Option<u8>,
    week_reset: i64,
}

/// What routee has spent today against the daily cap (0 = no cap).
#[derive(Serialize)]
struct SpendView {
    spent: f64,
    cap: f64,
}

#[tauri::command]
fn spend_today(e: Eng) -> SpendView {
    SpendView { spent: e.state().spent_today(), cap: e.cfg().safety.max_day_usd }
}

/// Output tokens per day for each account or API, for the token dashboard.
#[tauri::command]
fn output_log(e: Eng) -> std::collections::BTreeMap<String, std::collections::BTreeMap<String, u64>> {
    e.state().output_log
}

#[tauri::command]
fn list_accounts(e: Eng) -> Vec<AccountView> {
    let cfg = e.cfg();
    let st = e.state();
    let t = store::now();
    cfg.accounts
        .iter()
        .map(|a| {
            let s = st.accounts.get(&a.id).cloned().unwrap_or_default();
            AccountView {
                config_dir: a.resolved_config_dir().display().to_string(),
                signed_in: accounts::has_credentials(a),
                active: st.active_account.as_deref() == Some(&a.id),
                limited_until: s.limited_until.filter(|u| *u > t),
                last_error: s.last_error.clone(),
                window_tokens: s.window_tokens,
                window_cost: s.window_cost,
                window_reset: if s.window_start > 0 { s.window_start + 5 * 3600 } else { 0 },
                week_tokens: s.week_tokens,
                pct: (a.token_budget_5h > 0).then(|| ((s.window_tokens * 100) / a.token_budget_5h).min(100) as u8),
                week_pct: (a.token_budget_week > 0).then(|| ((s.week_tokens * 100) / a.token_budget_week).min(100) as u8),
                week_reset: if s.week_start > 0 { s.week_start + 7 * 24 * 3600 } else { 0 },
                account: a.clone(),
            }
        })
        .collect()
}

#[tauri::command]
fn add_account(e: Eng, name: String, plan: String, token_budget_5h: u64) -> Res<Account> {
    let id = uuid::Uuid::new_v4().to_string();
    let dir = config::routee_home().join("accounts").join(&id);
    std::fs::create_dir_all(&dir).map_err(err)?;
    let acct = Account {
        id,
        name: if name.trim().is_empty() { "account".into() } else { name.trim().into() },
        config_dir: Some(dir.display().to_string()),
        plan,
        enabled: true,
        token_budget_5h,
        token_budget_week: 0,
    };
    let a = acct.clone();
    e.update_cfg(|c| {
        c.accounts.push(a);
        c.first_sign_in.get_or_insert_with(|| "claude".into());
    })
    .map_err(err)?;
    e.emit(UiEvent::Accounts);
    Ok(acct)
}

#[tauri::command]
fn update_account(e: Eng, account: Account) -> Res<()> {
    e.update_cfg(|c| {
        if let Some(a) = c.accounts.iter_mut().find(|a| a.id == account.id) {
            // The config dir is fixed once created.
            let dir = a.config_dir.clone();
            *a = account;
            a.config_dir = dir;
        }
    })
    .map_err(err)?;
    e.emit(UiEvent::Accounts);
    Ok(())
}

#[tauri::command]
fn remove_account(e: Eng, id: String) -> Res<()> {
    e.update_cfg(|c| c.accounts.retain(|a| a.id != id)).map_err(err)?;
    e.emit(UiEvent::Accounts);
    Ok(())
}

#[tauri::command]
fn move_account(e: Eng, id: String, delta: i32) -> Res<()> {
    e.update_cfg(|c| {
        if let Some(i) = c.accounts.iter().position(|a| a.id == id) {
            let j = (i as i32 + delta).clamp(0, c.accounts.len() as i32 - 1) as usize;
            c.accounts.swap(i, j);
        }
    })
    .map_err(err)?;
    e.emit(UiEvent::Accounts);
    Ok(())
}

#[tauri::command]
fn switch_account(e: Eng, id: String) {
    e.with_state(|s| {
        s.active_account = Some(id.clone());
        if let Some(st) = s.accounts.get_mut(&id) {
            st.limited_until = None;
        }
    });
    e.emit(UiEvent::Accounts);
}

#[tauri::command]
fn login_account(e: Eng, id: String) -> Res<()> {
    let cfg = e.cfg();
    let a = cfg.accounts.iter().find(|a| a.id == id).ok_or("no such account")?;
    accounts::open_login_terminal(&cfg, a).map_err(err)
}

// ---------- MCP ----------

#[tauri::command]
fn parse_mcp(input: String) -> Res<Vec<McpServer>> {
    mcp::parse_input(&input)
}

#[tauri::command]
fn add_mcp(e: Eng, servers: Vec<McpServer>) -> Res<()> {
    e.update_cfg(|c| {
        for s in servers {
            c.mcp_servers.retain(|x| x.name != s.name);
            c.mcp_servers.push(s);
        }
    })
    .map(|_| ())
    .map_err(err)
}

#[tauri::command]
fn remove_mcp(e: Eng, name: String) -> Res<()> {
    e.update_cfg(|c| c.mcp_servers.retain(|x| x.name != name)).map(|_| ()).map_err(err)
}

#[tauri::command]
fn toggle_mcp(e: Eng, name: String) -> Res<()> {
    e.update_cfg(|c| {
        if let Some(s) = c.mcp_servers.iter_mut().find(|x| x.name == name) {
            s.enabled = !s.enabled;
        }
    })
    .map(|_| ())
    .map_err(err)
}

#[tauri::command]
async fn test_mcp(server: McpServer) -> mcp::TestResult {
    mcp::test(&server).await
}

#[tauri::command]
fn import_claude_mcp() -> Vec<McpServer> {
    mcp::import_from_claude()
}

// ---------- skills ----------

#[tauri::command]
fn list_skills(e: Eng) -> Vec<skills::Skill> {
    skills::list(&e.cfg())
}

#[tauri::command]
fn toggle_skill(e: Eng, name: String) -> Res<()> {
    e.update_cfg(|c| {
        if let Some(i) = c.skills.disabled.iter().position(|n| n == &name) {
            c.skills.disabled.remove(i);
        } else {
            c.skills.disabled.push(name);
        }
    })
    .map(|_| ())
    .map_err(err)
}

#[tauri::command]
fn skills_dir() -> String {
    let d = skills::routee_skills_dir();
    let _ = std::fs::create_dir_all(&d);
    d.display().to_string()
}

// ---------- themes ----------

#[tauri::command]
fn list_themes() -> Vec<themes::Theme> {
    themes::list()
}

#[tauri::command]
fn set_theme(e: Eng, p: Ph, name: String) -> Res<()> {
    e.update_cfg(|c| c.theme = name).map_err(err)?;
    // Paired phones follow the desktop's theme.
    p.push_theme(None);
    Ok(())
}

#[tauri::command]
fn save_theme(theme: themes::Theme) -> Res<String> {
    themes::save(&theme).map(|p| p.display().to_string()).map_err(err)
}

// ---------- API providers (routee's own agent loop) ----------

#[derive(Serialize)]
struct ProviderStatus {
    id: String,
    ready: bool,
    /// "stored", "env", "none" or "not needed".
    key_source: String,
}

#[tauri::command]
fn provider_status(e: Eng) -> Vec<ProviderStatus> {
    let cfg = e.cfg();
    let ready = e.api_ready(&cfg);
    cfg.providers
        .iter()
        .map(|p| {
            let stored = p.api_key.as_deref().is_some_and(|k| !k.trim().is_empty());
            let key_source = if stored {
                "stored"
            } else if Engine::provider_key(&cfg, p).is_some() {
                "env"
            } else if p.key_env.is_empty() {
                "not needed"
            } else {
                "none"
            };
            ProviderStatus { id: p.id.clone(), ready: ready.contains(&p.id), key_source: key_source.into() }
        })
        .collect()
}

/// The enabled catalog models that can run now (signed in, installed, key set): the model picker's list.
#[tauri::command]
fn usable_models(e: Eng) -> Vec<String> {
    let cfg = e.cfg();
    // The picker lists what could run; the send path checks the folder trust per turn.
    router::usable_ids(&cfg.router.catalog, &e.route_context(&cfg, true))
}

/// One Codex account as the accounts view shows it.
#[derive(Serialize)]
struct CodexStatus {
    id: String,
    installed: bool,
    info: codex::AccountInfo,
    limited_until: Option<i64>,
    limit_estimated: bool,
    last_error: Option<String>,
    window_tokens: u64,
    week_tokens: u64,
}

fn codex_home_of(e: &Engine, id: &str) -> Result<(std::path::PathBuf, Option<String>), String> {
    let cfg = e.cfg();
    let acct = cfg.codex.accounts.iter().find(|a| a.id == id).ok_or("no such Codex account")?;
    let bin = proc_util::resolve_program(&cfg.codex.path).ok_or("Codex CLI not found; install it or set its path under accounts › tools")?;
    Ok((bin, acct.home.clone()))
}

#[tauri::command]
async fn codex_status(e: Eng<'_>) -> Res<Vec<CodexStatus>> {
    let cfg = e.cfg();
    let bin = proc_util::resolve_program(&cfg.codex.path);
    let mut out = vec![];
    for a in &cfg.codex.accounts {
        let info = match &bin {
            Some(b) => codex::account_info(b, a.home.as_deref()).await,
            None => codex::AccountInfo::default(),
        };
        e.with_state(|s| {
            let st = s.codex_accounts.entry(a.id.clone()).or_default();
            // Signing in clears a "not signed in" park.
            if info.signed_in == Some(true) && st.last_error.as_deref() == Some("not signed in") {
                st.limited_until = None;
                st.last_error = None;
            }
            if info.used_pct.is_some() {
                st.used_pct = info.used_pct;
            }
            // Codex's own windows know the exact reset of a used-up limit.
            if let (Some(r), true) = (info.limit_reset, st.limit_estimated) {
                if st.limited_until.is_some() {
                    st.limited_until = Some(r);
                    st.limit_estimated = false;
                }
            }
        });
        let st = e.state().codex_accounts.get(&a.id).cloned().unwrap_or_default();
        out.push(CodexStatus {
            id: a.id.clone(),
            installed: bin.is_some(),
            info,
            limited_until: st.limited_until,
            limit_estimated: st.limit_estimated,
            last_error: st.last_error,
            window_tokens: st.window_tokens,
            week_tokens: st.week_tokens,
        });
    }
    Ok(out)
}

/// Only one sign-in at a time: each one's app-server listens on the same local redirect port.
static CODEX_LOGIN_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Signs a Codex account in through Codex's own ChatGPT sign-in, in the user's browser. Returns
/// "done", or "terminal" when an older CLI made routee open `codex login` in a terminal instead.
#[tauri::command]
async fn codex_login(e: Eng<'_>, id: String) -> Res<String> {
    use std::sync::atomic::Ordering;
    let (bin, home) = codex_home_of(&e, &id)?;
    if CODEX_LOGIN_BUSY.swap(true, Ordering::SeqCst) {
        return Err("another Codex sign-in is still open in your browser; finish or close it first".into());
    }
    let r = codex::login(&bin, home.as_deref()).await;
    CODEX_LOGIN_BUSY.store(false, Ordering::SeqCst);
    let r = r.map_err(err)?;
    if matches!(r, codex::Login::Done) {
        let _ = e.update_cfg(|c| {
            c.first_sign_in.get_or_insert_with(|| "codex".into());
        });
    }
    e.with_state(|s| {
        let st = s.codex_accounts.entry(id.clone()).or_default();
        if st.last_error.as_deref() == Some("not signed in") {
            st.limited_until = None;
            st.last_error = None;
        }
    });
    e.emit(UiEvent::Accounts);
    Ok(match r {
        codex::Login::Done => "done",
        codex::Login::Terminal => "terminal",
    }
    .into())
}

#[tauri::command]
async fn codex_logout(e: Eng<'_>, id: String) -> Res<()> {
    let (bin, home) = codex_home_of(&e, &id)?;
    codex::logout(&bin, home.as_deref()).await.map_err(err)?;
    e.emit(UiEvent::Accounts);
    Ok(())
}

/// Adds a Codex account with its own CODEX_HOME under ~/.routee/codex.
#[tauri::command]
fn codex_add_account(e: Eng, name: String) -> Res<Config> {
    let acct = config::CodexAccount::new_extra(if name.trim().is_empty() { "Codex" } else { name.trim() });
    if let Some(h) = &acct.home {
        codex::prepare_home(h).map_err(err)?;
    }
    e.update_cfg(|c| c.codex.accounts.push(acct)).map_err(err)
}

/// Syncs free Zen models and re-ranks automatic levels now.
#[tauri::command]
async fn rank_models(e: Eng<'_>) -> Res<engine::RankReport> {
    let r = e.rank_models().await;
    e.emit(UiEvent::Config { summary: String::new() });
    Ok(r)
}

#[tauri::command]
async fn test_provider(e: Eng<'_>, id: String) -> Res<Vec<String>> {
    let cfg = e.cfg();
    let p = cfg.providers.iter().find(|p| p.id == id).ok_or("no such provider")?;
    llm::list_models(p, Engine::provider_key(&cfg, p)).await.map_err(err)
}

// ---------- design ----------

#[derive(Serialize)]
struct DesignState {
    dir: String,
    stamp: u64,
    canvas: design::Canvas,
}

#[tauri::command]
fn design_load(cwd: String) -> Res<DesignState> {
    let canvas = design::load(&cwd).map_err(err)?;
    Ok(DesignState { dir: design::dir(&cwd).display().to_string(), stamp: design::stamp(&cwd), canvas })
}

#[tauri::command]
fn design_stamp(cwd: String) -> u64 {
    design::stamp(&cwd)
}

/// One artboard as a full document for the sandboxed preview frame.
#[tauri::command]
fn design_render(cwd: String, id: String) -> Res<String> {
    design::render(&cwd, &id).map_err(err)
}

#[tauri::command]
fn design_place(cwd: String, id: String, x: f64, y: f64, w: Option<f64>, h: Option<f64>) -> Res<()> {
    let mut c = design::load(&cwd).map_err(err)?;
    let a = c.artboards.iter_mut().find(|a| a.id == id).ok_or("no such artboard")?;
    a.x = x.round();
    a.y = y.round();
    if let Some(w) = w {
        a.w = w.clamp(120.0, 4000.0).round();
    }
    if let Some(h) = h {
        a.h = h.clamp(120.0, 8000.0).round();
    }
    design::save(&cwd, &c).map_err(err)
}

#[tauri::command]
fn design_rename(cwd: String, id: String, name: String) -> Res<()> {
    let mut c = design::load(&cwd).map_err(err)?;
    let a = c.artboards.iter_mut().find(|a| a.id == id).ok_or("no such artboard")?;
    a.name = name.trim().to_string();
    design::save(&cwd, &c).map_err(err)
}

#[tauri::command]
fn design_blank(cwd: String, name: String, w: f64, h: f64) -> Res<String> {
    let mut c = design::load(&cwd).map_err(err)?;
    let html = format!("<main style=\"padding:48px\">\n  <h1>{}</h1>\n  <p style=\"color:var(--muted)\">Empty artboard. Ask an agent to design it.</p>\n</main>\n", name.replace('<', "&lt;"));
    design::write_board(&cwd, &mut c, None, &name, w, h, &html).map_err(err)
}

#[tauri::command]
fn design_duplicate(cwd: String, id: String) -> Res<String> {
    let mut c = design::load(&cwd).map_err(err)?;
    design::duplicate(&cwd, &mut c, &id, "").map_err(err)
}

#[tauri::command]
fn design_delete(cwd: String, id: String) -> Res<()> {
    let mut c = design::load(&cwd).map_err(err)?;
    design::remove(&cwd, &mut c, &id).map_err(err)
}

#[tauri::command]
fn design_comment(cwd: String, artboard: String, x: f64, y: f64, text: String) -> Res<String> {
    let mut c = design::load(&cwd).map_err(err)?;
    design::add_comment(&cwd, &mut c, &artboard, x, y, &text).map_err(err)
}

#[tauri::command]
fn design_resolve(cwd: String, id: String, resolved: bool) -> Res<()> {
    let mut c = design::load(&cwd).map_err(err)?;
    design::resolve_comment(&cwd, &mut c, &id, "", resolved).map_err(err)
}

#[tauri::command]
fn design_get_tokens(cwd: String) -> String {
    design::tokens(&cwd)
}

#[tauri::command]
fn design_set_tokens(cwd: String, css: String) -> Res<()> {
    design::set_tokens(&cwd, &css).map_err(err)
}

/// The prompt an agent gets for a request made from the design tab.
#[tauri::command]
fn design_brief(cwd: String, selected: Option<String>, request: String) -> Res<String> {
    design::agent_brief(&cwd, selected.as_deref(), &request).map_err(err)
}

// ---------- side chat ----------

#[tauri::command]
fn side_chat(e: Eng, parent: String) -> Res<store::Session> {
    e.side_chat(&parent).map_err(err)
}

#[tauri::command]
async fn side_clear(e: Eng<'_>, parent: String) -> Res<()> {
    e.clear_side_chat(&parent).await.map_err(err)
}

// ---------- artifacts ----------

#[tauri::command]
async fn artifact_publish(e: Eng<'_>, server: tauri::State<'_, artifacts::Server>, session: String, kind: String, content: String) -> Res<String> {
    // Checked here, not only in the page: nothing from an untrusted folder's chat runs.
    let cwd = e.session(&session).map_err(err)?.cwd;
    if !e.is_trusted(&cwd) {
        return Err("This folder isn't trusted, so nothing in it runs.".into());
    }
    server.publish(&kind, content).await.map_err(err)
}

#[tauri::command]
async fn artifact_read(e: Eng<'_>, session: String, path: String) -> Res<String> {
    let cwd = e.session(&session).map_err(err)?.cwd;
    artifacts::read_file(&cwd, &path).map_err(err)
}

/// The user picks where in the system's own dialog: the page never names a path to write.
#[tauri::command]
async fn artifact_save(window: tauri::WebviewWindow, name: String, content: String) -> Res<()> {
    use tauri_plugin_dialog::DialogExt;
    let name: String = name.chars().filter(|c| !r#"\/:*?"<>|"#.contains(*c) && !c.is_control()).take(100).collect();
    let Some(to) = window.dialog().file().set_parent(&window).set_file_name(name).blocking_save_file() else { return Ok(()) };
    std::fs::write(to.into_path().map_err(err)?, content).map_err(err)
}

/// Copies a file the agent left in a session's outputs folder to a place the user picks. Only files
/// inside that folder are read: the page never names a source outside it.
#[tauri::command]
async fn file_save(window: tauri::WebviewWindow, path: String) -> Res<()> {
    use tauri_plugin_dialog::DialogExt;
    let root = config::routee_home().join("outputs");
    let Some(src) = engine::output_file(&root, std::path::Path::new(&path)) else {
        return Err("That file isn't one routee made for this chat.".into());
    };
    let name = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
    let Some(to) = window.dialog().file().set_parent(&window).set_file_name(name).blocking_save_file() else { return Ok(()) };
    std::fs::copy(&src, to.into_path().map_err(err)?).map_err(err)?;
    Ok(())
}

// ---------- the changes panel ----------

#[tauri::command]
async fn git_changes(e: Eng<'_>, cwd: String) -> Res<gitview::GitView> {
    // Checked here, not only in the page: git can run what a repository's config names.
    if let Some(no) = gitview::refused(&e.cfg(), &cwd) {
        return Ok(no);
    }
    tauri::async_runtime::spawn_blocking(move || gitview::changes(&cwd)).await.map_err(|x| x.to_string())
}

// ---------- folder trust ----------

#[derive(Serialize)]
struct FolderTrust {
    trusted: bool,
    /// The trusted folder that covers this one (itself or a parent).
    by: Option<String>,
}

#[tauri::command]
fn folder_trust(e: Eng, cwd: String) -> FolderTrust {
    let by = trust::trusted_by(&e.cfg(), &cwd);
    FolderTrust { trusted: by.is_some(), by }
}

#[tauri::command]
fn trust_folder(e: Eng, cwd: String) -> Res<String> {
    let mut stored = Err(String::new());
    e.update_cfg(|c| stored = trust::trust(c, &cwd)).map_err(err)?;
    let s = stored?;
    e.emit(UiEvent::Trust);
    Ok(s)
}

#[tauri::command]
fn untrust_folder(e: Eng, cwd: String) -> Res<Vec<String>> {
    let mut removed = vec![];
    e.update_cfg(|c| removed = trust::untrust(c, &cwd)).map_err(err)?;
    e.emit(UiEvent::Trust);
    Ok(removed)
}

#[tauri::command]
fn config_warning() -> Option<String> {
    config::warning()
}

#[tauri::command]
fn open_link(url: String) -> Res<()> {
    codex::open_url(&url).then_some(()).ok_or_else(|| "routee only opens https links".to_string())
}

#[tauri::command]
fn open_path(path: String) -> Res<()> {
    let p = std::path::PathBuf::from(&path);
    if !p.exists() {
        std::fs::create_dir_all(&p).map_err(err)?;
    }
    #[cfg(windows)]
    std::process::Command::new("explorer").arg(&p).spawn().map_err(err)?;
    #[cfg(target_os = "macos")]
    std::process::Command::new("open").arg(&p).spawn().map_err(err)?;
    #[cfg(all(unix, not(target_os = "macos")))]
    std::process::Command::new("xdg-open").arg(&p).spawn().map_err(err)?;
    Ok(())
}

// ---------- phone ----------

/// What the app manages for the phone. Every lookup names this type: `state::<T>()` panics when
/// `T` isn't the managed type, so `Phone` alone (without the `Arc`) crashed the theme watcher.
type PhoneState = Arc<phone::Phone>;
type Ph<'a> = State<'a, PhoneState>;

#[tauri::command]
fn phone_status(p: Ph) -> phone::Status {
    p.status()
}

#[tauri::command]
fn phone_interfaces() -> Vec<phone::net::Iface> {
    phone::net::list()
}

#[tauri::command]
fn phone_save(e: Eng, p: Ph, settings: config::PhoneConfig) -> Res<()> {
    for a in &settings.bind_addrs {
        let ip: std::net::IpAddr = a.trim().parse().map_err(|_| format!("{a} is not an IP address"))?;
        if !phone::net::allowed(ip) {
            return Err(format!("{ip} is not a private address; routee only listens on LAN, VPN or loopback addresses"));
        }
    }
    if settings.port < 1024 {
        return Err("pick a port from 1024 up".into());
    }
    let old = e.cfg().phone;
    // Only joining and leaving change the relay.
    let mut settings = settings;
    settings.relay_url = old.relay_url.clone();
    e.update_cfg(|c| c.phone = settings).map_err(err)?;
    p.apply();
    // So other windows show the new settings too.
    e.emit(UiEvent::Config { summary: String::new() });
    Ok(())
}

#[tauri::command]
fn phone_pair(p: Ph) -> Res<phone::PairingView> {
    p.begin_pairing()
}

#[tauri::command]
fn phone_cancel_pair(p: Ph) {
    p.cancel_pairing()
}

#[tauri::command]
fn phone_revoke(p: Ph, id: String) -> Res<bool> {
    p.revoke(&id)
}

/// Joins a relay (docs/relay.md) with an invite from its admin page, then connects to it.
#[tauri::command]
async fn phone_relay_join(e: State<'_, Arc<Engine>>, p: State<'_, PhoneState>, url: String, invite: String) -> Res<()> {
    let url = p.join_relay(&url, &invite).await?;
    e.update_cfg(|c| c.phone.relay_url = url).map_err(err)?;
    p.apply();
    Ok(())
}

/// Stops using the relay and forgets its key.
#[tauri::command]
fn phone_relay_leave(e: Eng, p: Ph) -> Res<()> {
    p.leave_relay();
    e.update_cfg(|c| c.phone.relay_url.clear()).map_err(err)?;
    p.apply();
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // One routee per user: launching it again opens another window of the running one, so
        // every window shares the engine (sessions, turns, approvals) instead of two engines
        // writing the same files without seeing each other. Must be the first plugin.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // Built off the event handler's thread, which would deadlock on Windows.
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(e) = open_window(&app) {
                    eprintln!("routee: couldn't open another window: {e}");
                }
            });
        }))
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        // The main window comes back where and how big it was. Extra windows open fresh.
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED)
                .with_filter(|label| label == "main")
                .build(),
        )
        .setup(|app| {
            let engine = Engine::new(app.handle().clone());
            app.manage(engine.clone());
            app.manage(artifacts::Server::default());
            app.manage(phone::Phone::start(engine.clone()));
            let e2 = engine.clone();
            tauri::async_runtime::spawn(async move {
                if let Err(er) = engine::start_bridge(e2).await {
                    eprintln!("routee: bridge failed to start: {er}");
                }
            });
            // Keep the catalog's automatic levels current: check shortly after start, then hourly.
            let e4 = engine.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(15)).await;
                // Refresh CLI models on every start, without waiting for the next ranking.
                let (codex, claude) = tokio::join!(e4.sync_codex_models(), e4.sync_claude_models());
                for (provider, report) in [("Codex", codex), ("Claude", claude)] {
                    if let Some(r) = report {
                        let mut parts = vec![];
                        if !r.added.is_empty() {
                            parts.push(format!("{provider} models added: {}", r.added.join(", ")));
                        }
                        if !r.turned_off.is_empty() {
                            parts.push(format!("turned off: {}", r.turned_off.join(", ")));
                        }
                        if !r.back.is_empty() {
                            parts.push(format!("back: {}", r.back.join(", ")));
                        }
                        e4.emit(UiEvent::Config { summary: parts.join(" · ") });
                    }
                }
                loop {
                    e4.rank_if_due().await;
                    tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
                }
            });
            // Poll the themes folder so custom themes reload on save.
            let e3 = engine.clone();
            let h3 = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut last = themes::dir_stamp();
                loop {
                    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
                    let now = themes::dir_stamp();
                    if now != last {
                        last = now;
                        e3.emit(UiEvent::Themes);
                        // An edit to the active custom theme reaches paired phones too.
                        h3.state::<PhoneState>().push_theme(None);
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            phone_status,
            phone_interfaces,
            phone_save,
            phone_pair,
            phone_cancel_pair,
            phone_revoke,
            phone_relay_join,
            phone_relay_leave,
            rewind_session,
            get_config,
            save_config,
            check_tools,
            list_sessions,
            get_session,
            new_session,
            set_session_cwd,
            new_scratch_folder,
            list_dir,
            delete_session,
            rename_session,
            set_session_route_rule,
            mark_session,
            search_chats,
            is_busy,
            send_prompt,
            stop_turn,
            queued_prompts,
            unqueue_prompt,
            claude_commands,
            take_returned,
            new_window,
            respond_permission,
            pending_questions,
            answer_question,
            route_preview,
            route_estimate,
            route_feedback,
            judge_health,
            export_route_log,
            router_stats,
            get_judge_prompt,
            refresh_benchmarks,
            save_judge_prompt,
            save_pasted_image,
            read_image_file,
            list_accounts,
            spend_today,
            output_log,
            add_account,
            update_account,
            remove_account,
            move_account,
            switch_account,
            login_account,
            parse_mcp,
            add_mcp,
            remove_mcp,
            toggle_mcp,
            test_mcp,
            import_claude_mcp,
            list_skills,
            toggle_skill,
            skills_dir,
            list_themes,
            set_theme,
            save_theme,
            provider_status,
            usable_models,
            test_provider,
            rank_models,
            codex_status,
            codex_login,
            codex_logout,
            codex_add_account,
            design_load,
            design_stamp,
            design_render,
            design_place,
            design_rename,
            design_blank,
            design_duplicate,
            design_delete,
            design_comment,
            design_resolve,
            design_get_tokens,
            design_set_tokens,
            design_brief,
            open_path,
            open_link,
            config_warning,
            side_chat,
            side_clear,
            git_changes,
            artifact_publish,
            artifact_read,
            artifact_save,
            file_save,
            folder_trust,
            trust_folder,
            untrust_folder,
        ])
        .build(tauri::generate_context!())
        .expect("error while running routee")
        .run(|_, event| {
            if let tauri::RunEvent::Exit = event {
                proc_util::kill_all();
            }
        });
}
