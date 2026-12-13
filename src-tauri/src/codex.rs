//! OpenAI's Codex CLI as a runner, with the user signed in through Codex's own ChatGPT sign-in.
//! routee never reads Codex's credentials.
//!
//! Turns go through `codex app-server` (JSON-RPC over stdio), which lets Codex ask routee before a
//! command or an edit. Older CLIs without it fall back to `codex exec --json`, which can't ask, so
//! there each mode maps to a sandbox.
//!
//! Sources: learn.chatgpt.com/docs/app-server, the generated schema in
//! openai/codex codex-rs/app-server-protocol/schema/typescript, and
//! learn.chatgpt.com/docs/non-interactive-mode. Unknown events are ignored and never fail a turn.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout};

#[derive(Debug, Clone, PartialEq)]
pub enum CodexEv {
    /// The thread id to resume.
    Thread(String),
    /// A finished agent message.
    Text(String),
    /// Streamed agent text (app-server only).
    Delta(String),
    /// Streamed reasoning summary (app-server only).
    ThinkingDelta(String),
    /// A finished reasoning item's summary.
    Thinking(String),
    CommandStart { id: String, command: String },
    CommandDone { id: String, command: String, output: String, exit_code: Option<i64>, failed: bool },
    /// A file change was proposed or started; kept so an approval request can show it.
    FileChangeStart { id: String, paths: Vec<String>, diff: String },
    /// A finished file change. `failed` covers declined and failed patches.
    FileChange { id: String, paths: Vec<String>, diff: String, failed: bool },
    /// Any other tool-like item: MCP calls, web searches, unknown types.
    Item { id: String, kind: String, detail: String },
    /// Plan steps with routee task statuses ("pending", "in_progress", "completed").
    Todo(Vec<(String, String)>),
    Usage { input: u64, cached: u64, output: u64 },
    /// An error Codex is retrying by itself.
    Retry(String),
    /// A failure, with whatever message text it carries.
    Failed(String),
    /// The turn ended: status ("completed", "interrupted", "failed"), error message, and the
    /// error's `codexErrorInfo` kind ("usageLimitExceeded", "unauthorized", …) when given.
    TurnDone { status: String, message: String, info: String },
    /// An `account/rateLimits/updated` snapshot.
    RateLimits(Value),
}

fn str_at<'a>(v: &'a Value, p: &str) -> &'a str {
    v.pointer(p).and_then(|x| x.as_str()).unwrap_or_default()
}

/// The text of an error-ish event, wherever it keeps it.
fn error_text(v: &Value) -> String {
    for p in ["/error/message", "/message", "/error", "/turn/error/message"] {
        if let Some(s) = v.pointer(p).and_then(|x| x.as_str()) {
            if !s.is_empty() {
                return s.to_string();
            }
        }
    }
    v.to_string()
}

fn paths_of(item: &Value) -> Vec<String> {
    item.get("changes")
        .and_then(|c| c.as_array())
        .map(|a| a.iter().filter_map(|c| c.get("path").and_then(|p| p.as_str()).map(String::from)).collect())
        .unwrap_or_default()
}

