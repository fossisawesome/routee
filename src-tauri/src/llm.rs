//! Streaming model clients for routee's own agent loop.
//!
//! Two wire formats cover almost every provider:
//! - "openai": OpenAI-compatible chat completions (Zen, OpenAI, OpenRouter, Ollama,
//!   LM Studio, vLLM, …)
//! - "anthropic": the Anthropic Messages API, with an API key.
//!
//! Conversations are kept in a provider-neutral form (`Msg`) and converted per request, so a
//! session can move between providers.

use crate::config::ApiProvider;
use crate::router::Effort;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Call {
    pub id: String,
    pub name: String,
    pub args: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "role", rename_all = "snake_case")]
pub enum Msg {
    User { text: String },
    Assistant {
        text: String,
        #[serde(default)]
        calls: Vec<Call>,
        /// Anthropic thinking blocks, replayed verbatim (they carry signatures) on tool turns.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        thinking: Vec<Value>,
    },
    Tool { id: String, name: String, content: String, is_error: bool },
}

#[derive(Debug, Clone)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub schema: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stop {
    End,
    ToolUse,
    MaxTokens,
    Refusal,
    Other(String),
}

#[derive(Debug, Clone)]
pub struct Reply {
    pub text: String,
    pub calls: Vec<Call>,
    pub thinking: Vec<Value>,
    /// Reasoning text from OpenAI-compatible providers (`reasoning_content` or `reasoning`), only
    /// for showing to the user: never sent back to the model, never part of `text`.
    pub reasoning: String,
    pub stop: Stop,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ErrKind {
    /// 429 / overloaded: try another model.
    RateLimit,
    /// 401 / 403: the key is wrong or missing.
    Auth,
    /// 400: the request was rejected.
    BadRequest,
    Cancelled,
    Other,
}

#[derive(Debug, Clone)]
pub struct CallError {
    pub kind: ErrKind,
    pub message: String,
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

fn cerr(kind: ErrKind, message: impl Into<String>) -> CallError {
    CallError { kind, message: message.into() }
}

/// Per-turn switches, turned off when a provider rejects an optional field.
#[derive(Debug, Clone, Default)]
pub struct Quirks {
    pub no_effort: bool,
    pub no_stream_options: bool,
    /// The provider rejected the output-limit field a JSON call used first, so the other name is tried.
    pub swap_token_param: bool,
}

pub struct Request<'a> {
    pub provider: &'a ApiProvider,
    pub key: Option<String>,
    pub model: &'a str,
    pub system: &'a str,
    pub messages: &'a [Msg],
    pub tools: &'a [ToolDef],
    pub effort: Effort,
    /// Ask for a JSON object reply (`response_format`), for calls that must parse the answer, such
    /// as the judge. Only providers that speak the OpenAI format take it; one that rejects it is
    /// retried without it, like the other optional fields.
    pub json: bool,
}

/// Runs one model call, streaming text through `on_text`. Retries once without optional
/// fields if the provider rejects them.
pub async fn complete(
    req: &Request<'_>,
    quirks: &mut Quirks,
    on_text: &mut (dyn FnMut(&str) + Send),
    cancel: &Arc<AtomicBool>,
) -> Result<Reply, CallError> {
    complete_with_images(req, quirks, on_text, cancel, &[]).await
}

/// Keep image bytes out of persisted chat logs and attach them only to this turn.
pub async fn complete_with_images(
    req: &Request<'_>, quirks: &mut Quirks, on_text: &mut (dyn FnMut(&str) + Send),
    cancel: &Arc<AtomicBool>, images: &[(&str, String)],
) -> Result<Reply, CallError> {
    let first = call_once(req, quirks, on_text, cancel, images).await;
    match first {
        Err(e) if e.kind == ErrKind::BadRequest && !(quirks.no_effort && quirks.no_stream_options) => {
            quirks.no_effort = true;
            quirks.no_stream_options = true;
            quirks.swap_token_param = true;
            call_once(req, quirks, on_text, cancel, images).await
        }
        other => other,
    }
}

fn attach_images(body: &mut Value, images: &[(&str, String)], anthropic: bool, responses: bool) {
    if images.is_empty() { return; }
    let Some(rows) = body[if responses { "input" } else { "messages" }].as_array_mut() else { return };
    let Some(user) = rows.iter_mut().rev().find(|m| m["role"] == "user" && (m["content"].is_string()
        || m["content"].as_array().is_some_and(|parts| parts.iter().any(|p| p["type"] == "text")))) else { return };
    let mut parts = match user["content"].take() {
        Value::Array(parts) => parts,
        text => vec![json!({"type": if responses { "input_text" } else { "text" }, "text":text})],
    };
    for (mime, data) in images {
        let url = format!("data:{mime};base64,{data}");
        parts.push(if anthropic { json!({"type":"image","source":{"type":"base64","media_type":mime,"data":data}}) }
            else if responses { json!({"type":"input_image","image_url":url}) }
            else { json!({"type":"image_url","image_url":{"url":url}}) });
    }
    user["content"] = Value::Array(parts);
}

#[test]
fn image_stays_with_request_after_tool_results() {
    let mut b = json!({"messages":[{"role":"user","content":"review"},{"role":"user","content":[{"type":"tool_result"}]}]});
    attach_images(&mut b, &[("image/png", "YWJj".into())], true, false);
    assert_eq!(b["messages"][0]["content"][1]["source"]["data"], "YWJj");
    assert_eq!(b["messages"][1]["content"].as_array().unwrap().len(), 1);
    let mut chat = json!({"messages":[{"role":"user","content":"review"}]});
    attach_images(&mut chat, &[("image/png","YWJj".into())],false,false);
    assert_eq!(chat["messages"][0]["content"][1]["image_url"]["url"], "data:image/png;base64,YWJj");
    let mut responses = json!({"input":[{"role":"user","content":"review"}]});
    attach_images(&mut responses, &[("image/png","YWJj".into())],false,true);
    assert_eq!(responses["input"][0]["content"][1]["type"],"input_image");
}

async fn call_once(
    req: &Request<'_>,
    quirks: &Quirks,
    on_text: &mut (dyn FnMut(&str) + Send),
    cancel: &Arc<AtomicBool>,
    images: &[(&str, String)],
) -> Result<Reply, CallError> {
    let base = req.provider.base_url.trim_end_matches('/');
    let (url, mut body) = match req.provider.kind.as_str() {
        "anthropic" => (format!("{base}/v1/messages"), anthropic_body(req, quirks)),
        _ if uses_responses(req.provider) => (format!("{base}/responses"), responses_body(req, quirks)),
        _ => (format!("{base}/chat/completions"), openai_body(req, quirks)),
    };
    let anthropic = req.provider.kind == "anthropic";
    let responses = !anthropic && uses_responses(req.provider);
    attach_images(&mut body, images, anthropic, responses);
    if req.json {
        apply_json_limit(&mut body, req, quirks);
        if !responses && !anthropic && !quirks.no_effort && !is_reasoning_model(req.model) { body["temperature"] = json!(0); }
        if anthropic && !quirks.no_effort && body.get("thinking").is_none() { body["temperature"] = json!(0); }
    }
    let client = crate::net::client_builder()
        .connect_timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| cerr(ErrKind::Other, e.to_string()))?;
    let mut rb = client.post(&url).json(&body).header("accept", "text/event-stream");
    if req.provider.kind == "anthropic" {
        rb = rb.header("anthropic-version", "2023-06-01");
        if let Some(k) = &req.key {
            rb = rb.header("x-api-key", k);
        }
    } else if let Some(k) = &req.key {
        rb = rb.bearer_auth(k);
    }
    if req.provider.id == "openrouter" {
        rb = rb.header("X-Title", "routee");
    }
    let resp = tokio::select! {
        r = rb.send() => r.map_err(|e| cerr(ErrKind::Other, format!("could not reach {}: {e}", req.provider.name)))?,
        _ = wait_cancel(cancel) => return Err(cerr(ErrKind::Cancelled, "stopped")),
    };
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        let msg = error_message(&text).unwrap_or_else(|| crate::store::clip(&text, 400));
        let kind = match status.as_u16() {
            401 | 403 => ErrKind::Auth,
            429 | 529 | 503 => ErrKind::RateLimit,
            400 | 404 | 422 => ErrKind::BadRequest,
            _ => ErrKind::Other,
        };
        return Err(cerr(kind, format!("{} {}: {msg}", req.provider.name, status.as_u16())));
    }

    // Read the body on its own task so a stop request never waits on the network.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Result<Vec<u8>, String>>();
    let reader = tokio::spawn(async move {
        let mut resp = resp;
        loop {
            match tokio::time::timeout(Duration::from_secs(300), resp.chunk()).await {
                Ok(Ok(Some(b))) => {
                    if tx.send(Ok(b.to_vec())).is_err() {
                        break;
                    }
                }
                Ok(Ok(None)) => break,
                Ok(Err(e)) => {
                    let _ = tx.send(Err(e.to_string()));
                    break;
                }
                Err(_) => {
                    let _ = tx.send(Err("no data from the model for 5 minutes".into()));
                    break;
                }
            }
        }
    });

    let mut parser = if req.provider.kind == "anthropic" {
        Parser::anthropic()
    } else if uses_responses(req.provider) {
        Parser::responses()
    } else {
        Parser::openai()
    };
    let mut buf = String::new();
    loop {
        let next = tokio::select! {
            n = rx.recv() => n,
            _ = wait_cancel(cancel) => { reader.abort(); return Err(cerr(ErrKind::Cancelled, "stopped")); }
        };
        let Some(chunk) = next else { break };
        let bytes = chunk.map_err(|e| cerr(ErrKind::Other, e))?;
        buf.push_str(&String::from_utf8_lossy(&bytes));
        while let Some(i) = buf.find('\n') {
            let line = buf[..i].trim_end_matches('\r').to_string();
            buf.drain(..=i);
            if let Some(data) = line.strip_prefix("data:") {
                let data = data.trim();
                if data == "[DONE]" || data.is_empty() {
                    continue;
                }
                match serde_json::from_str::<Value>(data) {
                    Ok(v) => parser.feed(&v, on_text)?,
                    Err(_) => continue,
                }
            }
        }
    }
    Ok(parser.finish())
}

