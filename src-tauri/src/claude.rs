//! Driving the Claude Code CLI in print mode and turning its stream-json output into events.

use serde_json::Value;
use std::{path::PathBuf, process::Stdio, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaudeModel {
    pub value: String,
    pub resolved_model: Option<String>,
    #[serde(default)]
    pub supported_effort_levels: Vec<String>,
}

fn model_response(line: &str) -> anyhow::Result<Option<Vec<ClaudeModel>>> {
    let Ok(event) = serde_json::from_str::<Value>(line) else { return Ok(None) };
    let response = &event["response"];
    if event["type"] != "control_response" || response["request_id"] != "routee-models" {
        return Ok(None);
    }
    anyhow::ensure!(response["subtype"] == "success", "Claude initialization failed");
    let mut models: Vec<ClaudeModel> = serde_json::from_value(response["response"]["models"].clone())?;
    anyhow::ensure!(!models.is_empty() && models.iter().all(|m| !m.value.trim().is_empty()), "invalid Claude model list");
    // Omit the picker shortcut when it resolves to another entry in the same list.
    let redundant_default = models.iter().find(|m| m.value == "default")
        .and_then(|m| m.resolved_model.as_deref())
        .is_some_and(|id| models.iter().any(|m| m.value != "default" && m.resolved_model.as_deref() == Some(id)));
    if redundant_default {
        models.retain(|m| m.value != "default");
    }
    Ok(Some(models))
}

#[cfg(test)]
#[test]
fn picker_response_keeps_selectors_and_skips_redundant_default() {
    let response = r#"{"type":"control_response","response":{"subtype":"success","request_id":"routee-models","response":{"models":[
        {"value":"default","resolvedModel":"claude-opus-next"},
        {"value":"opus","resolvedModel":"claude-opus-next"},
        {"value":"claude-new[1m]","supportedEffortLevels":["low","high"]}
    ]}}}"#;
    let models = model_response(response).unwrap().unwrap();
    assert_eq!(models.iter().map(|m| m.value.as_str()).collect::<Vec<_>>(), ["opus", "claude-new[1m]"]);
    assert_eq!(models[1].supported_effort_levels, ["low", "high"]);
    assert!(model_response(r#"{"type":"system","subtype":"init"}"#).unwrap().is_none());
    assert!(model_response(&response.replace("claude-new[1m]", "")).is_err());
}

/// Ask the CLI for picker metadata through the Agent SDK handshake, without sending a user prompt.
pub async fn list_models(bin: &PathBuf, config_dir: Option<&str>) -> anyhow::Result<Vec<ClaudeModel>> {
    let cwd = std::env::temp_dir().join(format!("routee-models-{}", uuid::Uuid::new_v4()));
    tokio::fs::create_dir(&cwd).await?;
    let result = tokio::time::timeout(Duration::from_secs(20), async {
        let mut cmd = crate::proc_util::command(bin);
        cmd.current_dir(&cwd)
            .args(["-p", "--input-format", "stream-json", "--output-format", "stream-json",
                "--verbose", "--no-session-persistence", "--safe-mode", "--strict-mcp-config",
                "--setting-sources", "user", "--tools", ""])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        if let Some(dir) = config_dir {
            cmd.env("CLAUDE_CONFIG_DIR", dir);
        }
        let mut child = crate::proc_util::spawn(&mut cmd)?;
        let result = async {
            let mut stdin = child.stdin.take().unwrap();
            stdin.write_all(b"{\"type\":\"control_request\",\"request_id\":\"routee-models\",\"request\":{\"subtype\":\"initialize\"}}\n").await?;
            let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
            while let Some(line) = lines.next_line().await? {
                if let Some(models) = model_response(&line)? {
                    return Ok(models);
                }
            }
            anyhow::bail!("Claude closed before listing its models")
        }.await;
        let _ = child.kill().await;
        result
    }).await;
    let _ = tokio::fs::remove_dir(&cwd).await;
    result?
}

/// Permission modes as routee names them, mapped to Claude Code's `--permission-mode`.
pub fn permission_mode_flag(mode: &str) -> &'static str {
    match mode {
        "manual" => "default",
        "accept-edits" => "acceptEdits",
        "plan" => "plan",
        // Claude Code's classifier mode. Never bypassPermissions.
        "auto" => "auto",
        _ => "default",
    }
}