fn diff_of(item: &Value) -> String {
    item.get("changes")
        .and_then(|c| c.as_array())
        .map(|a| a.iter().filter_map(|c| c.get("diff").and_then(|d| d.as_str())).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default()
}

// ---------- codex exec --json ----------

pub fn parse_line(line: &str) -> Vec<CodexEv> {
    let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { return vec![] };
    let ty = str_at(&v, "/type");
    match ty {
        "thread.started" => {
            let id = str_at(&v, "/thread_id");
            if id.is_empty() { vec![] } else { vec![CodexEv::Thread(id.to_string())] }
        }
        "turn.completed" => {
            let n = |p: &str| v.pointer(p).and_then(|x| x.as_u64()).unwrap_or(0);
            vec![CodexEv::Usage { input: n("/usage/input_tokens"), cached: n("/usage/cached_input_tokens"), output: n("/usage/output_tokens") }]
        }
        "turn.failed" | "error" => vec![CodexEv::Failed(error_text(&v))],
        "item.started" | "item.updated" | "item.completed" => {
            let Some(item) = v.get("item") else { return vec![] };
            exec_item_events(item, ty)
        }
        _ => vec![],
    }
}

fn exec_item_events(item: &Value, ty: &str) -> Vec<CodexEv> {
    let id = str_at(item, "/id").to_string();
    let kind = str_at(item, "/type");
    let done = ty == "item.completed";
    match kind {
        "agent_message" if done => {
            let t = str_at(item, "/text");
            if t.trim().is_empty() { vec![] } else { vec![CodexEv::Text(t.to_string())] }
        }
        // The "…" placeholder is what Codex writes when it hides the reasoning text.
        "reasoning" if done => {
            let t = str_at(item, "/text").trim();
            if t.is_empty() || t == "…" { vec![] } else { vec![CodexEv::Thinking(t.to_string())] }
        }
        "agent_message" | "reasoning" => vec![],
        "command_execution" => {
            let command = str_at(item, "/command").to_string();
            match ty {
                "item.started" => vec![CodexEv::CommandStart { id, command }],
                "item.completed" => {
                    let exit_code = item.get("exit_code").and_then(|x| x.as_i64());
                    let status = str_at(item, "/status");
                    vec![CodexEv::CommandDone {
                        id,
                        command,
                        output: str_at(item, "/aggregated_output").to_string(),
                        exit_code,
                        failed: status == "failed" || exit_code.is_some_and(|c| c != 0),
                    }]
                }
                _ => vec![],
            }
        }
        "file_change" if done => {
            let failed = matches!(str_at(item, "/status"), "failed" | "declined");
            vec![CodexEv::FileChange { id, paths: paths_of(item), diff: diff_of(item), failed }]
        }
        "todo_list" => {
            let items = item
                .get("items")
                .and_then(|c| c.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|t| {
                            let done = t.get("completed").and_then(|c| c.as_bool()).unwrap_or(false);
                            Some((t.get("text")?.as_str()?.to_string(), if done { "completed" } else { "pending" }.to_string()))
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if items.is_empty() { vec![] } else { vec![CodexEv::Todo(items)] }
        }
        "" => vec![],
        _ if done => {
            let detail = ["/tool", "/query", "/server", "/text"]
                .iter()
                .map(|p| str_at(item, p))
                .find(|s| !s.is_empty())
                .unwrap_or_default()
                .to_string();
            vec![CodexEv::Item { id, kind: kind.to_string(), detail }]
        }
        _ => vec![],
    }
}

/// `codex exec` can't ask routee for approval, so each mode maps to a sandbox. Manual and plan are
/// read-only; no mode ever gets `danger-full-access`.
pub fn sandbox_for(mode: &str) -> &'static str {
    match mode {
        "accept-edits" | "auto" => "workspace-write",
        _ => "read-only",
    }
}

/// Text put before the prompt for `codex exec`, where the sandbox can't express the mode.
pub fn mode_rule(mode: &str) -> &'static str {
    match mode {
        "plan" => PLAN_RULE,
        "manual" => "[routee] Manual mode: this run is read-only. Don't change files; show the changes you propose as diffs for the user to review.\n\n",
        _ => "",
    }
}

const PLAN_RULE: &str = "[routee] Plan mode: read and search, but change nothing. End with a concrete, numbered plan.\n\n";

/// `codex exec` arguments. Every option goes before `resume`, and the prompt is read from stdin.
/// `config` is extra `-c key=value` pairs (see `exec_escalation_config`).
pub fn exec_args(cwd: &str, model: Option<&str>, effort: Option<&str>, sandbox: &str, resume: Option<&str>, config: &[String]) -> Vec<String> {
    let mut a: Vec<String> = vec!["exec".into(), "--json".into(), "--skip-git-repo-check".into(), "--sandbox".into(), sandbox.into()];
    a.extend(config.iter().cloned());
    if !cwd.is_empty() {
        a.extend(["-C".into(), cwd.into()]);
    }
    if let Some(m) = model {
        a.extend(["-m".into(), m.into()]);
    }
    if let Some(e) = effort {
        a.extend(["-c".into(), format!("model_reasoning_effort=\"{e}\"")]);
    }
    if let Some(id) = resume {
        a.extend(["resume".into(), id.into()]);
    }
    a.push("-".into());
    a
}

/// Longest developer instructions passed on Codex's command line, in characters. Windows caps a
/// command line near 32k characters, and JSON escaping grows the text.
pub const MAX_INSTRUCTIONS: usize = 8_000;

/// The `-c` value that sets Codex's developer instructions. A long text is shortened to fit the
/// command line. The judge's fixed output format ends the text, so it is the house text before it
/// that gives way, never the format.
pub fn developer_instructions_arg(system: &str) -> anyhow::Result<String> {
    let text = if system.chars().count() <= MAX_INSTRUCTIONS {
        system.to_string()
    } else if let Some(at) = system.find(crate::router::JUDGE_CORE) {
        let (house, core) = system.split_at(at);
        let room = MAX_INSTRUCTIONS.saturating_sub(core.chars().count() + 40);
        let house: String = house.chars().take(room).collect();
        format!("{house}\n[shortened to fit]\n\n{core}")
    } else {
        system.chars().take(MAX_INSTRUCTIONS).collect()
    };
    Ok(format!("developer_instructions={}", serde_json::to_string(&text)?))
}

/// The model to pass: none for `codex/default`, so Codex picks its own default.
pub fn model_arg(id: &str) -> Option<&str> {
    let m = id.strip_prefix("codex/").unwrap_or(id);
    (!m.is_empty() && m != "default").then_some(m)
}

/// Whether failure text means "not signed in".
pub fn signed_out(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    crate::accounts::is_signed_out_text(text) || t.contains("codex login") || t.contains("401 unauthorized") || t.contains("not authenticated")
}

// ---------- codex app-server ----------

/// How a routee mode runs under app-server. Codex asks routee (through approval requests) where
/// the policy lets it; routee answers from the mode and the user. Never `danger-full-access`.
#[derive(Debug, Clone, PartialEq)]
pub struct Policy {
    /// `approvalPolicy`: "untrusted", "on-request" or "never".
    pub approval: &'static str,
    /// `sandbox` for `thread/start`.
    pub sandbox: &'static str,
    /// `sandboxPolicy` for `turn/start`, which applies to this and later turns of the thread.
    pub sandbox_policy: Value,
    /// Put before the prompt.
    pub rule: &'static str,
}

pub fn app_policy(mode: &str, cwd: &str) -> Policy {
    let read_only = json!({ "type": "readOnly", "networkAccess": false });
    let roots: Vec<&str> = if cwd.is_empty() { vec![] } else { vec![cwd] };
    let write = json!({
        "type": "workspaceWrite",
        "writableRoots": roots,
        "networkAccess": false,
        "excludeTmpdirEnvVar": false,
        "excludeSlashTmp": false,
    });
    match mode {
        // Nothing asks and nothing writes.
        "plan" => Policy { approval: "never", sandbox: "read-only", sandbox_policy: read_only, rule: PLAN_RULE },
        // Commands that aren't known to be safe ask first; routee approves edits inside the project
        // itself.
        "accept-edits" => Policy { approval: "untrusted", sandbox: "workspace-write", sandbox_policy: write, rule: "" },
        // Sandboxed in the project; Codex asks only to step outside it.
        "auto" => Policy { approval: "on-request", sandbox: "workspace-write", sandbox_policy: write, rule: "" },
        // Manual: reads run in a read-only sandbox, and edits or anything that must write ask
        // first. If Codex never asks, this stays read-only.
        _ => Policy { approval: "on-request", sandbox: "read-only", sandbox_policy: read_only, rule: "" },
    }
}

/// One message from app-server.
#[derive(Debug, Clone, PartialEq)]
pub enum AppMsg {
    /// The answer to one of routee's requests.
    Response { id: u64, result: Result<Value, String> },
    /// A request routee must answer (approvals and the like).
    Request { id: Value, method: String, params: Value },
    /// A notification, as events (often none).
    Events(Vec<CodexEv>),
}

pub fn parse_app(line: &str) -> Option<AppMsg> {
    let v: Value = serde_json::from_str(line.trim()).ok()?;
    let method = v.get("method").and_then(|m| m.as_str());
    let id = v.get("id").filter(|i| !i.is_null());
    match (method, id) {
        (Some(m), Some(id)) => Some(AppMsg::Request { id: id.clone(), method: m.to_string(), params: v.get("params").cloned().unwrap_or(Value::Null) }),
        (None, Some(id)) => {
            let id = id.as_u64()?;
            let result = match v.get("error") {
                Some(e) if !e.is_null() => Err(e.get("message").and_then(|m| m.as_str()).map(String::from).unwrap_or_else(|| e.to_string())),
                _ => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
            };
            Some(AppMsg::Response { id, result })
        }
        (Some(m), None) => Some(AppMsg::Events(app_events(m, v.get("params").unwrap_or(&Value::Null)))),
        (None, None) => None,
    }
}

/// `codexErrorInfo` is a string ("usageLimitExceeded") or an object keyed by its kind.
fn error_info(e: &Value) -> String {
    match e.get("codexErrorInfo") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Object(o)) => o.keys().next().cloned().unwrap_or_default(),
        _ => String::new(),
    }
}