async fn wait_cancel(cancel: &Arc<AtomicBool>) {
    while !cancel.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

fn error_message(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    let e = v.get("error")?;
    Some(match e {
        Value::String(s) => s.clone(),
        _ => e.get("message").and_then(|m| m.as_str()).map(String::from).unwrap_or_else(|| e.to_string()),
    })
}

// ---------- request bodies ----------

fn openai_effort(e: Effort) -> &'static str {
    match e {
        Effort::Low => "low",
        Effort::Medium => "medium",
        _ => "high",
    }
}

pub fn openai_messages(system: &str, messages: &[Msg]) -> Vec<Value> {
    let mut out = vec![json!({"role": "system", "content": system})];
    for m in messages {
        match m {
            Msg::User { text } => out.push(json!({"role": "user", "content": text})),
            Msg::Assistant { text, calls, .. } => {
                let mut v = json!({"role": "assistant", "content": if text.is_empty() && !calls.is_empty() { Value::Null } else { json!(text) }});
                if !calls.is_empty() {
                    v["tool_calls"] = Value::Array(
                        calls
                            .iter()
                            .map(|c| json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.args.to_string()}}))
                            .collect(),
                    );
                }
                out.push(v);
            }
            Msg::Tool { id, content, .. } => out.push(json!({"role": "tool", "tool_call_id": id, "content": content})),
        }
    }
    out
}