/// Whether Claude Code's own `AskUserQuestion` can reach the user in this mode. It asks through
/// the permission prompt tool, which only manual and accept-edits get (plan needs no approvals,
/// auto has its classifier). In the other modes the built-in is swapped for routee's MCP
/// `ask_user_question`, which opens the same popup.
pub fn asks_through_prompt_tool(mode: &str) -> bool {
    matches!(mode, "manual" | "accept-edits")
}

/// Flags for a folder the user hasn't trusted (checked against Claude Code 2.1.335):
/// - `--restricted`: removes Bash, PowerShell, the other code-running tools and WebFetch, ignores
///   the user, project and local settings files, and keeps the file tools inside the folder.
/// - `--safe-mode`: no CLAUDE.md, skills, plugins, hooks or MCP servers from anywhere.
/// - `--strict-mcp-config`: only the MCP servers routee passes with `--mcp-config`.
pub const UNTRUSTED_FLAGS: &[&str] = &["--restricted", "--safe-mode", "--strict-mcp-config"];

/// Flags for a side chat, on top of plan mode: the user's own allow rules and MCP servers could
/// still run something there, so only the reading tools and routee's own MCP server are loaded.
pub const SIDE_CHAT_FLAGS: &[&str] = &["--tools", "Read,Grep,Glob", "--strict-mcp-config"];

/// What a chat's turn adds to [`build_args`]: its spend cap, and a side chat's flags.
pub fn extra_args(max_usd: f64, side_chat: bool) -> Vec<String> {
    let mut args = Vec::new();
    if max_usd > 0.0 {
        args.push("--max-budget-usd".into());
        args.push(format!("{max_usd:.2}"));
    }
    if side_chat {
        args.extend(SIDE_CHAT_FLAGS.iter().map(|f| f.to_string()));
    }
    args
}

/// routee's question tool as Claude Code names it.
pub const MCP_QUESTION_TOOL: &str = "mcp__routee__ask_user_question";

pub struct RunSpec {
    pub model: String,
    pub effort: String,
    pub mode: String,
    /// Session id or absolute `.jsonl` path to resume.
    pub resume: Option<String>,
    pub mcp_config_file: Option<String>,
    pub permission_tool: Option<String>,
    pub plugin_dirs: Vec<String>,
    pub append_system_prompt_file: Option<String>,
    /// `--thinking-display summarized`: stream thinking summaries instead of leaving them out.
    /// Passed on every turn so thinking can be shown when the user turns it on mid-session (the UI
    /// hides it otherwise). The flag is hidden in Claude Code 2.1; a CLI that rejects it is
    /// remembered and runs without it.
    pub thinking_display: bool,
}

pub fn build_args(spec: &RunSpec) -> Vec<String> {
    let mut a: Vec<String> = vec![
        "-p".into(),
        "--output-format".into(),
        "stream-json".into(),
        "--verbose".into(),
        "--include-partial-messages".into(),
        "--model".into(),
        spec.model.clone(),
        "--effort".into(),
        spec.effort.clone(),
        "--permission-mode".into(),
        permission_mode_flag(&spec.mode).into(),
    ];
    if let Some(r) = &spec.resume {
        a.push("--resume".into());
        a.push(r.clone());
    }
    if let Some(f) = &spec.mcp_config_file {
        a.push("--mcp-config".into());
        a.push(f.clone());
    }
    // Plan mode never needs approvals; auto has its own classifier.
    if asks_through_prompt_tool(&spec.mode) {
        if let Some(t) = &spec.permission_tool {
            a.push("--permission-prompt-tool".into());
            a.push(t.clone());
        }
    } else if spec.mcp_config_file.is_some() {
        // Without the prompt tool the built-in question tool would only be denied; routee's
        // own, on the MCP server, is allowed without asking.
        a.extend(["--disallowedTools".into(), "AskUserQuestion".into(), "--allowedTools".into(), MCP_QUESTION_TOOL.into()]);
    }
    for d in &spec.plugin_dirs {
        a.push("--plugin-dir".into());
        a.push(d.clone());
    }
    if let Some(f) = &spec.append_system_prompt_file {
        a.push("--append-system-prompt-file".into());
        a.push(f.clone());
    }
    if spec.thinking_display {
        a.push("--thinking-display".into());
        a.push("summarized".into());
    }
    a
}

