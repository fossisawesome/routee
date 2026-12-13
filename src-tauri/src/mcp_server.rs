//! routee's own MCP server. Claude Code launches `routee.exe mcp-serve` over stdio; each tool
//! call is forwarded over a local TCP bridge to the running app, which shows approval prompts
//! and runs the other agents' subagents. Tools:
//! - `approve`: used with `--permission-prompt-tool` so manual mode can ask the user.
//! - `design_*`: read and edit the project's routee design canvas (see `design.rs`).
//! - `memory_*`: read and edit the notes kept between sessions (see `memory.rs`).
//! - `ask_user_question`: multiple-choice questions for the user (see `questions.rs`). Codex gets
//!   it alongside `claude_task`; Claude Code gets it in modes where its own `AskUserQuestion` can't ask.
//! - `codex_task` and `claude_task`: delegate self-contained work to the other CLI.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};

pub const SERVER_NAME: &str = "routee";
pub const APPROVE_TOOL: &str = "mcp__routee__approve";
/// "1" lists `ask_user_question` among the tools.
pub const ENV_QUESTIONS: &str = "ROUTEE_MCP_QUESTIONS";
/// When set, only these tools (comma-separated) are listed or run.
pub const ENV_ONLY: &str = "ROUTEE_MCP_ONLY";
pub const ENV_CODEX_TASK: &str = "ROUTEE_MCP_CODEX_TASK";
pub const ENV_ESCALATE: &str = "ROUTEE_MCP_ESCALATE";
pub const CODEX_TASK: &str = "codex_task";
pub const CLAUDE_TASK: &str = "claude_task";
pub const ESCALATE_TOOL: &str = "escalate_to_stronger_model";
pub const PEER_TIMEOUT_SECS: u64 = 120;

/// Whether this server offers `name`, given its environment.
fn offered(name: &str, only: Option<&str>, questions: bool, codex_task: bool, escalate: bool) -> bool {
    match only {
        Some(list) => list.split(',').any(|t| t.trim() == name),
        None => match name {
            routee_phone_core::question::TOOL => questions,
            CODEX_TASK => codex_task,
            CLAUDE_TASK => false,
            ESCALATE_TOOL => escalate,
            _ => true,
        },
    }
}

fn offered_here(name: &str) -> bool {
    let only = std::env::var(ENV_ONLY).ok();
    offered(name, only.as_deref(), std::env::var(ENV_QUESTIONS).is_ok_and(|v| v == "1"),
        std::env::var(ENV_CODEX_TASK).is_ok_and(|v| v == "1"),
        std::env::var(ENV_ESCALATE).is_ok_and(|v| v == "1"))
}

fn peer_task_tool(name: &str, provider: &str) -> Value {
    json!({
        "name": name,
        "description": format!("When the user requests delegation, send a self-contained task to {provider} and get its answer. Include any relevant code and context in the prompt. The subagent starts outside the project without this conversation and returns text for you to review and apply."),
        "inputSchema": {
            "type": "object",
            "properties": {
                "prompt": {"type": "string", "description": "Task and all context needed to answer it."},
                "model": {"type": "string", "description": format!("Optional enabled {provider} model ID from routee's catalog.")}
            },
            "required": ["prompt"]
        }
    })
}

/// The design tools, for routee's own agent loop (which calls them directly, not over MCP).
pub fn design_tool_defs() -> Vec<crate::llm::ToolDef> {
    tool_defs_with_prefix("design_")
}

/// The memory tools, for routee's own agent loop.
pub fn memory_tool_defs() -> Vec<crate::llm::ToolDef> {
    tool_defs_with_prefix(crate::memory::TOOL_PREFIX)
}

/// The question tool, for routee's own agent loop.
pub fn question_tool_defs() -> Vec<crate::llm::ToolDef> {
    tool_defs_with_prefix(routee_phone_core::question::TOOL)
}

/// The mid-turn escalation tool for routee's own agent loop.
pub fn escalation_tool_defs() -> Vec<crate::llm::ToolDef> {
    tool_defs_with_prefix(ESCALATE_TOOL)
}

fn tool_defs_with_prefix(prefix: &str) -> Vec<crate::llm::ToolDef> {
    tools()
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["name"].as_str().is_some_and(|n| n.starts_with(prefix)))
        .map(|t| crate::llm::ToolDef {
            name: t["name"].as_str().unwrap_or_default().to_string(),
            description: t["description"].as_str().unwrap_or_default().to_string(),
            schema: t["inputSchema"].clone(),
        })
        .collect()
}