/// OpenAI's reasoning models (o-series, gpt-5 and later): they reject `max_tokens` and
/// `temperature`, and spend part of the output limit on reasoning before they write.
fn is_reasoning_model(model: &str) -> bool {
    let m = model.rsplit('/').next().unwrap_or(model).to_ascii_lowercase();
    let o_series = m.strip_prefix('o').is_some_and(|rest| rest.chars().next().is_some_and(|c| c.is_ascii_digit()));
    o_series || m.starts_with("gpt-5") || m.starts_with("gpt-6")
}

/// Output tokens a JSON call may use for its reply. Reasoning models get room to think first.
fn json_limit(req: &Request<'_>, q: &Quirks, anthropic: bool) -> u32 {
    let base = if req.system.contains(crate::router::JUDGE_CORE) { 1024 } else { 4096 };
    if anthropic {
        // The limit has to stay above the thinking budget, which the request may carry.
        base + anthropic_budget(req, q)
    } else if is_reasoning_model(req.model) {
        base + 8192
    } else {
        base
    }
}

/// Sets the output limit on a JSON call's body, under the name the API takes: Anthropic and
/// the Responses API have their own, and OpenAI's reasoning models want `max_completion_tokens`
/// where other chat APIs want `max_tokens`. After a 400 the other chat name is tried.
fn apply_json_limit(body: &mut Value, req: &Request<'_>, q: &Quirks) {
    let anthropic = req.provider.kind == "anthropic";
    let responses = !anthropic && uses_responses(req.provider);
    let limit = json_limit(req, q, anthropic);
    let name = if responses {
        "max_output_tokens"
    } else if anthropic {
        "max_tokens"
    } else if is_reasoning_model(req.model) != q.swap_token_param {
        "max_completion_tokens"
    } else {
        "max_tokens"
    };
    if let Some(map) = body.as_object_mut() {
        map.remove("max_tokens");
        map.remove("max_completion_tokens");
        map.remove("max_output_tokens");
    }
    body[name] = json!(limit);
}

fn openai_body(req: &Request<'_>, q: &Quirks) -> Value {
    let mut body = json!({
        "model": req.model,
        "messages": openai_messages(req.system, req.messages),
        "stream": true,
    });
    if !req.tools.is_empty() {
        body["tools"] = Value::Array(
            req.tools
                .iter()
                .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.schema}}))
                .collect(),
        );
    }
    if !q.no_stream_options {
        body["stream_options"] = json!({"include_usage": true});
    }
    if req.json && !q.no_effort {
        body["response_format"] = json!({"type": "json_object"});
    }
    if !q.no_effort && req.effort != Effort::Medium {
        body["reasoning_effort"] = json!(openai_effort(req.effort));
    }
    body
}

/// OpenAI's own API. Only its Responses API streams reasoning summaries; chat completions doesn't.
fn uses_responses(p: &ApiProvider) -> bool {
    p.kind == "openai" && p.base_url.contains("api.openai.com")
}

/// Conversation as Responses API input items.
pub fn responses_input(messages: &[Msg]) -> Vec<Value> {
    let mut out = vec![];
    for m in messages {
        match m {
            Msg::User { text } => out.push(json!({"role": "user", "content": text})),
            Msg::Assistant { text, calls, .. } => {
                if !text.is_empty() {
                    out.push(json!({"role": "assistant", "content": text}));
                }
                for c in calls {
                    out.push(json!({"type": "function_call", "call_id": c.id, "name": c.name, "arguments": c.args.to_string()}));
                }
            }
            Msg::Tool { id, content, .. } => out.push(json!({"type": "function_call_output", "call_id": id, "output": content})),
        }
    }
    out
}

fn responses_body(req: &Request<'_>, q: &Quirks) -> Value {
    let mut body = json!({
        "model": req.model,
        "instructions": req.system,
        "input": responses_input(req.messages),
        "stream": true,
        "store": false,
    });
    if !req.tools.is_empty() {
        body["tools"] = Value::Array(
            req.tools
                .iter()
                .map(|t| json!({"type": "function", "name": t.name, "description": t.description, "parameters": t.schema, "strict": false}))
                .collect(),
        );
    }
    if req.json && !q.no_effort {
        body["text"] = json!({"format": {"type": "json_object"}});
    }
    if !q.no_effort {
        // `summary` makes the model send its reasoning summaries back, shown as thinking.
        body["reasoning"] = json!({"effort": openai_effort(req.effort), "summary": "auto"});
    }
    body
}

/// Anthropic accepts tool ids matching [A-Za-z0-9_-]+; other providers' ids (e.g. "functions.Write:0") are rewritten
/// the same way on both the call and its result, so a session can move between providers.
fn anthropic_id(id: &str) -> String {
    let s: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
    if s.is_empty() { "toolu_none".into() } else { s }
}