/// One user message for `--input-format stream-json`: the text, then each image as a base64
/// block (`(media type, bytes)`). Used only for turns with images; others send plain text.
pub fn user_message_line(text: &str, images: &[(&str, Vec<u8>)]) -> String {
    let mut content = vec![serde_json::json!({ "type": "text", "text": text })];
    for (media, bytes) in images {
        content.push(serde_json::json!({ "type": "image", "source": { "type": "base64", "media_type": media, "data": base64(bytes) } }));
    }
    let line = serde_json::json!({ "type": "user", "message": { "role": "user", "content": content } });
    format!("{line}
")
}

/// Standard base64 with padding.
pub fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A normalized event from one line of Claude's stream-json output.
#[derive(Debug, Clone, PartialEq)]
pub enum Ev {
    /// `commands`: the slash commands (built-ins, skills, plugins) this Claude Code offers.
    Init { session_id: String, model: Option<String>, commands: Vec<String> },
    TextDelta(String),
    /// Part of a thinking summary, as it streams. Empty unless `--thinking-display` asked for it.
    ThinkingDelta(String),
    /// A finished thinking summary.
    Thinking(String),
    AssistantText { text: String, subagent: bool },
    ToolUse { id: String, name: String, input: Value, subagent: bool },
    ToolResult { tool_use_id: String, content: String, is_error: bool },
    Retry { attempt: u64, error: String, delay_ms: u64 },
    PermissionDenied(String),
    /// The model's safety filter stopped the reply.
    Refusal,
    /// Tokens in context for the latest model call.
    Context(u64),
    Result {
        is_error: bool,
        text: String,
        session_id: Option<String>,
        cost_usd: f64,
        input_tokens: u64,
        output_tokens: u64,
    },
    Other,
}

fn content_to_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .filter_map(|i| i.get("text").and_then(|t| t.as_str()).map(String::from))
            .collect::<Vec<_>>()
            .join("\n"),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Parses one stream-json line. Unknown shapes become `Ev::Other`; parsing never fails hard
/// because the format is not a stable contract.
pub fn parse_line(line: &str) -> Vec<Ev> {
    let Ok(v) = serde_json::from_str::<Value>(line) else { return vec![] };
    let ty = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
    let subtype = v.get("subtype").and_then(|t| t.as_str()).unwrap_or("");
    let subagent = v.get("parent_tool_use_id").map(|p| !p.is_null()).unwrap_or(false);
    match (ty, subtype) {
        ("system", "init") => vec![Ev::Init {
            session_id: v.get("session_id").and_then(|s| s.as_str()).unwrap_or_default().to_string(),
            model: v.get("model").and_then(|s| s.as_str()).map(String::from),
            commands: v
                .get("slash_commands")
                .and_then(|c| c.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str()).filter(|x| !x.starts_with("__")).map(String::from).collect())
                .unwrap_or_default(),
        }],
        ("system", "api_retry") => vec![Ev::Retry {
            attempt: v.get("attempt").and_then(|x| x.as_u64()).unwrap_or(0),
            error: v.get("error").and_then(|x| x.as_str()).unwrap_or("unknown").to_string(),
            delay_ms: v.get("retry_delay_ms").and_then(|x| x.as_u64()).unwrap_or(0),
        }],
        ("system", "permission_denied") => vec![Ev::PermissionDenied(v.to_string())],
        ("stream_event", _) => {
            if subagent {
                return vec![];
            }
            let delta = v.pointer("/event/delta");
            match delta.and_then(|d| d.get("type")).and_then(|t| t.as_str()) {
                Some("text_delta") => vec![Ev::TextDelta(
                    delta.and_then(|d| d.get("text")).and_then(|t| t.as_str()).unwrap_or("").to_string(),
                )],
                Some("thinking_delta") => match delta.and_then(|d| d.get("thinking")).and_then(|t| t.as_str()) {
                    Some(t) if !t.is_empty() => vec![Ev::ThinkingDelta(t.to_string())],
                    _ => vec![],
                },
                _ => vec![],
            }
        }
        ("assistant", _) => {
            let mut out = vec![];
            if v.pointer("/message/stop_reason").and_then(|s| s.as_str()) == Some("refusal") {
                out.push(Ev::Refusal);
            }
            if !subagent {
                if let Some(u) = v.pointer("/message/usage") {
                    let n = |k: &str| u.get(k).and_then(|x| x.as_u64()).unwrap_or(0);
                    let total = n("input_tokens") + n("cache_read_input_tokens") + n("cache_creation_input_tokens");
                    if total > 0 {
                        out.push(Ev::Context(total));
                    }
                }
            }
            if let Some(blocks) = v.pointer("/message/content").and_then(|c| c.as_array()) {
                for b in blocks {
                    match b.get("type").and_then(|t| t.as_str()) {
                        Some("thinking") if !subagent => {
                            let t = b.get("thinking").and_then(|t| t.as_str()).unwrap_or("");
                            if !t.trim().is_empty() {
                                out.push(Ev::Thinking(t.to_string()));
                            }
                        }
                        Some("text") => out.push(Ev::AssistantText {
                            text: b.get("text").and_then(|t| t.as_str()).unwrap_or("").to_string(),
                            subagent,
                        }),
                        Some("tool_use") => out.push(Ev::ToolUse {
                            id: b.get("id").and_then(|t| t.as_str()).unwrap_or("").to_string(),
                            name: b.get("name").and_then(|t| t.as_str()).unwrap_or("").to_string(),
                            input: b.get("input").cloned().unwrap_or(Value::Null),
                            subagent,
                        }),
                        _ => {}
                    }
                }
            }
            out
        }
        ("user", _) => {
            let mut out = vec![];
            if let Some(blocks) = v.pointer("/message/content").and_then(|c| c.as_array()) {
                for b in blocks {
                    if b.get("type").and_then(|t| t.as_str()) == Some("tool_result") {
                        out.push(Ev::ToolResult {
                            tool_use_id: b.get("tool_use_id").and_then(|t| t.as_str()).unwrap_or("").to_string(),
                            content: content_to_string(b.get("content").unwrap_or(&Value::Null)),
                            is_error: b.get("is_error").and_then(|x| x.as_bool()).unwrap_or(false),
                        });
                    }
                }
            }
            out
        }
        ("result", _) => {
            let usage = v.get("usage");
            let tok = |k: &str| usage.and_then(|u| u.get(k)).and_then(|x| x.as_u64()).unwrap_or(0);
            let is_error = v.get("is_error").and_then(|x| x.as_bool()).unwrap_or(false)
                || (subtype.starts_with("error") && subtype != "");
            vec![Ev::Result {
                is_error,
                text: v
                    .get("result")
                    .map(content_to_string)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| subtype.to_string()),
                session_id: v.get("session_id").and_then(|s| s.as_str()).map(String::from),
                cost_usd: v.get("total_cost_usd").and_then(|x| x.as_f64()).unwrap_or(0.0),
                input_tokens: tok("input_tokens") + tok("cache_creation_input_tokens") + tok("cache_read_input_tokens"),
                output_tokens: tok("output_tokens"),
            }]
        }
        _ => vec![Ev::Other],
    }
}