fn tools() -> Value {
    json!([
        peer_task_tool(CODEX_TASK, "Codex"),
        peer_task_tool(CLAUDE_TASK, "Claude"),
        {
            "name": ESCALATE_TOOL,
            "description": "If you are stuck or the task is beyond your capabilities, ask routee to hand the work to a stronger model. Include why and what has already been done. Routee will carry the session's work forward.",
            "inputSchema": {
                "type": "object",
                "properties": {"reason": {"type": "string", "description": "Why a stronger model is needed and what remains."}},
                "required": ["reason"]
            }
        },
        {
            "name": "approve",
            "description": "Ask the routee user whether a tool call may run. Used by the harness, not by the model.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tool_name": {"type": "string"},
                    "input": {"type": "object"},
                    "tool_use_id": {"type": "string"}
                },
                "required": ["tool_name", "input"]
            }
        },
        {
            "name": routee_phone_core::question::TOOL,
            "description": routee_phone_core::question::DESCRIPTION,
            "inputSchema": routee_phone_core::question::input_schema(),
            // It changes nothing, so clients needn't ask before calling it.
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": "memory_read",
            "description": "Read routee's memory: notes kept between sessions. scope \"global\" holds what applies across projects, \"project\" what applies to this folder. Both already load at session start; read again after another session may have changed them.",
            "inputSchema": {
                "type": "object",
                "properties": {"scope": {"type": "string", "enum": ["global", "project"]}},
                "required": ["scope"]
            }
        },
        {
            "name": "memory_edit",
            "description": "Change one note in memory: replace `old` (which must occur exactly once) with `new`; an empty `new` deletes it. To add a note, edit a nearby line to include it, or use memory_write.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scope": {"type": "string", "enum": ["global", "project"]},
                    "old": {"type": "string"},
                    "new": {"type": "string"}
                },
                "required": ["scope", "old", "new"]
            }
        },
        {
            "name": "memory_write",
            "description": "Replace the whole memory file (markdown, 8000 characters at most). Read it first so nothing is lost; keep it short and drop notes that are stale.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scope": {"type": "string", "enum": ["global", "project"]},
                    "content": {"type": "string"}
                },
                "required": ["scope", "content"]
            }
        },
        {
            "name": "design_overview",
            "description": "routee design canvas: list artboards (id, name, size, position), open user comments and the shared design tokens. Call this first when working on designs.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "design_read",
            "description": "Read one artboard's HTML by id, or the shared tokens.css with id \"tokens\".",
            "inputSchema": {
                "type": "object",
                "properties": {"id": {"type": "string"}},
                "required": ["id"]
            }
        },
        {
            "name": "design_write",
            "description": "Create an artboard, or replace one by passing its id. HTML is a full document or a body fragment; tokens.css is inlined automatically, so style with var(--accent) etc. Inline <style> only: no JavaScript, external fonts, images or network requests. Use real copy and accessible markup. Typical sizes: desktop 1440x900, tablet 820x1180, mobile 390x844, component 600x400.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": {"type": "string", "description": "Existing artboard to replace. Omit to create a new one."},
                    "name": {"type": "string"},
                    "width": {"type": "number"},
                    "height": {"type": "number"},
                    "html": {"type": "string"}
                },
                "required": ["name", "html"]
            }
        },
        {
            "name": "design_edit",
            "description": "Replace text in an artboard's HTML. `old` must occur exactly once; include surrounding markup to make it unique.",
            "inputSchema": {
                "type": "object",
                "properties": {"id": {"type": "string"}, "old": {"type": "string"}, "new": {"type": "string"}},
                "required": ["id", "old", "new"]
            }
        },
        {
            "name": "design_duplicate",
            "description": "Copy an artboard as a variant, placed below it on the canvas. Returns the new id; then change it with design_edit or design_write.",
            "inputSchema": {
                "type": "object",
                "properties": {"id": {"type": "string"}, "name": {"type": "string"}},
                "required": ["id"]
            }
        },
        {
            "name": "design_tokens",
            "description": "Replace tokens.css, the shared CSS variables every artboard uses. Read it first with design_read id=tokens.",
            "inputSchema": {
                "type": "object",
                "properties": {"css": {"type": "string"}},
                "required": ["css"]
            }
        },
        {
            "name": "design_resolve_comment",
            "description": "Mark a user comment on the canvas as addressed, with a one-line reply saying what changed.",
            "inputSchema": {
                "type": "object",
                "properties": {"id": {"type": "string"}, "reply": {"type": "string"}, "resolved": {"type": "boolean"}},
                "required": ["id", "reply"]
            }
        }
    ])
}

/// Sends one request to the app and waits for its reply.
fn call_bridge(tool: &str, args: &Value) -> Result<String, String> {
    let port = std::env::var("ROUTEE_BRIDGE_PORT").map_err(|_| "ROUTEE_BRIDGE_PORT not set")?;
    let token = std::env::var("ROUTEE_BRIDGE_TOKEN").unwrap_or_default();
    let session = std::env::var("ROUTEE_SESSION").unwrap_or_default();
    let mut s = TcpStream::connect(("127.0.0.1", port.parse::<u16>().map_err(|e| e.to_string())?))
        .map_err(|e| format!("routee app not reachable: {e}"))?;
    let req = json!({"token": token, "session": session, "tool": tool, "args": args});
    s.write_all(format!("{req}\n").as_bytes()).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&line).map_err(|e| format!("bad bridge reply: {e}"))?;
    let text = v.get("text").and_then(|t| t.as_str()).unwrap_or("").to_string();
    if v.get("ok").and_then(|o| o.as_bool()).unwrap_or(false) { Ok(text) } else { Err(text) }
}