fn app_events(method: &str, p: &Value) -> Vec<CodexEv> {
    match method {
        "thread/started" => {
            let id = str_at(p, "/thread/id");
            if id.is_empty() { vec![] } else { vec![CodexEv::Thread(id.into())] }
        }
        "item/agentMessage/delta" => {
            let d = str_at(p, "/delta");
            if d.is_empty() { vec![] } else { vec![CodexEv::Delta(d.into())] }
        }
        "item/reasoning/summaryTextDelta" => {
            let d = str_at(p, "/delta");
            if d.is_empty() { vec![] } else { vec![CodexEv::ThinkingDelta(d.into())] }
        }
        "item/started" | "item/completed" => match p.get("item") {
            Some(item) => app_item_events(item, method == "item/completed"),
            None => vec![],
        },
        "turn/plan/updated" => {
            let steps = p
                .get("plan")
                .and_then(|a| a.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|s| {
                            let status = match s.get("status").and_then(|x| x.as_str()).unwrap_or("pending") {
                                "completed" => "completed",
                                "inProgress" => "in_progress",
                                _ => "pending",
                            };
                            Some((s.get("step")?.as_str()?.to_string(), status.to_string()))
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if steps.is_empty() { vec![] } else { vec![CodexEv::Todo(steps)] }
        }
        "thread/tokenUsage/updated" => {
            let n = |k: &str| p.pointer(&format!("/tokenUsage/last/{k}")).and_then(|x| x.as_u64()).unwrap_or(0);
            vec![CodexEv::Usage { input: n("inputTokens"), cached: n("cachedInputTokens"), output: n("outputTokens") }]
        }
        "error" => {
            let msg = str_at(p, "/error/message").to_string();
            let msg = if msg.is_empty() { p.to_string() } else { msg };
            if p.get("willRetry").and_then(|w| w.as_bool()).unwrap_or(false) { vec![CodexEv::Retry(msg)] } else { vec![CodexEv::Failed(msg)] }
        }
        "turn/completed" => {
            let turn = p.get("turn").unwrap_or(&Value::Null);
            let err = turn.get("error").filter(|e| !e.is_null());
            vec![CodexEv::TurnDone {
                status: str_at(turn, "/status").to_string(),
                message: err.map(|e| str_at(e, "/message").to_string()).unwrap_or_default(),
                info: err.map(error_info).unwrap_or_default(),
            }]
        }
        "account/rateLimits/updated" => p.get("rateLimits").map(|r| vec![CodexEv::RateLimits(r.clone())]).unwrap_or_default(),
        _ => vec![],
    }
}

fn app_item_events(item: &Value, done: bool) -> Vec<CodexEv> {
    let id = str_at(item, "/id").to_string();
    match str_at(item, "/type") {
        "agentMessage" if done => {
            let t = str_at(item, "/text");
            if t.trim().is_empty() { vec![] } else { vec![CodexEv::Text(t.into())] }
        }
        "commandExecution" => {
            let command = str_at(item, "/command").to_string();
            if !done {
                return vec![CodexEv::CommandStart { id, command }];
            }
            let exit_code = item.get("exitCode").and_then(|x| x.as_i64());
            let status = str_at(item, "/status");
            let mut output = str_at(item, "/aggregatedOutput").to_string();
            if status == "declined" && output.is_empty() {
                output = "declined".into();
            }
            vec![CodexEv::CommandDone {
                id,
                command,
                output,
                exit_code,
                failed: matches!(status, "failed" | "declined") || exit_code.is_some_and(|c| c != 0),
            }]
        }
        "fileChange" => {
            let (paths, diff) = (paths_of(item), diff_of(item));
            if done {
                vec![CodexEv::FileChange { id, paths, diff, failed: matches!(str_at(item, "/status"), "failed" | "declined") }]
            } else {
                vec![CodexEv::FileChangeStart { id, paths, diff }]
            }
        }
        "mcpToolCall" if done => {
            let kind = format!("mcp__{}__{}", str_at(item, "/server"), str_at(item, "/tool"));
            let detail = item.get("arguments").map(|a| a.to_string()).unwrap_or_default();
            vec![CodexEv::Item { id, kind, detail }]
        }
        "webSearch" if done => vec![CodexEv::Item { id, kind: "WebSearch".into(), detail: str_at(item, "/query").into() }],
        "reasoning" if done => {
            // The summary is a list of parts (strings, or objects with `text` in some versions).
            let parts: Vec<String> = item
                .get("summary")
                .and_then(|s| s.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from).or_else(|| x.get("text").and_then(|t| t.as_str()).map(String::from))).collect())
                .unwrap_or_default();
            let t = parts.join("

");
            if t.trim().is_empty() { vec![] } else { vec![CodexEv::Thinking(t)] }
        }
        "agentMessage" | "userMessage" | "reasoning" | "plan" | "contextCompaction" | "enteredReviewMode" | "exitedReviewMode" | "" => vec![],
        other if done => {
            let detail = ["/tool", "/query", "/path", "/text"].iter().map(|p| str_at(item, p)).find(|s| !s.is_empty()).unwrap_or_default().to_string();
            vec![CodexEv::Item { id, kind: other.to_string(), detail }]
        }
        _ => vec![],
    }
}

/// Unix seconds from a `resetsAt`, whose unit the schema doesn't state: values that only make
/// sense as milliseconds are divided down.
fn reset_secs(v: &Value) -> Option<i64> {
    let n = v.as_f64()?;
    Some(if n > 1e12 { (n / 1000.0) as i64 } else { n as i64 })
}

/// When the exhausted window(s) of a rate-limit snapshot reset (the latest of them, since all
/// must reset), or None when no window is used up.
pub fn limit_reset(snap: &Value) -> Option<i64> {
    ["primary", "secondary"]
        .iter()
        .filter_map(|k| snap.get(*k).filter(|w| !w.is_null()))
        .filter(|w| w.get("usedPercent").and_then(|u| u.as_f64()).unwrap_or(0.0) >= 99.5)
        .filter_map(|w| w.get("resetsAt").and_then(reset_secs))
        .max()
}

/// The highest share used across the snapshot's windows.
pub fn used_pct(snap: &Value) -> Option<f64> {
    ["primary", "secondary"]
        .iter()
        .filter_map(|k| snap.get(*k).and_then(|w| w.get("usedPercent")).and_then(|u| u.as_f64()))
        .reduce(f64::max)
}

/// Whether two folder paths name the same place (case-insensitive on Windows).
pub fn same_dir(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        let p = std::fs::canonicalize(s).unwrap_or_else(|_| PathBuf::from(s));
        let s = p.display().to_string().replace('\\', "/");
        let s = s.trim_start_matches("//?/").trim_end_matches('/').to_string();
        if cfg!(windows) { s.to_lowercase() } else { s }
    };
    norm(a) == norm(b)
}

/// Makes an account's CODEX_HOME. Codex needs the folder to exist. A new folder also gets a
/// config asking Codex to keep this account's sign-in in a file inside it, so accounts can't share
/// one keychain entry.
pub fn prepare_home(home: &str) -> anyhow::Result<()> {
    std::fs::create_dir_all(home)?;
    let cfg = Path::new(home).join("config.toml");
    if !cfg.exists() {
        std::fs::write(cfg, "# Written by routee for this account's CODEX_HOME.\ncli_auth_credentials_store = \"file\"\n")?;
    }
    Ok(())
}