/// Anthropic wants alternating turns, with tool results inside a user turn.
pub fn anthropic_messages(messages: &[Msg], with_thinking: bool) -> Vec<Value> {
    let mut out: Vec<Value> = vec![];
    let push = |role: &str, block: Value, out: &mut Vec<Value>| {
        if let Some(last) = out.last_mut() {
            if last["role"] == role {
                last["content"].as_array_mut().unwrap().push(block);
                return;
            }
        }
        out.push(json!({"role": role, "content": [block]}));
    };
    for m in messages {
        match m {
            Msg::User { text } => push("user", json!({"type": "text", "text": text}), &mut out),
            Msg::Assistant { text, calls, thinking } => {
                if with_thinking {
                    for t in thinking {
                        push("assistant", t.clone(), &mut out);
                    }
                }
                if !text.is_empty() {
                    push("assistant", json!({"type": "text", "text": text}), &mut out);
                }
                for c in calls {
                    let input = if c.args.is_object() { c.args.clone() } else { json!({}) };
                    push("assistant", json!({"type": "tool_use", "id": anthropic_id(&c.id), "name": c.name, "input": input}), &mut out);
                }
                if text.is_empty() && calls.is_empty() {
                    push("assistant", json!({"type": "text", "text": "(no reply)"}), &mut out);
                }
            }
            Msg::Tool { id, content, is_error, .. } => push(
                "user",
                json!({"type": "tool_result", "tool_use_id": anthropic_id(id), "content": content, "is_error": is_error}),
                &mut out,
            ),
        }
    }
    out
}

fn thinking_budget(e: Effort) -> u32 {
    match e {
        Effort::Low => 1_024,
        Effort::Medium => 2_048,
        Effort::High => 8_192,
        Effort::Xhigh => 16_384,
        Effort::Max => 32_000,
    }
}

/// Thinking budget for an Anthropic call. The judge's JSON call stays without it: it runs under a
/// short timeout and only needs a verdict.
fn anthropic_budget(req: &Request<'_>, q: &Quirks) -> u32 {
    if q.no_effort || (req.json && req.effort == Effort::Low) { 0 } else { thinking_budget(req.effort) }
}

fn anthropic_body(req: &Request<'_>, q: &Quirks) -> Value {
    let budget = anthropic_budget(req, q);
    let mut body = json!({
        "model": req.model,
        "max_tokens": 16_000 + budget,
        "stream": true,
        "system": [{"type": "text", "text": req.system, "cache_control": {"type": "ephemeral"}}],
        "messages": anthropic_messages(req.messages, budget > 0),
    });
    if !req.tools.is_empty() {
        let n = req.tools.len();
        body["tools"] = Value::Array(
            req.tools
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let mut v = json!({"name": t.name, "description": t.description, "input_schema": t.schema});
                    if i + 1 == n {
                        v["cache_control"] = json!({"type": "ephemeral"});
                    }
                    v
                })
                .collect(),
        );
    }
    if req.json && !q.no_effort && req.system.contains(crate::router::JUDGE_CORE) {
        let mut scores = serde_json::Map::new();
        let names = ["scope", "reasoning", "ambiguity", "risk", "context", "verify"];
        for name in names { scores.insert(name.into(), json!({"type":"number"})); }
        let flags = ["needs_vision","needs_tools","needs_web","needs_long_context","needs_bulk_parallel"];
        let needs: serde_json::Map<String, Value> = flags.iter().map(|f| (f.to_string(), json!({"type":"boolean"}))).collect();
        body["output_config"] = json!({"format":{"type":"json_schema","schema":{
            "type":"object","additionalProperties":false,
            "required":["axes","needs","task","confidence","why","questions"],
            "properties":{
                "needs":{"type":"object","properties":needs,"required":flags,"additionalProperties":false},
                "axes":{"type":"object","properties":scores,"required":names,"additionalProperties":false},
                "task":{"type":"string"},"confidence":{"type":"number"},"why":{"type":"string"},
                "questions":{"type":"array","items":{"type":"object","additionalProperties":false,
                    "required":["kind","question","default"],"properties":{
                        "kind":{"type":"string","enum":["blocking","optional"]},
                        "question":{"type":"string"},"default":{"type":"string"}
                    }}}
            }
        }}});
    }
    if budget > 0 {
        body["thinking"] = json!({"type": "enabled", "budget_tokens": budget});
    }
    body
}

// ---------- stream parsing ----------

#[derive(Default)]
struct PartialCall {
    id: String,
    name: String,
    args: String,
}

#[derive(Default)]
struct Block {
    kind: String,
    text: String,
    signature: String,
    data: String,
    call: PartialCall,
}

struct Parser {
    anthropic: bool,
    responses: bool,
    text: String,
    reasoning: String,
    calls: BTreeMap<usize, PartialCall>,
    blocks: BTreeMap<usize, Block>,
    stop: Option<String>,
    input_tokens: u64,
    output_tokens: u64,
}

impl Parser {
    fn openai() -> Self {
        Self { anthropic: false, responses: false, text: String::new(), reasoning: String::new(), calls: BTreeMap::new(), blocks: BTreeMap::new(), stop: None, input_tokens: 0, output_tokens: 0 }
    }

    fn anthropic() -> Self {
        Self { anthropic: true, ..Self::openai() }
    }

    fn responses() -> Self {
        Self { responses: true, ..Self::openai() }
    }

    fn feed(&mut self, v: &Value, on_text: &mut (dyn FnMut(&str) + Send)) -> Result<(), CallError> {
        if self.responses {
            return self.feed_responses(v, on_text);
        }
        if let Some(e) = v.get("error") {
            let msg = e.get("message").and_then(|m| m.as_str()).unwrap_or("stream error").to_string();
            let t = e.get("type").and_then(|m| m.as_str()).unwrap_or("");
            let kind = if t.contains("overloaded") || t.contains("rate_limit") || msg.to_lowercase().contains("rate limit") {
                ErrKind::RateLimit
            } else {
                ErrKind::Other
            };
            return Err(cerr(kind, msg));
        }
        if self.anthropic { self.feed_anthropic(v, on_text) } else { self.feed_openai(v, on_text) }
        Ok(())
    }

