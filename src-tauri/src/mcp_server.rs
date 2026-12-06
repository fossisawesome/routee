//! routee's own MCP server. Claude Code launches `routee.exe mcp-serve` over stdio; each tool
//! call is forwarded over a local TCP bridge to the running app, which shows approval prompts
//! and runs opencode subagents. Tools:
//! - `approve`: used with `--permission-prompt-tool` so manual mode can ask the user.
//! - `opencode_task`: hands a side task to a free opencode model.
//! - `design_*`: read and edit the project's routee design canvas (see `design.rs`).
//! - `memory_*`: read and edit the notes kept between sessions (see `memory.rs`).

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};

pub const SERVER_NAME: &str = "routee";
pub const APPROVE_TOOL: &str = "mcp__routee__approve";

/// The design tools, for routee's own agent loop (which calls them directly, not over MCP).
pub fn design_tool_defs() -> Vec<crate::llm::ToolDef> {
    tool_defs_with_prefix("design_")
}

/// The memory tools, for routee's own agent loop.
pub fn memory_tool_defs() -> Vec<crate::llm::ToolDef> {
    tool_defs_with_prefix(crate::memory::TOOL_PREFIX)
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
            "name": "opencode_task",
            "description": "Delegate a self-contained side task (doc comments, search, boilerplate, simple tests, summaries) to a free opencode model working in the same folder. It cannot see this conversation, so give it everything it needs. Returns its final answer.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "prompt": {"type": "string", "description": "Complete instructions for the subagent."},
                    "model": {"type": "string", "description": "Optional opencode model, provider/model."},
                    "effort": {"type": "string", "enum": ["low", "medium", "high", "xhigh", "max"]}
                },
                "required": ["prompt"]
            }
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
        "tools/list" => json!({"tools": tools()}),
        "tools/call" => {
            let name = msg.pointer("/params/name").and_then(|n| n.as_str()).unwrap_or("");
            let args = msg.pointer("/params/arguments").cloned().unwrap_or(json!({}));
            match call_bridge(name, &args) {
                Ok(text) => json!({"content": [{"type": "text", "text": text}]}),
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
        assert!(names.contains(&"approve") && names.contains(&"opencode_task"));
        assert_eq!(names.iter().filter(|n| n.starts_with("design_")).count(), 7);
        assert_eq!(names.iter().filter(|n| n.starts_with("memory_")).count(), 3);
        assert_eq!(memory_tool_defs().len(), 3);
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