/// A TOML basic string.
fn toml_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Give Codex routee's question tool and, when available, its Claude delegation tool.
pub fn routee_server_config(exe: &str, port: u16, session: &str, wait_secs: u64, claude_task: bool, escalate: bool) -> Vec<String> {
    let mut tools = routee_phone_core::question::TOOL.to_string();
    let mut timeout = wait_secs;
    if claude_task {
        tools.push(',');
        tools.push_str(crate::mcp_server::CLAUDE_TASK);
        timeout = timeout.max(crate::mcp_server::PEER_TIMEOUT_SECS);
    }
    if escalate {
        tools.push(',');
        tools.push_str(crate::mcp_server::ESCALATE_TOOL);
    }
    server_config(exe, port, session, &tools, timeout)
}

/// What `codex exec` gets when mid-turn escalation is on: routee's server with the escalation tool
/// only. `exec` can't ask for approval, but it can call this tool, so a stuck model can still hand
/// off.
pub fn exec_escalation_config(exe: &str, port: u16, session: &str) -> Vec<String> {
    server_config(exe, port, session, crate::mcp_server::ESCALATE_TOOL, 0)
}

/// The environment variable that carries the bridge token. It goes to Codex through the child's
/// environment, never as a `-c` argument: command lines show in process lists.
pub const BRIDGE_TOKEN_ENV: &str = "ROUTEE_BRIDGE_TOKEN";

fn server_config(exe: &str, port: u16, session: &str, tools: &str, timeout: u64) -> Vec<String> {
    let env = format!(
        "{{ROUTEE_BRIDGE_PORT = {}, ROUTEE_SESSION = {}, {} = {}}}",
        toml_str(&port.to_string()),
        toml_str(session),
        crate::mcp_server::ENV_ONLY,
        toml_str(tools),
    );
    let pre = format!("mcp_servers.{}", crate::mcp_server::SERVER_NAME);
    [
        format!("{pre}.command={}", toml_str(exe)),
        format!("{pre}.args=[\"mcp-serve\"]"),
        format!("{pre}.env={env}"),
        format!("{pre}.tool_timeout_sec={}", timeout + 30),
        // Codex forwards this variable from its own environment to the server.
        format!("{pre}.env_vars=[{}]", toml_str(BRIDGE_TOKEN_ENV)),
    ]
    .into_iter()
    .flat_map(|kv| ["-c".to_string(), kv])
    .collect()
}

/// A running `codex app-server`.
pub struct App {
    child: Child,
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    next_id: u64,
    stderr: tokio::task::JoinHandle<String>,
    /// The server's CODEX_HOME, from `initialize`.
    pub codex_home: String,
}

impl App {
    /// Starts app-server and does the handshake. An error here means this CLI can't be driven
    /// this way (too old, or broken), so callers fall back to `codex exec` or a terminal.
    /// `config`: `-c key=value` overrides, put before the subcommand.
    pub async fn start(bin: &PathBuf, home: Option<&str>, cwd: Option<&str>, config: &[String], env: &[(&str, &str)]) -> anyhow::Result<App> {
        let mut cmd = crate::proc_util::command(bin);
        cmd.envs(env.iter().copied());
        cmd.args(config).arg("app-server").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        if let Some(h) = home {
            prepare_home(h)?;
            cmd.env("CODEX_HOME", h);
        }
        if let Some(c) = cwd.filter(|c| !c.is_empty()) {
            cmd.current_dir(c);
        }
        let mut child = crate::proc_util::spawn(&mut cmd)?;
        let stdin = child.stdin.take().ok_or_else(|| anyhow::anyhow!("no stdin"))?;
        let lines = BufReader::new(child.stdout.take().ok_or_else(|| anyhow::anyhow!("no stdout"))?).lines();
        let err = child.stderr.take().ok_or_else(|| anyhow::anyhow!("no stderr"))?;
        let stderr = tokio::spawn(async move {
            let mut buf = String::new();
            let mut r = BufReader::new(err).lines();
            while let Ok(Some(l)) = r.next_line().await {
                if buf.len() < 8000 {
                    buf.push_str(&crate::proc_util::strip_ansi(&l));
                    buf.push('\n');
                }
            }
            buf
        });
        let mut app = App { child, stdin, lines, next_id: 0, stderr, codex_home: String::new() };
        let init = json!({
            "clientInfo": { "name": "routee", "title": "routee", "version": env!("CARGO_PKG_VERSION") },
            "capabilities": null,
        });
        match app.call("initialize", init, Duration::from_secs(30)).await {
            Ok(r) => {
                app.codex_home = str_at(&r, "/codexHome").to_string();
                app.notify("initialized", json!({})).await?;
                Ok(app)
            }
            Err(e) => {
                let why = app.close().await;
                let why = if why.trim().is_empty() { e.to_string() } else { why.trim().to_string() };
                anyhow::bail!("{}", crate::store::clip(&why, 300))
            }
        }
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    async fn write(&mut self, v: Value) -> anyhow::Result<()> {
        let mut line = v.to_string();
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).await?;
        self.stdin.flush().await?;
        Ok(())
    }

    /// Sends a request and returns its id; the answer arrives through `next`.
    pub async fn send(&mut self, method: &str, params: Value) -> anyhow::Result<u64> {
        let id = self.next_id;
        self.next_id += 1;
        let mut msg = json!({ "id": id, "method": method });
        if !params.is_null() {
            msg["params"] = params;
        }
        self.write(msg).await?;
        Ok(id)
    }

    pub async fn notify(&mut self, method: &str, params: Value) -> anyhow::Result<()> {
        self.write(json!({ "method": method, "params": params })).await
    }

    pub async fn respond(&mut self, id: Value, result: Value) -> anyhow::Result<()> {
        self.write(json!({ "id": id, "result": result })).await
    }

    pub async fn respond_error(&mut self, id: Value, message: &str) -> anyhow::Result<()> {
        self.write(json!({ "id": id, "error": { "code": -32601, "message": message } })).await
    }

    /// The next message; None once app-server has closed its output.
    pub async fn next(&mut self) -> Option<AppMsg> {
        loop {
            let line = self.lines.next_line().await.ok()??;
            if let Some(m) = parse_app(&line) {
                return Some(m);
            }
        }
    }

    /// Answers a request routee doesn't take part in, so the turn never hangs on it.
    pub async fn refuse(&mut self, id: Value, method: &str) -> anyhow::Result<()> {
        if method == "mcpServer/elicitation/request" {
            return self.respond(id, json!({ "action": "decline", "content": null })).await;
        }
        self.respond_error(id, &format!("routee doesn't support {method}")).await
    }

    /// Sends a request and waits for its answer. Notifications are dropped meanwhile; any request
    /// from app-server is refused.
    pub async fn call(&mut self, method: &str, params: Value, timeout: Duration) -> anyhow::Result<Value> {
        let id = self.send(method, params).await?;
        let wait = async {
            loop {
                match self.next().await {
                    Some(AppMsg::Response { id: got, result }) if got == id => return result.map_err(|e| anyhow::anyhow!(e)),
                    Some(AppMsg::Request { id, method, .. }) => self.refuse(id, &method).await?,
                    Some(_) => {}
                    None => anyhow::bail!("codex app-server closed"),
                }
            }
        };
        tokio::time::timeout(timeout, wait).await.map_err(|_| anyhow::anyhow!("codex app-server didn't answer {method}"))?
    }