    /// Responses API events: text and reasoning summaries stream as deltas, and each finished
    /// function call arrives whole in `response.output_item.done`.
    fn feed_responses(&mut self, v: &Value, on_text: &mut (dyn FnMut(&str) + Send)) -> Result<(), CallError> {
        let s = |p: &str| v.get(p).and_then(|x| x.as_str()).unwrap_or("");
        match s("type") {
            "response.output_text.delta" => {
                let t = s("delta");
                if !t.is_empty() {
                    self.text.push_str(t);
                    on_text(t);
                }
            }
            "response.reasoning_summary_text.delta" => self.reasoning.push_str(s("delta")),
            "response.output_item.done" => {
                let item = v.get("item").cloned().unwrap_or(json!({}));
                if item.get("type").and_then(|t| t.as_str()) == Some("function_call") {
                    let idx = v.get("output_index").and_then(|i| i.as_u64()).unwrap_or(self.calls.len() as u64) as usize;
                    let p = self.calls.entry(idx).or_default();
                    p.id = item.get("call_id").and_then(|x| x.as_str()).unwrap_or("").into();
                    p.name = item.get("name").and_then(|x| x.as_str()).unwrap_or("").into();
                    p.args = item.get("arguments").and_then(|x| x.as_str()).unwrap_or("").into();
                }
            }
            "response.completed" | "response.incomplete" => {
                if let Some(u) = v.pointer("/response/usage") {
                    self.input_tokens = u.get("input_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
                    self.output_tokens = u.get("output_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
                }
                self.stop = Some(match v.pointer("/response/incomplete_details/reason").and_then(|r| r.as_str()) {
                    Some("max_output_tokens") => "length".into(),
                    Some("content_filter") => "content_filter".into(),
                    _ => "stop".into(),
                });
            }
            "response.failed" | "error" => {
                let msg = v.pointer("/response/error/message").or_else(|| v.get("message")).and_then(|m| m.as_str()).unwrap_or("stream error");
                let kind = if msg.to_lowercase().contains("rate limit") { ErrKind::RateLimit } else { ErrKind::Other };
                return Err(cerr(kind, msg));
            }
            _ => {}
        }
        Ok(())
    }

    fn feed_openai(&mut self, v: &Value, on_text: &mut (dyn FnMut(&str) + Send)) {
        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
            self.input_tokens = u.get("prompt_tokens").and_then(|x| x.as_u64()).unwrap_or(self.input_tokens);
            self.output_tokens = u.get("completion_tokens").and_then(|x| x.as_u64()).unwrap_or(self.output_tokens);
        }
        let Some(choice) = v.pointer("/choices/0") else { return };
        if let Some(r) = choice.get("finish_reason").and_then(|r| r.as_str()) {
            self.stop = Some(r.to_string());
        }
        let Some(delta) = choice.get("delta") else { return };
        // DeepSeek and others send `reasoning_content`; OpenRouter sends `reasoning`.
        if let Some(t) = delta.get("reasoning_content").or_else(|| delta.get("reasoning")).and_then(|t| t.as_str()) {
            self.reasoning.push_str(t);
        }
        if let Some(t) = delta.get("content").and_then(|t| t.as_str()) {
            if !t.is_empty() {
                self.text.push_str(t);
                on_text(t);
            }
        }
        if let Some(calls) = delta.get("tool_calls").and_then(|c| c.as_array()) {
            for (pos, c) in calls.iter().enumerate() {
                let idx = c.get("index").and_then(|i| i.as_u64()).map(|i| i as usize).unwrap_or(pos);
                let p = self.calls.entry(idx).or_default();
                if let Some(id) = c.get("id").and_then(|x| x.as_str()) {
                    if !id.is_empty() {
                        p.id = id.to_string();
                    }
                }
                if let Some(n) = c.pointer("/function/name").and_then(|x| x.as_str()) {
                    p.name.push_str(n);
                }
                if let Some(a) = c.pointer("/function/arguments") {
                    match a {
                        Value::String(s) => p.args.push_str(s),
                        Value::Object(_) => p.args = a.to_string(),
                        _ => {}
                    }
                }
            }
        }
    }

    fn feed_anthropic(&mut self, v: &Value, on_text: &mut (dyn FnMut(&str) + Send)) {
        let idx = v.get("index").and_then(|i| i.as_u64()).unwrap_or(0) as usize;
        match v.get("type").and_then(|t| t.as_str()).unwrap_or("") {
            "message_start" => {
                if let Some(u) = v.pointer("/message/usage") {
                    let n = |k: &str| u.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
                    self.input_tokens = n("input_tokens") + n("cache_read_input_tokens") + n("cache_creation_input_tokens");
                    self.output_tokens = n("output_tokens");
                }
            }
            "content_block_start" => {
                let cb = v.get("content_block").cloned().unwrap_or(json!({}));
                let mut b = Block { kind: cb.get("type").and_then(|t| t.as_str()).unwrap_or("").to_string(), ..Default::default() };
                match b.kind.as_str() {
                    "tool_use" => {
                        b.call.id = cb.get("id").and_then(|x| x.as_str()).unwrap_or("").into();
                        b.call.name = cb.get("name").and_then(|x| x.as_str()).unwrap_or("").into();
                    }
                    "redacted_thinking" => b.data = cb.get("data").and_then(|x| x.as_str()).unwrap_or("").into(),
                    "text" => {
                        if let Some(t) = cb.get("text").and_then(|x| x.as_str()) {
                            b.text.push_str(t);
                        }
                    }
                    _ => {}
                }
                self.blocks.insert(idx, b);
            }
            "content_block_delta" => {
                let Some(b) = self.blocks.get_mut(&idx) else { return };
                let d = v.get("delta").cloned().unwrap_or(json!({}));
                match d.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                    "text_delta" => {
                        let t = d.get("text").and_then(|x| x.as_str()).unwrap_or("");
                        b.text.push_str(t);
                        self.text.push_str(t);
                        on_text(t);
                    }
                    "input_json_delta" => b.call.args.push_str(d.get("partial_json").and_then(|x| x.as_str()).unwrap_or("")),
                    "thinking_delta" => b.text.push_str(d.get("thinking").and_then(|x| x.as_str()).unwrap_or("")),
                    "signature_delta" => b.signature.push_str(d.get("signature").and_then(|x| x.as_str()).unwrap_or("")),
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(r) = v.pointer("/delta/stop_reason").and_then(|r| r.as_str()) {
                    self.stop = Some(r.to_string());
                }
                if let Some(o) = v.pointer("/usage/output_tokens").and_then(|x| x.as_u64()) {
                    self.output_tokens = o;
                }
            }
            _ => {}
        }
    }

    fn finish(self) -> Reply {
        let mut calls = vec![];
        let mut thinking = vec![];
        let parse_args = |s: &str| -> Value {
            if s.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(s).unwrap_or_else(|_| json!({"_raw": s}))
            }
        };
        if self.anthropic {
            for (_, b) in self.blocks {
                match b.kind.as_str() {
                    "tool_use" => calls.push(Call { id: b.call.id, name: b.call.name, args: parse_args(&b.call.args) }),
                    "thinking" => thinking.push(json!({"type": "thinking", "thinking": b.text, "signature": b.signature})),
                    "redacted_thinking" => thinking.push(json!({"type": "redacted_thinking", "data": b.data})),
                    _ => {}
                }
            }
        } else {
            for (i, p) in self.calls {
                let id = if p.id.is_empty() { format!("call_{i}_{}", uuid::Uuid::new_v4().simple()) } else { p.id };
                calls.push(Call { id, name: p.name, args: parse_args(&p.args) });
            }
        }
        let stop = match self.stop.as_deref() {
            Some("tool_calls") | Some("tool_use") | Some("function_call") => Stop::ToolUse,
            Some("stop") | Some("end_turn") | Some("stop_sequence") | None => {
                if calls.is_empty() { Stop::End } else { Stop::ToolUse }
            }
            Some("length") | Some("max_tokens") => Stop::MaxTokens,
            Some("content_filter") | Some("refusal") => Stop::Refusal,
            Some(other) => {
                if calls.is_empty() { Stop::Other(other.to_string()) } else { Stop::ToolUse }
            }
        };
        Reply { text: self.text, calls, thinking, reasoning: self.reasoning, stop, input_tokens: self.input_tokens, output_tokens: self.output_tokens }
    }
}