/// Reads TodoWrite's `todos` input into routee tasks.
pub fn todos_from_input(input: &Value) -> Option<Vec<crate::store::Task>> {
    let todos = input.get("todos")?.as_array()?;
    Some(
        todos
            .iter()
            .filter_map(|t| {
                Some(crate::store::Task {
                    content: t.get("content")?.as_str()?.to_string(),
                    status: t.get("status").and_then(|s| s.as_str()).unwrap_or("pending").to_string(),
                })
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args_include_model_effort_and_mode() {
        let a = build_args(&RunSpec {
            model: "sonnet".into(),
            effort: "high".into(),
            mode: "accept-edits".into(),
            resume: Some("abc".into()),
            mcp_config_file: Some("m.json".into()),
            permission_tool: Some("mcp__routee__approve".into()),
            plugin_dirs: vec![],
            append_system_prompt_file: None,
            thinking_display: false,
        });
        let s = a.join(" ");
        assert!(s.contains("--model sonnet"));
        assert!(s.contains("--effort high"));
        assert!(s.contains("--permission-mode acceptEdits"));
        assert!(s.contains("--resume abc"));
        assert!(s.contains("--permission-prompt-tool mcp__routee__approve"));
    }

    #[test]
    fn a_side_chat_gets_only_reading_tools_and_routees_own_server() {
        assert_eq!(extra_args(0.0, true), ["--tools", "Read,Grep,Glob", "--strict-mcp-config"]);
        assert_eq!(extra_args(1.5, true)[..2], ["--max-budget-usd", "1.50"]);
        assert!(extra_args(0.0, false).is_empty(), "an ordinary chat keeps its tools");
    }

    #[test]
    fn auto_mode_is_never_bypass() {
        assert_eq!(permission_mode_flag("auto"), "auto");
        let a = build_args(&RunSpec {
            model: "opus".into(),
            effort: "max".into(),
            mode: "auto".into(),
            resume: None,
            mcp_config_file: None,
            permission_tool: Some("x".into()),
            plugin_dirs: vec![],
            append_system_prompt_file: None,
            thinking_display: false,
        });
        assert!(!a.iter().any(|x| x.contains("bypass") || x == "--permission-prompt-tool"));
    }

    fn spec(mode: &str) -> RunSpec {
        RunSpec {
            model: "opus".into(),
            effort: "high".into(),
            mode: mode.into(),
            resume: None,
            mcp_config_file: Some("m.json".into()),
            permission_tool: Some("mcp__routee__approve".into()),
            plugin_dirs: vec![],
            append_system_prompt_file: None,
            thinking_display: false,
        }
    }

    #[test]
    fn questions_reach_the_user_in_every_mode_through_one_tool() {
        // Manual and accept-edits: the built-in asks through the approval prompt.
        for mode in ["manual", "accept-edits"] {
            let s = build_args(&spec(mode)).join(" ");
            assert!(s.contains("--permission-prompt-tool"), "{mode}");
            assert!(!s.contains("AskUserQuestion"), "{mode}");
        }
        // Plan and auto have no prompt: the built-in goes, and routee's own is allowed.
        for mode in ["plan", "auto"] {
            let s = build_args(&spec(mode)).join(" ");
            assert!(s.contains("--disallowedTools AskUserQuestion --allowedTools mcp__routee__ask_user_question"), "{mode}: {s}");
            assert!(!s.contains("--permission-prompt-tool"), "{mode}");
        }
        // Without routee's MCP server there is nothing to swap in.
        let mut bare = spec("plan");
        bare.mcp_config_file = None;
        assert!(!build_args(&bare).join(" ").contains("AskUserQuestion"));
    }

    /// One real turn; also returns the thinking that streamed (deltas) and the finished blocks.
    #[allow(clippy::too_many_arguments)]
    async fn real_turn(
        bin: &std::path::PathBuf,
        dir: &std::path::Path,
        sys: &str,
        resume: Option<String>,
        prompt: &str,
        thinking: bool,
        model: &str,
        effort: &str,
    ) -> ((Value, String), String, String) {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let spec = RunSpec {
            model: model.into(),
            effort: effort.into(),
            mode: "plan".into(),
            resume,
            mcp_config_file: None,
            permission_tool: None,
            plugin_dirs: vec![],
            append_system_prompt_file: Some(sys.into()),
            thinking_display: thinking,
        };
        let mut cmd = crate::proc_util::command(bin);
        cmd.args(build_args(&spec)).args(UNTRUSTED_FLAGS).current_dir(dir);
        cmd.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        let mut child = cmd.spawn().expect("claude starts");
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(prompt.as_bytes()).await.unwrap();
        drop(stdin);
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let (mut init, mut reply, mut streamed, mut blocks) = (None, String::new(), String::new(), String::new());
        while let Ok(Some(l)) = lines.next_line().await {
            let v: Value = serde_json::from_str(&l).unwrap_or(Value::Null);
            if v["type"] == "system" && v["subtype"] == "init" {
                init = Some(v.clone());
            }
            if v["type"] == "result" {
                reply = v["result"].as_str().unwrap_or_default().to_string();
            }
            for ev in parse_line(&l) {
                match ev {
                    Ev::ThinkingDelta(t) => streamed.push_str(&t),
                    Ev::Thinking(t) => blocks.push_str(&t),
                    _ => {}
                }
            }
        }
        let out = child.wait_with_output().await.unwrap();
        let init = init.unwrap_or_else(|| panic!("no init event; stderr: {}", String::from_utf8_lossy(&out.stderr)));
        ((init, reply), streamed, blocks)
    }

    /// Thinking shown, hidden, then shown again on one resumed conversation: each turn resumes,
    /// and summaries arrive only when asked for. Three model calls: `cargo test -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn real_thinking_toggles_across_resume() {
        let bin = crate::proc_util::resolve_program("claude").expect("claude on PATH");
        let dir = std::env::temp_dir().join(format!("routee-think-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sys = dir.join("system.md");
        std::fs::write(&sys, "Answer briefly.").unwrap();
        let sys = sys.to_string_lossy().into_owned();
        let hard = "How many times does the digit 7 appear when writing all integers from 1 to 777? Think carefully, then answer with the number only.";
        let ((i1, r1), s1, b1) = real_turn(&bin, &dir, &sys, None, hard, false, "sonnet", "max").await;
        let sid = i1["session_id"].as_str().map(String::from);
        let ((_, r2), s2, b2) = real_turn(&bin, &dir, &sys, sid.clone(), "And how many times does the digit 3 appear from 1 to 333? Think carefully, then answer with the number only.", true, "sonnet", "max").await;
        let ((_, r3), s3, b3) = real_turn(&bin, &dir, &sys, sid, "What was the first number you gave me in this conversation? Answer with the number only.", false, "sonnet", "max").await;
        let _ = std::fs::remove_dir_all(&dir);
        eprintln!("1 off: {r1} · thinking {}/{}\n2 on: {r2} · thinking {}/{}: {}\n3 off: {r3} · thinking {}/{}", s1.len(), b1.len(), s2.len(), b2.len(), &s2.chars().take(200).collect::<String>(), s3.len(), b3.len());
        assert!(s1.is_empty() && b1.is_empty(), "thinking leaked while off");
        assert!(!s2.is_empty() && !b2.is_empty(), "no thinking while on");
        assert!(s3.is_empty() && b3.is_empty(), "thinking leaked after turning off");
        assert!(r3.contains(r1.trim().trim_end_matches('.')), "resume lost turn 1: {r1} / {r3}");
    }

    #[test]
    fn thinking_streams_and_lands_only_when_present() {
        let ev = parse_line(r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"hmm"}},"parent_tool_use_id":null}"#);
        assert_eq!(ev, vec![Ev::ThinkingDelta("hmm".into())]);
        // Without --thinking-display the deltas are empty: nothing to show.
        assert!(parse_line(r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":""}},"parent_tool_use_id":null}"#).is_empty());
        let ev = parse_line(r#"{"type":"assistant","message":{"content":[{"type":"thinking","thinking":"plan","signature":"s"},{"type":"thinking","thinking":"","signature":"s"}]},"parent_tool_use_id":null}"#);
        assert_eq!(ev, vec![Ev::Thinking("plan".into())]);
        // A subagent's thinking stays out of the main transcript.
        assert!(parse_line(r#"{"type":"assistant","message":{"content":[{"type":"thinking","thinking":"x"}]},"parent_tool_use_id":"t1"}"#).is_empty());
    }

    #[test]
    fn thinking_display_flag_only_when_asked() {
        let spec = |on| RunSpec {
            model: "sonnet".into(),
            effort: "high".into(),
            mode: "plan".into(),
            resume: None,
            mcp_config_file: None,
            permission_tool: None,
            plugin_dirs: vec![],
            append_system_prompt_file: None,
            thinking_display: on,
        };
        assert!(build_args(&spec(true)).join(" ").contains("--thinking-display summarized"));
        assert!(!build_args(&spec(false)).iter().any(|a| a == "--thinking-display"));
    }

    #[test]
    fn base64_matches_the_standard_alphabet_and_padding() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xff, 0xfe]), "//4=");
        let line = user_message_line("look", &[("image/png", vec![1, 2, 3])]);
        let v: Value = serde_json::from_str(line.trim()).unwrap();
        assert_eq!(v["message"]["content"][1]["source"]["data"], "AQID");
        assert_eq!(v["message"]["content"][0]["text"], "look");
    }

    #[test]
    fn parses_init_and_text_delta() {
        let ev = parse_line(r#"{"type":"system","subtype":"init","session_id":"s1","model":"claude-sonnet-5-5"}"#);
        assert_eq!(ev, vec![Ev::Init { session_id: "s1".into(), model: Some("claude-sonnet-5-5".into()), commands: vec![] }]);
        let ev = parse_line(r#"{"type":"system","subtype":"init","session_id":"s1","slash_commands":["compact","__hidden","simplify"]}"#);
        assert_eq!(ev, vec![Ev::Init { session_id: "s1".into(), model: None, commands: vec!["compact".into(), "simplify".into()] }]);
        let ev = parse_line(
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"hi"}},"parent_tool_use_id":null}"#,
        );
        assert_eq!(ev, vec![Ev::TextDelta("hi".into())]);
    }

    #[test]
    fn parses_tool_use_and_result() {
        let ev = parse_line(
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"ok"},{"type":"tool_use","id":"t1","name":"Read","input":{"file_path":"a.rs"}}]},"parent_tool_use_id":null}"#,
        );
        assert_eq!(ev.len(), 2);
        assert!(matches!(&ev[1], Ev::ToolUse { name, .. } if name == "Read"));
        let ev = parse_line(
            r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":[{"type":"text","text":"fn main"}],"is_error":false}]}}"#,
        );
        assert_eq!(ev, vec![Ev::ToolResult { tool_use_id: "t1".into(), content: "fn main".into(), is_error: false }]);
    }

    #[test]
    fn parses_retry_and_result() {
        let ev = parse_line(
            r#"{"type":"system","subtype":"api_retry","attempt":2,"max_retries":10,"retry_delay_ms":4000,"error_status":429,"error":"rate_limit"}"#,
        );
        assert_eq!(ev, vec![Ev::Retry { attempt: 2, error: "rate_limit".into(), delay_ms: 4000 }]);
        let ev = parse_line(
            r#"{"type":"result","subtype":"success","is_error":true,"result":"Claude AI usage limit reached|1767225600","session_id":"s1","total_cost_usd":0.1,"usage":{"input_tokens":10,"output_tokens":5}}"#,
        );
        match &ev[0] {
            Ev::Result { is_error, text, input_tokens, .. } => {
                assert!(is_error);
                assert!(text.contains("usage limit"));
                assert_eq!(*input_tokens, 10);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn parses_refusal_and_context() {
        let ev = parse_line(
            r#"{"type":"assistant","message":{"stop_reason":"refusal","usage":{"input_tokens":5,"cache_read_input_tokens":100},"content":[]},"parent_tool_use_id":null}"#,
        );
        assert_eq!(ev, vec![Ev::Refusal, Ev::Context(105)]);
    }

    #[test]
    fn garbage_lines_are_ignored() {
        assert!(parse_line("not json").is_empty());
    }

    #[test]
    fn todo_write_becomes_tasks() {
        let input = serde_json::json!({"todos":[{"content":"write tests","status":"in_progress","activeForm":"Writing tests"}]});
        let t = todos_from_input(&input).unwrap();
        assert_eq!(t[0].status, "in_progress");
    }
}