    /// Waits for one notification, answering anything else as `call` does. Returns its params.
    pub async fn wait_for(&mut self, method: &str, timeout: Duration) -> anyhow::Result<Value> {
        let wait = async {
            loop {
                let line = match self.lines.next_line().await {
                    Ok(Some(l)) => l,
                    _ => anyhow::bail!("codex app-server closed"),
                };
                let Ok(v) = serde_json::from_str::<Value>(line.trim()) else { continue };
                let m = v.get("method").and_then(|m| m.as_str()).unwrap_or_default().to_string();
                match v.get("id").filter(|i| !i.is_null()) {
                    Some(id) if !m.is_empty() => self.refuse(id.clone(), &m).await?,
                    None if m == method => return Ok(v.get("params").cloned().unwrap_or(Value::Null)),
                    _ => {}
                }
            }
        };
        tokio::time::timeout(timeout, wait).await.map_err(|_| anyhow::anyhow!("timed out waiting for {method}"))?
    }

    /// Ends app-server and returns what it wrote to stderr.
    pub async fn close(mut self) -> String {
        drop(self.stdin);
        if tokio::time::timeout(Duration::from_secs(3), self.child.wait()).await.is_err() {
            if let Some(pid) = self.child.id() {
                crate::proc_util::kill_tree(pid).await;
            }
            let _ = self.child.kill().await;
        }
        tokio::time::timeout(Duration::from_secs(2), self.stderr).await.ok().and_then(|r| r.ok()).unwrap_or_default()
    }
}

/// What app-server says about an account's sign-in and usage.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct AccountInfo {
    /// None when it couldn't be asked.
    pub signed_in: Option<bool>,
    /// "chatgpt" or "apiKey" etc.
    pub kind: Option<String>,
    pub email: Option<String>,
    pub plan: Option<String>,
    pub used_pct: Option<f64>,
    /// When the exhausted window resets, if one is used up.
    pub limit_reset: Option<i64>,
    /// Whether this CLI speaks app-server (else routee uses `codex exec`).
    pub app_server: bool,
}

/// A model Codex offers, from app-server's `model/list`.
#[derive(Debug, Clone, PartialEq)]
pub struct CodexModel {
    /// The id Codex takes as `model` (e.g. what `codex --model` accepts).
    pub id: String,
    pub name: String,
    /// Codex's own default: its flagship.
    pub is_default: bool,
    /// The reasoning efforts it supports (`low` … `xhigh`); empty when the list doesn't say.
    pub efforts: Vec<String>,
    pub vision: Option<bool>,
}

