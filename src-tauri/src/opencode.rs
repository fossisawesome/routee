//! opencode integration: free models for light work, a judge for the router, and a subagent.
//!
//! Coding turns talk to a local `opencode serve` (session create + prompt), so a conversation that
//! stays on opencode continues one session instead of being re-read each turn. The one-shot calls
//! (judge, subagent) and a machine whose opencode has no server API use
//! `opencode run --model <provider/model[#variant]> <message>`.
//! With an API key, judge calls to paid models go straight to the OpenAI-compatible endpoint.

use crate::config::Config;
use crate::proc_util;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::mpsc;

/// opencode Zen's OpenAI-compatible endpoint (https://opencode.ai/docs/zen).
pub const ZEN_BASE_URL: &str = "https://opencode.ai/zen/v1";
pub const ZEN_CHAT_URL: &str = "https://opencode.ai/zen/v1/chat/completions";

pub fn api_key(cfg: &Config) -> Option<String> {
    cfg.opencode
        .api_key
        .clone()
        .filter(|k| !k.trim().is_empty())
        .or_else(|| std::env::var("OPENCODE_API_KEY").ok())
}

pub fn is_free(cfg: &Config, model: &str) -> bool {
    model.contains("-free")
        || model.ends_with("big-pickle")
        || cfg.router.catalog.iter().any(|m| m.id == model && m.free)
}

pub fn selector(model: &str, effort: Option<&str>) -> String {
    match effort {
        Some(e) if !model.contains('#') => format!("{model}#{e}"),
        _ => model.to_string(),
    }
}

/// Writes the prompt to a file and returns a short message that points opencode at it.
/// Prompts never go on the command line, so no shell escaping can bite.
fn prompt_file(prompt: &str) -> anyhow::Result<(PathBuf, String)> {
    let dir = crate::config::routee_home().join("tmp");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("prompt-{}.md", uuid::Uuid::new_v4()));
    std::fs::write(&path, prompt)?;
    let msg = format!(
        "Your full instructions are in the file {}. Read that file first and follow it exactly.",
        path.display()
    );
    Ok((path, msg))
}

pub struct RunOutcome {
    pub ok: bool,
    pub output: String,
    pub stderr: String,
}

/// Runs one opencode prompt in `cwd`, streaming cleaned stdout lines to `lines`.
/// Short single-line prompts go as the message itself; anything else goes through a file.
pub async fn run(
    cfg: &Config,
    cwd: &str,
    model: &str,
    effort: Option<&str>,
    prompt: &str,
    lines: Option<mpsc::UnboundedSender<String>>,
    pid_out: Option<tokio::sync::oneshot::Sender<u32>>,
) -> anyhow::Result<RunOutcome> {
    let bin = proc_util::resolve_program(&cfg.opencode_path)
        .ok_or_else(|| anyhow::anyhow!("opencode CLI not found; install it or set its path"))?;
    let simple = prompt.len() < 2000 && !prompt.contains(['\n', '"', '%', '^', '&', '|', '<', '>']);
    // Deleted on drop, so a caller's timeout can't leave the prompt on disk.
    let (_tmp, message) = if simple { (None, prompt.to_string()) } else {
        let (p, m) = prompt_file(prompt)?;
        (Some(PromptFile(p)), m)
    };
    let variant = if cfg.opencode.use_variants { effort } else { None };
    let mut outcome = run_once(&bin, cwd, &selector(model, variant), &message, lines.clone(), pid_out).await?;
    // An unknown variant is a model-resolution error: retry once without it.
    if !outcome.ok && variant.is_some() {
        let err = outcome.stderr.to_ascii_lowercase();
        if err.contains("variant") || err.contains("model") {
            outcome = run_once(&bin, cwd, model, &message, lines, None).await?;
        }
    }
    Ok(outcome)
}

struct PromptFile(PathBuf);