fn handle(msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let result = match method {
        "initialize" => {
            let pv = msg.pointer("/params/protocolVersion").and_then(|p| p.as_str()).unwrap_or("2025-06-18");
            json!({
                "protocolVersion": pv,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": SERVER_NAME, "version": env!("CARGO_PKG_VERSION")}
            })
        }
        "ping" => json!({}),
        "tools/list" => {
            let list: Vec<Value> = tools().as_array().into_iter().flatten().filter(|t| offered_here(t["name"].as_str().unwrap_or(""))).cloned().collect();
            json!({"tools": list})
        }
        "tools/call" => {
            let name = msg.pointer("/params/name").and_then(|n| n.as_str()).unwrap_or("");
            let args = msg.pointer("/params/arguments").cloned().unwrap_or(json!({}));
            if !offered_here(name) {
                return id.map(|id| json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": format!("unknown tool {name}")}], "isError": true}}));
            }
            match call_bridge(name, &args) {
                Ok(text) => json!({"content": [{"type": "text", "text": text}]}),
                // Nobody to ask is an answer the agent can act on, in the same shape as the rest.
                Err(text) if name == routee_phone_core::question::TOOL && text.starts_with("routee app not reachable") => {
                    let out = routee_phone_core::question::Outcome::Unavailable(text).to_json().to_string();
                    json!({"content": [{"type": "text", "text": out}]})
                }
                Err(text) => {
                    // A failed approval must still deny cleanly.
                    let text = if name == "approve" {
                        json!({"behavior": "deny", "message": format!("routee could not ask the user: {text}")}).to_string()
                    } else {
                        text
                    };
                    json!({"content": [{"type": "text", "text": text}], "isError": name != "approve"})
                }
            }
        }
        _ => {
            id.as_ref()?;
            return Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "method not found"}}));
        }
    };
    id.map(|id| json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

/// Runs the stdio server until stdin closes.
pub fn run_stdio() {
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(msg) = serde_json::from_str::<Value>(line.trim()) else { continue };
        let out = out.clone();
        // Approvals can wait on the user, so each call gets its own thread.
        std::thread::spawn(move || {
            if let Some(reply) = handle(&msg) {
                let mut o = out.lock().unwrap();
                let _ = writeln!(o, "{reply}");
                let _ = o.flush();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_echoes_protocol() {
        let r = handle(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}})).unwrap();
        assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(r["result"]["serverInfo"]["name"], "routee");
    }

    #[test]
    fn lists_harness_and_design_tools() {
        let r = handle(&json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).unwrap();
        let names: Vec<&str> = r["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"approve") && !names.contains(&"opencode_task"));
        assert_eq!(names.iter().filter(|n| n.starts_with("design_")).count(), 7);
        assert_eq!(names.iter().filter(|n| n.starts_with("memory_")).count(), 3);
        assert_eq!(memory_tool_defs().len(), 3);
    }

    #[test]
    fn the_question_tool_is_offered_only_where_asked_for() {
        let q = routee_phone_core::question::TOOL;
        // Claude in manual and accept-edits has its own; plan and auto get routee's.
        assert!(!offered(q, None, false, false, false));
        assert!(offered(q, None, true, false, false));
        assert!(offered("design_read", None, false, false, false));
        assert!(offered(q, Some("ask_user_question"), false, false, false));
        assert!(!offered("approve", Some("ask_user_question"), false, false, false));
        assert!(!offered("memory_write", Some("ask_user_question"), true, false, false));
        assert_eq!(question_tool_defs().len(), 1);
        assert_eq!(question_tool_defs()[0].schema["properties"]["questions"]["maxItems"], 4);
    }

    #[test]
    fn peer_tasks_are_offered_only_to_the_opposite_runner() {
        assert!(!offered(CODEX_TASK, None, false, false, false));
        assert!(offered(CODEX_TASK, None, false, true, false));
        assert!(!offered(CLAUDE_TASK, None, false, true, false));
        let only = Some("ask_user_question,claude_task");
        assert!(offered(CLAUDE_TASK, only, false, false, false));
        assert!(!offered(CODEX_TASK, only, false, true, false));
        for name in [CODEX_TASK, CLAUDE_TASK] {
            let tools = tools();
            let tool = tools.as_array().unwrap().iter().find(|tool| tool["name"] == name).unwrap();
            assert_eq!(tool["inputSchema"]["required"], json!(["prompt"]));
        }
    }

    #[test]
    fn escalation_tool_is_hidden_until_a_stronger_target_exists() {
        assert!(!offered(ESCALATE_TOOL, None, false, false, false));
        assert!(offered(ESCALATE_TOOL, None, false, false, true));
        assert!(!offered(ESCALATE_TOOL, Some("ask_user_question"), false, false, true));
    }

    #[test]
    fn notifications_get_no_reply() {
        assert!(handle(&json!({"jsonrpc":"2.0","method":"notifications/initialized"})).is_none());
    }

    #[test]
    fn approve_without_bridge_denies() {
        std::env::remove_var("ROUTEE_BRIDGE_PORT");
        let r = handle(&json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"approve","arguments":{"tool_name":"Bash","input":{}}}})).unwrap();
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("\"behavior\":\"deny\""));
    }
}