/// Lists model ids from a provider, to test its key and help fill the catalog.
pub async fn list_models(p: &ApiProvider, key: Option<String>) -> anyhow::Result<Vec<String>> {
    let base = p.base_url.trim_end_matches('/');
    let url = if p.kind == "anthropic" { format!("{base}/v1/models") } else { format!("{base}/models") };
    let client = crate::net::client_builder().timeout(Duration::from_secs(20)).build()?;
    let mut rb = client.get(url);
    if p.kind == "anthropic" {
        rb = rb.header("anthropic-version", "2023-06-01");
        if let Some(k) = &key {
            rb = rb.header("x-api-key", k);
        }
    } else if let Some(k) = &key {
        rb = rb.bearer_auth(k);
    }
    let resp = rb.send().await?;
    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        anyhow::bail!("{}: {}", status.as_u16(), error_message(&text).unwrap_or_else(|| crate::store::clip(&text, 200)));
    }
    let v: Value = serde_json::from_str(&text)?;
    let list = v.get("data").or_else(|| v.get("models")).and_then(|d| d.as_array()).cloned().unwrap_or_default();
    let mut ids: Vec<String> = list
        .iter()
        .filter_map(|m| m.get("id").or_else(|| m.get("name")).and_then(|x| x.as_str()).map(String::from))
        .collect();
    ids.sort();
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider() -> ApiProvider {
        serde_json::from_value(json!({"id": "x", "name": "X", "kind": "openai", "base_url": "http://x"})).unwrap()
    }

    #[test]
    fn a_json_request_asks_the_openai_api_for_a_json_object() {
        let p = provider();
        let msgs = [Msg::User { text: "hi".into() }];
        let req = |json| Request { provider: &p, key: None, model: "m", system: "s", messages: &msgs, tools: &[], effort: Effort::Medium, json };
        assert_eq!(openai_body(&req(true), &Quirks::default())["response_format"]["type"], "json_object");
        assert!(openai_body(&req(false), &Quirks::default()).get("response_format").is_none());
        let retried = Quirks { no_effort: true, no_stream_options: true, ..Quirks::default() };
        assert!(openai_body(&req(true), &retried).get("response_format").is_none(), "a provider that rejected it is retried without");
    }

    #[test]
    fn anthropic_low_effort_turns_think_but_the_judge_does_not() {
        let p: ApiProvider = serde_json::from_value(json!({"id": "a", "name": "A", "kind": "anthropic", "base_url": "http://a"})).unwrap();
        let msgs = [Msg::User { text: "hi".into() }];
        let req = |json| Request { provider: &p, key: None, model: "m", system: "s", messages: &msgs, tools: &[], effort: Effort::Low, json };
        assert_eq!(anthropic_body(&req(false), &Quirks::default())["thinking"]["budget_tokens"], 1024);
        assert!(anthropic_body(&req(true), &Quirks::default()).get("thinking").is_none(), "the judge's JSON call stays quick");
        assert!(anthropic_body(&req(false), &Quirks { no_effort: true, no_stream_options: true, ..Quirks::default() }).get("thinking").is_none());
    }

    fn json_body(model: &str, kind: &str, base: &str, effort: Effort, q: &Quirks) -> Value {
        let p: ApiProvider = serde_json::from_value(json!({"id": "x", "name": "X", "kind": kind, "base_url": base})).unwrap();
        let msgs = [Msg::User { text: "hi".into() }];
        let req = Request { provider: &p, key: None, model, system: crate::router::JUDGE_CORE, messages: &msgs, tools: &[], effort, json: true };
        let mut body = match kind {
            "anthropic" => anthropic_body(&req, q),
            _ if uses_responses(&p) => responses_body(&req, q),
            _ => openai_body(&req, q),
        };
        apply_json_limit(&mut body, &req, q);
        body
    }

    #[test]
    fn json_calls_name_the_output_limit_the_way_the_api_wants_it() {
        let q = Quirks::default();
        let plain = json_body("gpt-4.1", "openai", "http://x", Effort::Medium, &q);
        assert_eq!(plain["max_tokens"], 1024);
        assert!(plain.get("max_completion_tokens").is_none());
        for model in ["o3-mini", "o1", "gpt-5", "openai/gpt-5-mini", "gpt-6-luna"] {
            let body = json_body(model, "openai", "http://x", Effort::Medium, &q);
            assert!(body.get("max_tokens").is_none(), "{model} rejects max_tokens");
            assert!(body["max_completion_tokens"].as_u64().unwrap() >= 4096, "{model} needs room to reason: {body}");
        }
        let responses = json_body("gpt-5", "openai", "https://api.openai.com/v1", Effort::Medium, &q);
        assert!(responses["max_output_tokens"].as_u64().unwrap() > 1024 && responses.get("max_tokens").is_none());
        assert!(!is_reasoning_model("omni-model") && !is_reasoning_model("gpt-4o"));
    }

    #[test]
    fn a_rejected_output_limit_is_retried_under_the_other_name() {
        let retry = Quirks { no_effort: true, no_stream_options: true, swap_token_param: true };
        let plain = json_body("some-model", "openai", "http://x", Effort::Medium, &retry);
        assert!(plain.get("max_tokens").is_none() && plain["max_completion_tokens"] == 1024);
        let reasoning = json_body("o3", "openai", "http://x", Effort::Medium, &retry);
        assert!(reasoning.get("max_completion_tokens").is_none() && reasoning.get("max_tokens").is_some());
    }

    #[test]
    fn an_anthropic_json_call_keeps_its_limit_above_the_thinking_budget() {
        let body = json_body("claude", "anthropic", "http://a", Effort::High, &Quirks::default());
        let (max, budget) = (body["max_tokens"].as_u64().unwrap(), body["thinking"]["budget_tokens"].as_u64().unwrap());
        assert!(max > budget, "{max} must exceed {budget}");
    }

    #[test]
    fn only_openais_own_api_uses_the_responses_api() {
        let mut p = provider();
        assert!(!uses_responses(&p));
        p.base_url = "https://api.openai.com/v1".into();
        assert!(uses_responses(&p));
    }

    #[test]
    fn responses_body_asks_for_reasoning_summaries() {
        let mut p = provider();
        p.base_url = "https://api.openai.com/v1".into();
        let msgs = [
            Msg::User { text: "hi".into() },
            Msg::Assistant { text: String::new(), calls: vec![Call { id: "c1".into(), name: "Read".into(), args: json!({"file_path": "a.rs"}) }], thinking: vec![] },
            Msg::Tool { id: "c1".into(), name: "Read".into(), content: "ok".into(), is_error: false },
        ];
        let req = Request { provider: &p, key: None, model: "gpt-5", system: "s", messages: &msgs, tools: &[], effort: Effort::Medium, json: false };
        let body = responses_body(&req, &Quirks::default());
        assert_eq!(body["reasoning"], json!({"effort": "medium", "summary": "auto"}));
        assert_eq!(body["instructions"], "s");
        assert_eq!(body["store"], false);
        assert_eq!(body["input"][0], json!({"role": "user", "content": "hi"}));
        assert_eq!(body["input"][1]["type"], "function_call");
        assert_eq!(body["input"][2], json!({"type": "function_call_output", "call_id": "c1", "output": "ok"}));
        let plain = responses_body(&req, &Quirks { no_effort: true, no_stream_options: true, ..Quirks::default() });
        assert!(plain.get("reasoning").is_none(), "a model that rejected it is retried without");
    }

    #[test]
    fn responses_stream_keeps_reasoning_apart_and_reads_calls() {
        let mut p = Parser::responses();
        let seen = feed_all(&mut p, &[
            r#"{"type":"response.reasoning_summary_text.delta","delta":"Checking "}"#,
            r#"{"type":"response.reasoning_summary_text.delta","delta":"the file."}"#,
            r#"{"type":"response.output_text.delta","delta":"Reading."}"#,
            r#"{"type":"response.output_item.done","output_index":1,"item":{"type":"function_call","call_id":"call_9","name":"Read","arguments":"{\"file_path\":\"a.rs\"}"}}"#,
            r#"{"type":"response.completed","response":{"status":"completed","usage":{"input_tokens":50,"output_tokens":7}}}"#,
        ]);
        let r = p.finish();
        assert_eq!(seen, "Reading.");
        assert_eq!(r.reasoning, "Checking the file.");
        assert_eq!(r.text, "Reading.");
        assert_eq!(r.stop, Stop::ToolUse);
        assert_eq!(r.calls, vec![Call { id: "call_9".into(), name: "Read".into(), args: json!({"file_path": "a.rs"}) }]);
        assert_eq!((r.input_tokens, r.output_tokens), (50, 7));
    }

    #[test]
    fn responses_stream_failures_and_limits_are_reported() {
        let mut p = Parser::responses();
        let failed = json!({"type": "response.failed", "response": {"error": {"message": "bad model"}}});
        assert_eq!(p.feed(&failed, &mut |_| {}).unwrap_err().message, "bad model");
        let mut p = Parser::responses();
        feed_all(&mut p, &[r#"{"type":"response.incomplete","response":{"incomplete_details":{"reason":"max_output_tokens"}}}"#]);
        assert_eq!(p.finish().stop, Stop::MaxTokens);
    }

    fn feed_all(p: &mut Parser, lines: &[&str]) -> String {
        let mut seen = String::new();
        for l in lines {
            let v: Value = serde_json::from_str(l).unwrap();
            p.feed(&v, &mut |t: &str| seen.push_str(t)).unwrap();
        }
        seen
    }

    #[test]
    fn openai_stream_with_tool_call() {
        let mut p = Parser::openai();
        let seen = feed_all(&mut p, &[
            r#"{"choices":[{"delta":{"content":"Let me look."}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c1","function":{"name":"Read","arguments":"{\"file_"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"path\":\"a.rs\"}"}}]}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
            r#"{"choices":[],"usage":{"prompt_tokens":120,"completion_tokens":9}}"#,
        ]);
        let r = p.finish();
        assert_eq!(seen, "Let me look.");
        assert_eq!(r.stop, Stop::ToolUse);
        assert_eq!(r.calls, vec![Call { id: "c1".into(), name: "Read".into(), args: json!({"file_path": "a.rs"}) }]);
        assert_eq!((r.input_tokens, r.output_tokens), (120, 9));
    }

    #[test]
    fn openai_reasoning_is_kept_apart_from_text() {
        let mut p = Parser::openai();
        let seen = feed_all(&mut p, &[
            r#"{"choices":[{"delta":{"reasoning_content":"First, "}}]}"#,
            r#"{"choices":[{"delta":{"reasoning":"check."}}]}"#,
            r#"{"choices":[{"delta":{"reasoning_content":null,"content":"Done."}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"stop"}]}"#,
        ]);
        let r = p.finish();
        assert_eq!(seen, "Done.");
        assert_eq!(r.text, "Done.");
        assert_eq!(r.reasoning, "First, check.");
    }

    #[test]
    fn anthropic_stream_with_thinking_and_tool() {
        let mut p = Parser::anthropic();
        feed_all(&mut p, &[
            r#"{"type":"message_start","message":{"usage":{"input_tokens":50,"cache_read_input_tokens":1000,"output_tokens":1}}}"#,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hmm"}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"sig"}}"#,
            r#"{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#,
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Editing."}}"#,
            r#"{"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"tu1","name":"Edit"}}"#,
            r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"file_path\":\"x\"}"}}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":42}}"#,
        ]);
        let r = p.finish();
        assert_eq!(r.text, "Editing.");
        assert_eq!(r.stop, Stop::ToolUse);
        assert_eq!(r.calls[0].name, "Edit");
        assert_eq!(r.thinking[0]["signature"], "sig");
        assert_eq!((r.input_tokens, r.output_tokens), (1050, 42));
    }

    #[test]
    fn refusal_and_errors() {
        let mut p = Parser::anthropic();
        feed_all(&mut p, &[r#"{"type":"message_delta","delta":{"stop_reason":"refusal"}}"#]);
        assert_eq!(p.finish().stop, Stop::Refusal);
        let mut p = Parser::openai();
        let v = json!({"error": {"type": "overloaded_error", "message": "Overloaded"}});
        assert_eq!(p.feed(&v, &mut |_: &str| {}).unwrap_err().kind, ErrKind::RateLimit);
    }

    #[test]
    fn anthropic_ids_are_made_valid() {
        assert_eq!(anthropic_id("functions.Write:0"), "functions_Write_0");
        assert_eq!(anthropic_id("call_abc-1"), "call_abc-1");
        assert_eq!(anthropic_id(""), "toolu_none");
    }

    #[test]
    fn anthropic_messages_group_tool_results() {
        let msgs = vec![
            Msg::User { text: "fix it".into() },
            Msg::Assistant { text: "".into(), calls: vec![
                Call { id: "a".into(), name: "Read".into(), args: json!({"file_path": "x"}) },
                Call { id: "b".into(), name: "Read".into(), args: json!({"file_path": "y"}) },
            ], thinking: vec![] },
            Msg::Tool { id: "a".into(), name: "Read".into(), content: "1".into(), is_error: false },
            Msg::Tool { id: "b".into(), name: "Read".into(), content: "2".into(), is_error: false },
            Msg::User { text: "and also".into() },
        ];
        let out = anthropic_messages(&msgs, false);
        assert_eq!(out.len(), 3);
        assert_eq!(out[2]["role"], "user");
        assert_eq!(out[2]["content"].as_array().unwrap().len(), 3);
        let oa = openai_messages("sys", &msgs);
        assert_eq!(oa[2]["tool_calls"].as_array().unwrap().len(), 2);
        assert_eq!(oa[2]["content"], Value::Null);
        assert_eq!(oa[3]["role"], "tool");
    }
}