impl Drop for PromptFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A reply from `opencode run` without the header lines it prints before the answer
/// ("> build · model").
pub fn reply_text(output: &str) -> String {
    output
        .lines()
        .skip_while(|l| l.trim().is_empty() || (l.trim_start().starts_with("> ") && l.contains(" · ")))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

async fn run_once(
    bin: &PathBuf,
    cwd: &str,
    model: &str,
    message: &str,
    lines: Option<mpsc::UnboundedSender<String>>,
    pid_out: Option<tokio::sync::oneshot::Sender<u32>>,
) -> anyhow::Result<RunOutcome> {
    let mut cmd = proc_util::command(bin);
    cmd.arg("run").arg("--model").arg(model).arg(message);
    if !cwd.is_empty() {
        cmd.current_dir(cwd);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = proc_util::spawn(&mut cmd)?;
    if let (Some(tx), Some(pid)) = (pid_out, child.id()) {
        let _ = tx.send(pid);
    }
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let err_task = tokio::spawn(async move {
        let mut buf = String::new();
        let mut r = BufReader::new(stderr).lines();
        while let Ok(Some(l)) = r.next_line().await {
            buf.push_str(&proc_util::strip_ansi(&l));
            buf.push('\n');
        }
        buf
    });
    let mut out = String::new();
    let mut r = BufReader::new(stdout).lines();
    while let Ok(Some(l)) = r.next_line().await {
        let clean = proc_util::strip_ansi(&l);
        if let Some(tx) = &lines {
            let _ = tx.send(clean.clone());
        }
        out.push_str(&clean);
        out.push('\n');
    }
    let status = child.wait().await?;
    let stderr = err_task.await.unwrap_or_default();
    Ok(RunOutcome { ok: status.success(), output: out.trim_end().to_string(), stderr })
}

// ---------- server ----------

/// A running `opencode serve` bound to loopback, protected by a password only routee knows.
#[derive(Clone)]
pub struct Server {
    base: String,
    password: String,
}

struct Running {
    server: Server,
    child: tokio::process::Child,
}

static SERVER: tokio::sync::Mutex<Option<Running>> = tokio::sync::Mutex::const_new(None);

fn http() -> anyhow::Result<reqwest::Client> {
    // routee's TLS config carries its crypto provider; a bare builder panics ("No provider set")
    // because no process-wide default is installed.
    Ok(crate::net::client_builder().connect_timeout(Duration::from_secs(5)).build()?)
}

impl Server {
    fn req(&self, c: &reqwest::Client, m: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        c.request(m, format!("{}{path}", self.base)).basic_auth("opencode", Some(&self.password))
    }

    async fn json(&self, m: reqwest::Method, path: &str, body: Option<serde_json::Value>) -> anyhow::Result<(u16, serde_json::Value)> {
        let c = http()?;
        let mut r = self.req(&c, m, path).timeout(Duration::from_secs(30));
        if let Some(b) = body {
            r = r.json(&b);
        }
        let res = r.send().await?;
        let status = res.status().as_u16();
        let text = res.text().await.unwrap_or_default();
        Ok((status, serde_json::from_str(&text).unwrap_or(serde_json::Value::Null)))
    }
}

/// The shared server, started on first use and restarted if it died. An error means this
/// opencode has no usable server (too old, can't start): the caller falls back to `opencode run`.
pub async fn server(cfg: &Config) -> anyhow::Result<Server> {
    let mut guard = SERVER.lock().await;
    if let Some(r) = guard.as_mut() {
        if matches!(r.child.try_wait(), Ok(None)) {
            return Ok(r.server.clone());
        }
        *guard = None;
    }
    let bin = proc_util::resolve_program(&cfg.opencode_path)
        .ok_or_else(|| anyhow::anyhow!("opencode CLI not found; install it or set its path"))?;
    let port = {
        let l = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        l.local_addr()?.port()
    };
    let password = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    let mut cmd = proc_util::command(&bin);
    cmd.args(["serve", "--hostname", "127.0.0.1", "--port", &port.to_string()])
        .env("OPENCODE_SERVER_PASSWORD", &password)
        .current_dir(crate::config::routee_home())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = proc_util::spawn(&mut cmd)?;
    let srv = Server { base: format!("http://127.0.0.1:{port}"), password };
    for _ in 0..80 {
        if let Ok(Some(st)) = child.try_wait() {
            anyhow::bail!("opencode serve exited at start ({st})");
        }
        if matches!(srv.json(reqwest::Method::GET, "/api/info", None).await, Ok((200, _))) {
            *guard = Some(Running { server: srv.clone(), child });
            return Ok(srv);
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let _ = child.kill().await;
    anyhow::bail!("opencode serve did not answer its API (is this opencode too old?)")
}

/// `provider/model[#variant]` as the server's model reference.
fn model_ref(selector: &str) -> serde_json::Value {
    let (m, variant) = match selector.split_once('#') {
        Some((m, v)) => (m, Some(v)),
        None => (selector, None),
    };
    let (provider, id) = m.split_once('/').unwrap_or(("opencode", m));
    let mut v = serde_json::json!({ "providerID": provider, "id": id });
    if let Some(variant) = variant {
        v["variant"] = variant.into();
    }
    v
}

/// Whether a turn in this mode may only read. This runner can't ask, so a mode that would ask
/// (manual, or one it doesn't know) reads only too.
pub fn read_only(mode: &str) -> bool {
    !matches!(mode, "accept-edits" | "auto")
}

/// The session's rules, applied over the agent's own; the last match wins. Nothing is ever "ask",
/// which would leave the turn waiting for an answer nobody can give. The folder is already trusted
/// (checked before any opencode turn).
fn permissions(mode: &str) -> serde_json::Value {
    let rule = |action: &str, resource: &str, effect: &str| serde_json::json!({ "action": action, "resource": resource, "effect": effect });
    if !read_only(mode) {
        return serde_json::json!([rule("*", "*", "allow")]);
    }
    serde_json::json!([
        rule("*", "*", "deny"),
        rule("read", "*", "allow"),
        rule("grep", "*", "allow"),
        rule("glob", "*", "allow"),
        rule("read", "*.env", "deny"),
        rule("read", "*.env.*", "deny"),
        rule("read", "*.env.example", "allow"),
    ])
}

/// Continues `existing` when the server still has it, else starts a session in `cwd`. The bool is
/// whether the conversation was continued: only then can the caller skip the handoff.
pub async fn ensure_session(srv: &Server, cwd: &str, existing: Option<&str>, selector: &str, mode: &str) -> anyhow::Result<(String, bool)> {
    if let Some(id) = existing {
        let (st, v) = srv.json(reqwest::Method::GET, &format!("/api/session/{id}"), None).await?;
        let same_dir = v.pointer("/data/location/directory").and_then(|d| d.as_str()).is_some_and(|d| same_path(d, cwd));
        if st == 200 && same_dir {
            // The session keeps the last turn's rules. Without this turn's, it doesn't run.
            let (st, _) = srv.json(reqwest::Method::PATCH, &format!("/api/session/{id}"), Some(serde_json::json!({ "permissions": permissions(mode) }))).await?;
            anyhow::ensure!((200..300).contains(&st), "opencode wouldn't take this turn's permissions ({st})");
            let want = model_ref(selector);
            if v.pointer("/data/model") != Some(&want) {
                // A different model of the same conversation: keep the thread, change who answers.
                let (st, _) = srv.json(reqwest::Method::POST, &format!("/api/session/{id}/model"), Some(serde_json::json!({ "model": want }))).await?;
                if st != 200 && selector.contains('#') {
                    let plain = selector.split('#').next().unwrap_or(selector);
                    srv.json(reqwest::Method::POST, &format!("/api/session/{id}/model"), Some(serde_json::json!({ "model": model_ref(plain) }))).await?;
                }
            }
            return Ok((id.to_string(), true));
        }
    }
    let mut sel = selector.to_string();
    loop {
        let mut body = serde_json::json!({
            "model": model_ref(&sel),
            "permissions": permissions(mode),
        });
        if !cwd.is_empty() {
            body["location"] = serde_json::json!({ "directory": cwd });
        }
        let (st, v) = srv.json(reqwest::Method::POST, "/api/session", Some(body)).await?;
        if st == 200 {
            if let Some(id) = v.pointer("/data/id").and_then(|i| i.as_str()) {
                return Ok((id.to_string(), false));
            }
        }
        // An unknown variant is a request error: retry once without it.
        if sel.contains('#') {
            sel = sel.split('#').next().unwrap_or(&sel).to_string();
            continue;
        }
        anyhow::bail!("opencode refused to create a session ({st}): {}", v.to_string().chars().take(200).collect::<String>());
    }
}

fn same_path(a: &str, b: &str) -> bool {
    let n = |p: &str| p.replace('\\', "/").trim_end_matches('/').to_ascii_lowercase();
    n(a) == n(b)
}

pub struct TurnOutcome {
    pub ok: bool,
    pub interrupted: bool,
    pub text: String,
    /// Why it failed, including the provider's error type (e.g. `provider.free-limit`).
    pub error: String,
    pub retry_after_ms: Option<u64>,
}

/// Sends `text` to the session and waits for the turn to end, streaming the reply to `deltas`.
pub async fn prompt(
    srv: &Server,
    session: &str,
    text: &str,
    deltas: Option<mpsc::UnboundedSender<String>>,
    cancelled: &std::sync::atomic::AtomicBool,
) -> anyhow::Result<TurnOutcome> {
    use std::sync::atomic::Ordering;
    let c = http()?;
    // Subscribe first so no early event is missed.
    let mut events = srv.req(&c, reqwest::Method::GET, "/api/event").send().await?.error_for_status()?;
    let (st, v) = srv
        .json(reqwest::Method::POST, &format!("/api/session/{session}/prompt"), Some(serde_json::json!({ "text": text })))
        .await?;
    if st != 200 {
        anyhow::bail!("opencode rejected the prompt ({st}): {}", v.to_string().chars().take(200).collect::<String>());
    }
    let prompt_id = v.pointer("/data/id").and_then(|i| i.as_str()).unwrap_or_default().to_string();

    let mut streamed = String::new();
    let mut buf = String::new();
    let mut interrupted_sent = false;
    let mut end: Option<&'static str> = None;
    let mut interrupted_at: Option<std::time::Instant> = None;
    'outer: loop {
        if cancelled.load(Ordering::SeqCst) && !interrupted_sent {
            interrupted_sent = true;
            interrupted_at = Some(std::time::Instant::now());
            let _ = srv.json(reqwest::Method::POST, &format!("/api/session/{session}/interrupt"), None).await;
        }
        // A stop must end the turn even if the server never says it was interrupted.
        if interrupted_at.is_some_and(|t| t.elapsed() > Duration::from_secs(5)) {
            end = Some("interrupted");
            break;
        }
        let chunk = match tokio::time::timeout(Duration::from_millis(300), events.chunk()).await {
            Err(_) => continue,
            Ok(Ok(Some(c))) => c,
            // The stream ended: the final state is read from the message list below.
            Ok(_) => break,
        };
        buf.push_str(&String::from_utf8_lossy(&chunk));
        while let Some(i) = buf.find("\n\n") {
            let frame: String = buf.drain(..i + 2).collect();
            for line in frame.lines() {
                let Some(json) = line.strip_prefix("data: ") else { continue };
                let Ok(e) = serde_json::from_str::<serde_json::Value>(json) else { continue };
                if e.pointer("/data/sessionID").and_then(|i| i.as_str()) != Some(session) {
                    continue;
                }
                match e.get("type").and_then(|t| t.as_str()).unwrap_or_default() {
                    "session.text.delta" => {
                        let d = e.pointer("/data/delta").or_else(|| e.pointer("/data/text")).and_then(|d| d.as_str());
                        if let Some(d) = d {
                            streamed.push_str(d);
                            if let Some(tx) = &deltas {
                                let _ = tx.send(d.to_string());
                            }
                        }
                    }
                    "session.execution.succeeded" => {
                        end = Some("succeeded");
                        break 'outer;
                    }
                    "session.execution.failed" => {
                        end = Some("failed");
                        break 'outer;
                    }
                    "session.execution.interrupted" => {
                        end = Some("interrupted");
                        break 'outer;
                    }
                    _ => {}
                }
            }
        }
    }

    // The message list is the record: the reply text, and the error if the turn failed.
    let mut out = TurnOutcome { ok: end == Some("succeeded"), interrupted: end == Some("interrupted"), text: String::new(), error: String::new(), retry_after_ms: None };
    let mut polls = 0;
    loop {
        let (_, v) = srv.json(reqwest::Method::GET, &format!("/api/session/{session}/message?order=desc&limit=30"), None).await?;
        let msgs = v.get("data").and_then(|d| d.as_array()).cloned().unwrap_or_default();
        let (reply, idle) = read_turn(&msgs, &prompt_id);
        if let Some(idle) = idle {
            match idle.get("outcome").and_then(|o| o.as_str()) {
                Some("succeeded") => out.ok = true,
                Some("interrupted") => out.interrupted = true,
                Some("failed") => out.ok = false,
                _ => {}
            }
            if let Some(err) = idle.get("error") {
                let kind = err.get("type").and_then(|t| t.as_str()).unwrap_or("error");
                let msg = err.get("message").and_then(|m| m.as_str()).unwrap_or_default();
                out.error = format!("{kind}: {msg}");
                out.retry_after_ms = err.get("retryAfterMs").and_then(|r| r.as_u64());
            }
            out.text = if reply.trim().is_empty() { streamed.clone() } else { reply };
            return Ok(out);
        }
        // Not idle yet (the stream ended early): keep waiting unless the user stopped it.
        polls += 1;
        if cancelled.load(Ordering::SeqCst) && polls > 4 {
            out.interrupted = true;
            out.text = streamed;
            return Ok(out);
        }
        tokio::time::sleep(Duration::from_millis(700)).await;
    }
}

/// From a newest-first message list: the reply text since `prompt_id` was sent, and the `idle`
/// message that closes the turn (None while it's still running).
fn read_turn(msgs: &[serde_json::Value], prompt_id: &str) -> (String, Option<serde_json::Value>) {
    let mut idle = None;
    let mut replies: Vec<String> = vec![];
    for m in msgs {
        if m.get("id").and_then(|i| i.as_str()) == Some(prompt_id) {
            break;
        }
        match m.get("type").and_then(|t| t.as_str()) {
            Some("idle") if idle.is_none() => idle = Some(m.clone()),
            Some("assistant") => {
                let mut parts: Vec<&str> = vec![];
                for p in m.get("content").and_then(|c| c.as_array()).into_iter().flatten() {
                    if p.get("type").and_then(|t| t.as_str()) == Some("text") {
                        if let Some(t) = p.get("text").and_then(|t| t.as_str()) {
                            parts.push(t);
                        }
                    }
                }
                replies.push(parts.join(""));
            }
            _ => {}
        }
    }
    replies.reverse();
    (replies.into_iter().filter(|r| !r.trim().is_empty()).collect::<Vec<_>>().join("\n\n"), idle)
}

/// One question to an opencode model, with no tools and no project folder. Paid models use the
/// Zen API when a key is set; free ones go through the opencode CLI.
pub async fn ask(cfg: &Config, model: &str, prompt: &str, timeout: Duration, max_tokens: u32) -> anyhow::Result<String> {
    let model = model.to_string();
    let fut = async {
        if let (Some(key), false) = (api_key(cfg), is_free(cfg, &model)) {
            judge_http(&key, &model, prompt, max_tokens).await
        } else {
            // A neutral cwd so the judge never touches the user's project.
            let cwd = crate::config::routee_home().join("judge");
            std::fs::create_dir_all(&cwd)?;
            let o = run(cfg, &cwd.to_string_lossy(), &model, Some("low"), prompt, None, None).await?;
            if !o.ok {
                anyhow::bail!("judge exited with an error: {}", o.stderr.lines().last().unwrap_or(""));
            }
            Ok(o.output)
        }
    };
    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| anyhow::anyhow!("{model} timed out after {} ms", timeout.as_millis()))?
}

async fn judge_http(key: &str, model: &str, prompt: &str, max_tokens: u32) -> anyhow::Result<String> {
    let model_id = model.strip_prefix("opencode/").unwrap_or(model);
    let body = serde_json::json!({
        "model": model_id,
        "messages": [{"role": "user", "content": prompt}],
        "temperature": 0,
        "max_tokens": max_tokens
    });
    let res: serde_json::Value = crate::net::client()?
        .post(ZEN_CHAT_URL)
        .bearer_auth(key)
        .json(&body)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(res
        .pointer("/choices/0/message/content")
        .and_then(|c| c.as_str())
        .unwrap_or_default()
        .to_string())
}

/// Lists models with `opencode models`, falling back to the configured free list.
pub async fn list_models(cfg: &Config) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    if let Some(bin) = proc_util::resolve_program(&cfg.opencode_path) {
        let mut cmd = proc_util::command(&bin);
        cmd.arg("models").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        if let Ok(Ok(o)) = tokio::time::timeout(Duration::from_secs(20), cmd.output()).await {
            for l in String::from_utf8_lossy(&o.stdout).lines() {
                let l = proc_util::strip_ansi(l).trim().to_string();
                if l.contains('/') && !l.contains(' ') {
                    out.push(l);
                }
            }
        }
    }
    if out.is_empty() {
        out = cfg.router.catalog.iter().filter(|m| m.provider == "opencode").map(|m| m.id.clone()).collect();
    }
    out
}

pub async fn version(path: &str) -> Option<String> {
    let bin = proc_util::resolve_program(path)?;
    let mut cmd = proc_util::command(&bin);
    cmd.arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let o = tokio::time::timeout(Duration::from_secs(15), cmd.output()).await.ok()?.ok()?;
    Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variant_is_appended_once() {
        assert_eq!(selector("opencode/big-pickle", Some("high")), "opencode/big-pickle#high");
        assert_eq!(selector("opencode/x#low", Some("high")), "opencode/x#low");
        assert_eq!(selector("opencode/x", None), "opencode/x");
    }

    #[test]
    fn model_refs_split_provider_model_and_variant() {
        assert_eq!(model_ref("opencode/big-pickle#high"), serde_json::json!({"providerID":"opencode","id":"big-pickle","variant":"high"}));
        assert_eq!(model_ref("anthropic/claude-x"), serde_json::json!({"providerID":"anthropic","id":"claude-x"}));
    }

    #[test]
    fn turn_reply_is_read_back_to_the_prompt() {
        let msgs: Vec<serde_json::Value> = serde_json::from_str(r#"[
            {"id":"m5","type":"idle","outcome":"succeeded"},
            {"id":"m4","type":"assistant","content":[{"type":"text","text":"done"}]},
            {"id":"m3","type":"assistant","content":[{"type":"text","text":"looking"},{"type":"tool"}]},
            {"id":"m2","type":"user","text":"go"},
            {"id":"m1","type":"assistant","content":[{"type":"text","text":"older turn"}]}
        ]"#).unwrap();
        let (reply, idle) = read_turn(&msgs, "m2");
        assert_eq!(reply, "looking\n\ndone");
        assert_eq!(idle.unwrap()["outcome"], "succeeded");
        // Still running: no idle message yet.
        assert!(read_turn(&msgs[1..], "m2").1.is_none());
    }

    #[test]
    fn paths_compare_across_separators_and_case() {
        assert!(same_path("C:\\Users\\example\\proj\\", "c:/users/example/proj"));
        assert!(!same_path("C:/a", "C:/b"));
    }

    #[test]
    fn only_the_editing_modes_get_more_than_reading() {
        for mode in ["plan", "manual", "default", "something"] {
            let rules = permissions(mode);
            let rules = rules.as_array().unwrap();
            assert_eq!(rules[0], serde_json::json!({"action":"*","resource":"*","effect":"deny"}), "{mode}");
            for r in &rules[1..] {
                assert_ne!(r["effect"], "ask", "{mode}");
                assert!(r["effect"] == "deny" || ["read", "grep", "glob"].contains(&r["action"].as_str().unwrap()), "{mode}: {r}");
            }
        }
        for mode in ["accept-edits", "auto"] {
            assert_eq!(permissions(mode), serde_json::json!([{"action":"*","resource":"*","effect":"allow"}]), "{mode}");
        }
    }

    /// An opencode server that knows one session, in `C:/p`. Answers `patch` to a change of its
    /// rules, and hands back every request as `METHOD path body`.
    async fn fake_server(patch: u16) -> (Server, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let (mut got, mut buf) = (Vec::new(), [0u8; 4096]);
                let (head, body) = loop {
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    got.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&got).into_owned();
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let length = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap()));
                        if body.len() >= length.unwrap_or(0usize) {
                            break (head.to_string(), body.to_string());
                        }
                    }
                    if n == 0 {
                        break (text, String::new());
                    }
                };
                let request = head.lines().next().unwrap_or_default().trim_end_matches(" HTTP/1.1").to_string();
                let status = if request.starts_with("PATCH") { patch } else { 200 };
                log.lock().unwrap().push(format!("{request} {body}"));
                let reply = r#"{"data":{"id":"s1","location":{"directory":"C:/p"},"model":{"providerID":"opencode","id":"m"}}}"#;
                let _ = sock.write_all(format!("HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len()).as_bytes()).await;
            }
        });
        (Server { base, password: "p".into() }, seen)
    }

    #[tokio::test]
    async fn a_continued_session_is_given_this_turns_rules() {
        let (srv, seen) = fake_server(200).await;
        let got = ensure_session(&srv, "C:/p", Some("s1"), "opencode/m", "plan").await.unwrap();
        assert_eq!(got, ("s1".to_string(), true));
        let want = format!("PATCH /api/session/s1 {}", serde_json::json!({ "permissions": permissions("plan") }));
        assert!(seen.lock().unwrap().contains(&want), "{:?}", seen.lock().unwrap());
    }

    #[tokio::test]
    async fn a_continued_session_that_refuses_the_rules_does_not_run() {
        let (srv, _) = fake_server(400).await;
        let e = ensure_session(&srv, "C:/p", Some("s1"), "opencode/m", "plan").await.unwrap_err();
        assert!(e.to_string().contains("permissions"), "{e}");
    }

    #[tokio::test]
    async fn a_new_session_starts_with_the_modes_rules() {
        let (srv, seen) = fake_server(200).await;
        ensure_session(&srv, "C:/p", None, "opencode/m", "manual").await.unwrap();
        let sent: Vec<String> = seen.lock().unwrap().clone();
        let body: serde_json::Value = serde_json::from_str(sent[0].strip_prefix("POST /api/session ").unwrap()).unwrap();
        assert_eq!(body["permissions"], permissions("manual"));
    }

    #[test]
    fn free_detection() {
        let cfg = Config::default();
        assert!(is_free(&cfg, "opencode/deepseek-v4.1-flash-free"));
        assert!(is_free(&cfg, "opencode/big-pickle"));
        assert!(!is_free(&cfg, "opencode/claude-haiku-5-5"));
    }
}