/// Reads a `model/list` result. The list sits under `data` (or `models`/`items` in other
/// versions); each entry names its model in `model` or `id`. Hidden entries are left out.
pub fn parse_models(v: &Value) -> Vec<CodexModel> {
    let list = ["/data", "/models", "/items"].iter().find_map(|p| v.pointer(p).and_then(|x| x.as_array())).cloned().unwrap_or_default();
    let mut out: Vec<CodexModel> = vec![];
    for m in list {
        if m.get("hidden").and_then(|h| h.as_bool()).unwrap_or(false) {
            continue;
        }
        let id = [str_at(&m, "/model"), str_at(&m, "/id")].into_iter().find(|s| !s.is_empty()).unwrap_or_default().trim().to_string();
        if id.is_empty() || out.iter().any(|o| o.id == id) {
            continue;
        }
        let name = [str_at(&m, "/displayName"), str_at(&m, "/display_name")].into_iter().find(|s| !s.is_empty()).unwrap_or(&id).to_string();
        let is_default = m.get("isDefault").or_else(|| m.get("is_default")).and_then(|d| d.as_bool()).unwrap_or(false);
        // Each effort is a plain string or an object naming it (`reasoningEffort`).
        let efforts = ["/supportedReasoningEfforts", "/supported_reasoning_efforts", "/reasoningEfforts"]
            .iter()
            .find_map(|p| m.pointer(p).and_then(|x| x.as_array()))
            .map(|a| {
                a.iter()
                    .filter_map(|e| e.as_str().or_else(|| e.get("reasoningEffort").and_then(|x| x.as_str())).or_else(|| e.get("effort").and_then(|x| x.as_str())))
                    .map(|e| e.to_ascii_lowercase())
                    .filter(|e| crate::router::Effort::parse(e).is_some())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let vision = m.get("inputModalities").or_else(|| m.get("input_modalities")).and_then(Value::as_array)
            .map(|items| items.iter().any(|kind| kind == "image"));
        out.push(CodexModel { id, name, is_default, efforts, vision });
    }
    out
}

/// The models this Codex CLI offers, asked through app-server (paged by `nextCursor`).
pub async fn list_models(bin: &PathBuf, home: Option<&str>) -> anyhow::Result<Vec<CodexModel>> {
    let mut app = App::start(bin, home, None, &[], &[]).await?;
    let mut all: Vec<CodexModel> = vec![];
    let mut cursor: Option<String> = None;
    let result = async {
        for _ in 0..10 {
            let params = match &cursor {
                Some(c) => json!({ "cursor": c }),
                None => json!({}),
            };
            let r = app.call("model/list", params, Duration::from_secs(20)).await?;
            for m in parse_models(&r) {
                if !all.iter().any(|a| a.id == m.id) {
                    all.push(m);
                }
            }
            cursor = r.get("nextCursor").and_then(|c| c.as_str()).filter(|c| !c.is_empty()).map(String::from);
            if cursor.is_none() {
                break;
            }
        }
        anyhow::Ok(())
    }
    .await;
    app.close().await;
    result?;
    anyhow::ensure!(!all.is_empty(), "Codex listed no models");
    Ok(all)
}

/// Reads sign-in and usage through app-server, or `codex login status` on older CLIs.
pub async fn account_info(bin: &PathBuf, home: Option<&str>) -> AccountInfo {
    let mut info = AccountInfo::default();
    match App::start(bin, home, None, &[], &[]).await {
        Ok(mut app) => {
            info.app_server = true;
            if let Ok(r) = app.call("account/read", json!({ "refreshToken": false }), Duration::from_secs(20)).await {
                let acct = r.get("account").filter(|a| !a.is_null());
                info.signed_in = Some(acct.is_some());
                if let Some(a) = acct {
                    info.kind = a.get("type").and_then(|t| t.as_str()).map(String::from);
                    info.email = a.get("email").and_then(|t| t.as_str()).map(String::from);
                    info.plan = a.get("planType").and_then(|t| t.as_str()).map(String::from);
                }
            }
            if info.signed_in == Some(true) {
                if let Ok(r) = app.call("account/rateLimits/read", Value::Null, Duration::from_secs(20)).await {
                    if let Some(snap) = r.get("rateLimits") {
                        info.used_pct = used_pct(snap);
                        info.limit_reset = limit_reset(snap);
                    }
                }
            }
            app.close().await;
        }
        Err(_) => info.signed_in = login_status(bin, home).await,
    }
    info
}

/// `codex login status`; exit code 0 means signed in. Reads nothing itself.
async fn login_status(bin: &PathBuf, home: Option<&str>) -> Option<bool> {
    let mut cmd = crate::proc_util::command(bin);
    cmd.args(["login", "status"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(h) = home {
        cmd.env("CODEX_HOME", h);
    }
    let status = tokio::time::timeout(Duration::from_secs(20), cmd.status()).await.ok()?.ok()?;
    Some(status.success())
}

/// How a sign-in went.
pub enum Login {
    Done,
    /// This CLI has no app-server, so a terminal running `codex login` was opened instead.
    Terminal,
}

/// Signs an account in with ChatGPT: app-server starts Codex's own sign-in and gives a link, the
/// user signs in in their browser, and Codex stores the result in the account's CODEX_HOME.
/// app-server has to keep running until then, because it receives the browser's redirect.
pub async fn login(bin: &PathBuf, home: Option<&str>) -> anyhow::Result<Login> {
    let mut app = match App::start(bin, home, None, &[], &[]).await {
        Ok(a) => a,
        Err(_) => {
            open_login_terminal(bin, home)?;
            return Ok(Login::Terminal);
        }
    };
    let r = app.call("account/login/start", json!({ "type": "chatgpt" }), Duration::from_secs(30)).await;
    let r = match r {
        Ok(r) => r,
        Err(e) => {
            app.close().await;
            return Err(e);
        }
    };
    let url = str_at(&r, "/authUrl").to_string();
    if !open_url(&url) {
        app.close().await;
        anyhow::bail!("Codex gave a sign-in link routee won't open: {}", crate::store::clip(&url, 120));
    }
    let done = app.wait_for("account/login/completed", Duration::from_secs(10 * 60)).await;
    app.close().await;
    let done = done?;
    if done.get("success").and_then(|s| s.as_bool()).unwrap_or(false) {
        Ok(Login::Done)
    } else {
        anyhow::bail!("{}", done.get("error").and_then(|e| e.as_str()).unwrap_or("sign-in didn't finish"))
    }
}

/// Signs an account out through app-server.
pub async fn logout(bin: &PathBuf, home: Option<&str>) -> anyhow::Result<()> {
    let mut app = App::start(bin, home, None, &[], &[]).await?;
    let r = app.call("account/logout", Value::Null, Duration::from_secs(30)).await;
    app.close().await;
    r.map(|_| ())
}

/// Opens a sign-in link in the user's browser. Only https links (and the local redirect) are
/// opened, and never through a shell, so `&` in the link can't run anything.
pub fn open_url(url: &str) -> bool {
    let ok = url.starts_with("https://") || url.starts_with("http://localhost") || url.starts_with("http://127.0.0.1");
    if !ok || url.chars().any(|c| c.is_whitespace() || c == '"') {
        return false;
    }
    #[cfg(windows)]
    let r = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn();
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let r = std::process::Command::new("xdg-open").arg(url).spawn();
    r.is_ok()
}

/// Opens a visible terminal running `codex login`, for CLIs without app-server.
pub fn open_login_terminal(codex: &PathBuf, home: Option<&str>) -> anyhow::Result<()> {
    #[cfg(windows)]
    {
        let script = crate::config::routee_home().join("login-codex.cmd");
        let set_home = home.map(|h| format!("set \"CODEX_HOME={h}\"\r\n")).unwrap_or_default();
        let body = format!(
            "@echo off\r\ntitle routee login: Codex\r\n{set_home}echo Sign in to Codex with your ChatGPT account, then close this window.\r\n\"{}\" login\r\n",
            codex.display()
        );
        std::fs::write(&script, body)?;
        std::process::Command::new("cmd").args(["/C", "start", "", "cmd", "/K"]).arg(&script).spawn()?;
    }
    #[cfg(not(windows))]
    {
        let mut c = crate::proc_util::terminal_command(codex)?;
        c.arg("login");
        if let Some(h) = home {
            c.env("CODEX_HOME", h);
        }
        c.spawn()?;
    }
    Ok(())
}

#[cfg(test)]
mod model_list_tests {
    use super::*;

    #[test]
    fn model_lists_parse_across_shapes_and_skip_hidden() {
        let v = serde_json::json!({ "data": [
            { "id": "a", "model": "gpt-x-codex", "displayName": "GPT X Codex", "isDefault": true },
            { "model": "gpt-x-mini", "hidden": false },
            { "model": "secret", "hidden": true },
            { "model": "gpt-x-codex" }
        ], "nextCursor": null });
        let m = parse_models(&v);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0], CodexModel { id: "gpt-x-codex".into(), name: "GPT X Codex".into(), is_default: true, vision: None, efforts: vec![] });
        assert_eq!(m[1].name, "gpt-x-mini");
        assert!(!m[1].is_default);
        assert_eq!(parse_models(&serde_json::json!({ "models": [{ "id": "only-id" }] }))[0].id, "only-id");
        assert!(parse_models(&serde_json::json!({})).is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Lines quoted from the docs' example of `codex exec --json`.
    #[test]
    fn documented_exec_events_parse() {
        assert_eq!(
            parse_line(r#"{"type":"thread.started","thread_id":"0199a213-81c0-7800-8aa1-bbab2a035a53"}"#),
            vec![CodexEv::Thread("0199a213-81c0-7800-8aa1-bbab2a035a53".into())]
        );
        assert!(parse_line(r#"{"type":"turn.started"}"#).is_empty());
        assert_eq!(
            parse_line(r#"{"type":"item.started","item":{"id":"item_1","type":"command_execution","command":"bash -lc ls","status":"in_progress"}}"#),
            vec![CodexEv::CommandStart { id: "item_1".into(), command: "bash -lc ls".into() }]
        );
        assert_eq!(
            parse_line(r#"{"type":"item.completed","item":{"id":"item_3","type":"agent_message","text":"Repo contains docs, sdk, and examples directories."}}"#),
            vec![CodexEv::Text("Repo contains docs, sdk, and examples directories.".into())]
        );
        assert_eq!(
            parse_line(r#"{"type":"turn.completed","usage":{"input_tokens":24763,"cached_input_tokens":24448,"output_tokens":122,"reasoning_output_tokens":0}}"#),
            vec![CodexEv::Usage { input: 24763, cached: 24448, output: 122 }]
        );
    }

    #[test]
    fn exec_reasoning_text_is_shown_as_thinking() {
        assert_eq!(
            parse_line(r#"{"type":"item.completed","item":{"id":"r2","type":"reasoning","text":"Checking the diff first."}}"#),
            vec![CodexEv::Thinking("Checking the diff first.".into())]
        );
        // Still nothing for a started reasoning item, which has no text yet.
        assert!(parse_line(r#"{"type":"item.started","item":{"id":"r2","type":"reasoning","text":""}}"#).is_empty());
    }

    #[test]
    fn unknown_and_partial_exec_items_never_break_parsing() {
        assert!(parse_line("not json").is_empty());
        assert!(parse_line(r#"{"type":"something.new"}"#).is_empty());
        assert!(parse_line(r#"{"type":"item.completed","item":{"id":"r1","type":"reasoning","text":"…"}}"#).is_empty());
        assert_eq!(
            parse_line(r#"{"type":"item.completed","item":{"id":"w1","type":"web_search","query":"tauri drag"}}"#),
            vec![CodexEv::Item { id: "w1".into(), kind: "web_search".into(), detail: "tauri drag".into() }]
        );
        assert_eq!(
            parse_line(r#"{"type":"item.completed","item":{"id":"c","type":"command_execution","command":"ls","status":"completed"}}"#),
            vec![CodexEv::CommandDone { id: "c".into(), command: "ls".into(), output: String::new(), exit_code: None, failed: false }]
        );
        assert!(matches!(
            parse_line(r#"{"type":"item.completed","item":{"id":"c","type":"command_execution","command":"x","exit_code":2}}"#)[0],
            CodexEv::CommandDone { failed: true, .. }
        ));
    }

    #[test]
    fn exec_failures_carry_their_message() {
        assert_eq!(
            parse_line(r#"{"type":"turn.failed","error":{"message":"You've hit your usage limit. Try again in 2 hours."}}"#),
            vec![CodexEv::Failed("You've hit your usage limit. Try again in 2 hours.".into())]
        );
        assert_eq!(parse_line(r#"{"type":"error","message":"stream disconnected"}"#), vec![CodexEv::Failed("stream disconnected".into())]);
    }

    #[test]
    fn exec_modes_map_to_sandboxes_and_never_to_full_access() {
        assert_eq!(sandbox_for("plan"), "read-only");
        assert_eq!(sandbox_for("manual"), "read-only");
        assert_eq!(sandbox_for("accept-edits"), "workspace-write");
        assert_eq!(sandbox_for("auto"), "workspace-write");
    }

    #[test]
    fn codex_gets_routees_question_server_as_toml_overrides() {
        let exe = r"C:\Program Files\routee\routee.exe";
        let a = routee_server_config(exe, 4711, "s1", 600, false, false);
        assert_eq!(a.iter().filter(|x| *x == "-c").count(), 5);
        let kv: Vec<&String> = a.iter().filter(|x| *x != "-c").collect();
        assert_eq!(kv[0], r#"mcp_servers.routee.command="C:\\Program Files\\routee\\routee.exe""#);
        assert_eq!(kv[1], r#"mcp_servers.routee.args=["mcp-serve"]"#);
        assert_eq!(kv[3], "mcp_servers.routee.tool_timeout_sec=630");
        // Each value is TOML that reads back as it was meant.
        for v in &kv {
            let (k, val) = v.split_once('=').unwrap();
            let doc: toml::Value = toml::from_str(&format!("x = {val}")).unwrap_or_else(|e| panic!("{k}: {e}"));
            if k.ends_with(".command") {
                assert_eq!(doc["x"].as_str(), Some(exe));
            }
            if k.ends_with(".env") {
                assert!(doc["x"].get("ROUTEE_BRIDGE_TOKEN").is_none(), "the token is not in the arguments");
                assert_eq!(doc["x"]["ROUTEE_BRIDGE_PORT"].as_str(), Some("4711"));
                assert_eq!(doc["x"]["ROUTEE_SESSION"].as_str(), Some("s1"));
                assert_eq!(doc["x"]["ROUTEE_MCP_ONLY"].as_str(), Some("ask_user_question"));
            }
        }
    }

    #[test]
    fn codex_advertises_claude_delegation_with_time_to_finish() {
        let a = routee_server_config("routee", 4711, "s1", 30, true, true);
        assert!(a[5].contains(r#"ROUTEE_MCP_ONLY = "ask_user_question,claude_task,escalate_to_stronger_model""#));
        assert_eq!(a[7], "mcp_servers.routee.tool_timeout_sec=150");
    }

    #[test]
    fn long_developer_instructions_are_shortened_but_the_output_format_stays() {
        let short = developer_instructions_arg("be brief").unwrap();
        assert_eq!(short, r#"developer_instructions="be brief""#);
        let system = format!("{}\n\n{}\n", "house rule. ".repeat(5_000), crate::router::JUDGE_CORE);
        let arg = developer_instructions_arg(&system).unwrap();
        assert!(arg.len() < 2 * MAX_INSTRUCTIONS + 500, "{} long", arg.len());
        let value: String = serde_json::from_str(arg.strip_prefix("developer_instructions=").unwrap()).unwrap();
        assert!(value.contains(crate::router::JUDGE_CORE) && value.contains("shortened"));
        assert!(developer_instructions_arg(&"x".repeat(50_000)).unwrap().len() < 2 * MAX_INSTRUCTIONS);
    }

    #[test]
    fn exec_escalation_config_offers_only_the_escalation_tool() {
        let cfg = exec_escalation_config("routee", 4711, "s1");
        let joined = cfg.join(" ");
        assert!(joined.contains(r#"env_vars=["ROUTEE_BRIDGE_TOKEN"]"#) && !joined.contains("secret-token"), "{joined}");
        assert!(joined.contains(r#"ROUTEE_MCP_ONLY = "escalate_to_stronger_model""#), "{joined}");
        assert!(!joined.contains("ask_user_question") && !joined.contains("claude_task"));
        assert!(cfg.iter().step_by(2).all(|x| x == "-c"), "every pair is a -c override");
        // Before `resume`, so codex exec reads them.
        let a = exec_args("C:\\proj", None, None, "workspace-write", Some("abc"), &cfg);
        let at = |s: &str| a.iter().position(|x| x == s).unwrap();
        assert!(a.iter().any(|x| x.starts_with("mcp_servers.routee.command=")));
        assert!(a.iter().rposition(|x| x.starts_with("mcp_servers.routee.")).unwrap() < at("resume"));
    }

    #[test]
    fn models_list_reports_image_inputs() {
        let models = parse_models(&serde_json::json!({"data":[{"model":"v","inputModalities":["text","image"]},{"model":"t","input_modalities":["text"]}]}));
        assert_eq!((models[0].vision, models[1].vision), (Some(true), Some(false)));
    }

    #[test]
    fn exec_args_put_options_before_resume_and_read_stdin() {
        let a = exec_args("C:\\proj", None, Some("high"), "read-only", Some("abc"), &[]);
        let at = |s: &str| a.iter().position(|x| x == s).unwrap();
        assert_eq!(a[0], "exec");
        assert!(at("--json") < at("resume") && at("--sandbox") < at("resume") && at("-C") < at("resume"));
        assert_eq!(a[at("resume") + 1], "abc");
        assert_eq!(a.last().unwrap(), "-");
        assert!(a.contains(&"model_reasoning_effort=\"high\"".to_string()));
        assert!(!a.contains(&"-m".to_string()));
        assert_eq!(model_arg("codex/default"), None);
        assert_eq!(model_arg("codex/gpt-6.2-sol"), Some("gpt-6.2-sol"));
    }

    #[test]
    fn app_policies_ask_where_they_can_and_never_give_full_access() {
        for mode in ["manual", "accept-edits", "plan", "auto", "something"] {
            let p = app_policy(mode, "C:\\proj");
            assert_ne!(p.sandbox, "danger-full-access");
            assert_ne!(p.sandbox_policy["type"], "dangerFullAccess");
        }
        let manual = app_policy("manual", "C:\\proj");
        assert_eq!((manual.approval, manual.sandbox), ("on-request", "read-only"));
        assert_eq!(app_policy("plan", "").approval, "never");
        let auto = app_policy("auto", "C:\\proj");
        assert_eq!(auto.sandbox_policy["type"], "workspaceWrite");
        assert_eq!(auto.sandbox_policy["writableRoots"][0], "C:\\proj");
        // Every field of workspaceWrite is present (the schema marks them required).
        for k in ["writableRoots", "networkAccess", "excludeTmpdirEnvVar", "excludeSlashTmp"] {
            assert!(auto.sandbox_policy.get(k).is_some(), "{k}");
        }
        assert_eq!(app_policy("accept-edits", "x").approval, "untrusted");
    }

    #[test]
    fn app_messages_split_into_responses_requests_and_events() {
        assert_eq!(
            parse_app(r#"{"id":10,"result":{"thread":{"id":"thr_123"}}}"#),
            Some(AppMsg::Response { id: 10, result: Ok(json!({"thread":{"id":"thr_123"}})) })
        );
        assert_eq!(
            parse_app(r#"{"id":10,"error":{"code":123,"message":"Something went wrong"}}"#),
            Some(AppMsg::Response { id: 10, result: Err("Something went wrong".into()) })
        );
        let req = parse_app(r#"{"id":"a1","method":"item/fileChange/requestApproval","params":{"threadId":"t","turnId":"u","itemId":"i","startedAtMs":1,"grantRoot":null}}"#);
        assert!(matches!(req, Some(AppMsg::Request { ref method, .. }) if method == "item/fileChange/requestApproval"));
        assert_eq!(
            parse_app(r#"{"method":"item/agentMessage/delta","params":{"threadId":"t","turnId":"u","itemId":"i","delta":"Hel"}}"#),
            Some(AppMsg::Events(vec![CodexEv::Delta("Hel".into())]))
        );
        assert_eq!(parse_app(r#"{"method":"thread/status/changed","params":{}}"#), Some(AppMsg::Events(vec![])));
        assert_eq!(parse_app("garbage"), None);
    }

    #[test]
    fn app_items_map_like_exec_items() {
        let ev = |s: &str| match parse_app(s) {
            Some(AppMsg::Events(e)) => e,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            ev(r#"{"method":"item/started","params":{"item":{"type":"commandExecution","id":"c1","command":"ls","cwd":"/p","status":"inProgress","commandActions":[]}}}"#),
            vec![CodexEv::CommandStart { id: "c1".into(), command: "ls".into() }]
        );
        assert_eq!(
            ev(r#"{"method":"item/completed","params":{"item":{"type":"commandExecution","id":"c1","command":"rm x","status":"declined","aggregatedOutput":null,"exitCode":null}}}"#),
            vec![CodexEv::CommandDone { id: "c1".into(), command: "rm x".into(), output: "declined".into(), exit_code: None, failed: true }]
        );
        assert_eq!(
            ev(r#"{"method":"item/started","params":{"item":{"type":"fileChange","id":"f1","status":"inProgress","changes":[{"path":"a.txt","kind":{"type":"add"},"diff":"+hi"}]}}}"#),
            vec![CodexEv::FileChangeStart { id: "f1".into(), paths: vec!["a.txt".into()], diff: "+hi".into() }]
        );
        assert_eq!(
            ev(r#"{"method":"item/completed","params":{"item":{"type":"agentMessage","id":"m","text":"done","phase":"final_answer"}}}"#),
            vec![CodexEv::Text("done".into())]
        );
        assert_eq!(
            ev(r#"{"method":"turn/plan/updated","params":{"turnId":"u","explanation":null,"plan":[{"step":"read","status":"completed"},{"step":"edit","status":"inProgress"}]}}"#),
            vec![CodexEv::Todo(vec![("read".into(), "completed".into()), ("edit".into(), "in_progress".into())])]
        );
        assert_eq!(
            ev(r#"{"method":"thread/tokenUsage/updated","params":{"threadId":"t","turnId":"u","tokenUsage":{"total":{"inputTokens":900,"outputTokens":90},"last":{"totalTokens":110,"inputTokens":100,"cachedInputTokens":40,"cacheWriteInputTokens":0,"outputTokens":10,"reasoningOutputTokens":0},"modelContextWindow":null}}}"#),
            vec![CodexEv::Usage { input: 100, cached: 40, output: 10 }]
        );
    }

    #[test]
    fn turn_endings_and_errors_keep_their_kind() {
        let ev = |s: &str| match parse_app(s) {
            Some(AppMsg::Events(e)) => e,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            ev(r#"{"method":"turn/completed","params":{"turn":{"id":"u","status":"failed","error":{"message":"You've hit your usage limit.","codexErrorInfo":"usageLimitExceeded","additionalDetails":null}}}}"#),
            vec![CodexEv::TurnDone { status: "failed".into(), message: "You've hit your usage limit.".into(), info: "usageLimitExceeded".into() }]
        );
        assert_eq!(
            ev(r#"{"method":"turn/completed","params":{"turn":{"id":"u","status":"failed","error":{"message":"bad gateway","codexErrorInfo":{"httpConnectionFailed":{"httpStatusCode":502}}}}}}"#),
            vec![CodexEv::TurnDone { status: "failed".into(), message: "bad gateway".into(), info: "httpConnectionFailed".into() }]
        );
        assert_eq!(
            ev(r#"{"method":"turn/completed","params":{"turn":{"id":"u","status":"completed","error":null}}}"#),
            vec![CodexEv::TurnDone { status: "completed".into(), message: String::new(), info: String::new() }]
        );
        assert_eq!(
            ev(r#"{"method":"error","params":{"error":{"message":"reconnecting"},"willRetry":true,"threadId":"t","turnId":"u"}}"#),
            vec![CodexEv::Retry("reconnecting".into())]
        );
    }

    #[test]
    fn rate_limits_give_the_reset_of_the_used_up_window() {
        let snap = json!({
            "primary": { "usedPercent": 100.0, "windowDurationMins": 300, "resetsAt": 1_900_000_000 },
            "secondary": { "usedPercent": 40.0, "windowDurationMins": 10080, "resetsAt": 1_900_500_000 }
        });
        assert_eq!(limit_reset(&snap), Some(1_900_000_000));
        assert_eq!(used_pct(&snap), Some(100.0));
        // Milliseconds are read as such.
        let ms = json!({ "primary": { "usedPercent": 100, "resetsAt": 1_900_000_000_000i64 }, "secondary": null });
        assert_eq!(limit_reset(&ms), Some(1_900_000_000));
        assert_eq!(limit_reset(&json!({ "primary": { "usedPercent": 50, "resetsAt": 5 } })), None);
    }
}
