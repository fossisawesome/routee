//! User MCP servers: parse whatever the user pastes, write Claude's `--mcp-config`, and test servers.

use crate::config::McpServer;
use crate::proc_util;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

/// Splits a command line, honouring double and single quotes.
pub fn split_command(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut has = false;
    for c in s.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '"') | (None, '\'') => {
                quote = Some(c);
                has = true;
            }
            (None, c) if c.is_whitespace() => {
                if has || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            (None, c) => cur.push(c),
        }
    }
    if has || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// A short name guessed from a package, command or URL.
pub fn guess_name(parts: &[String], url: &str) -> String {
    if !url.is_empty() {
        let host = url.split("://").nth(1).unwrap_or(url).split(['/', ':']).next().unwrap_or("mcp");
        let parts: Vec<&str> = host.split('.').collect();
        let pick = if parts.len() >= 2 { parts[parts.len() - 2] } else { parts[0] };
        return if pick == "mcp" && parts.len() >= 3 { parts[parts.len() - 3] } else { pick }.to_string();
    }
    let pkg = parts
        .iter()
        .skip(1)
        .find(|p| !p.starts_with('-'))
        .or(parts.first())
        .cloned()
        .unwrap_or_else(|| "mcp".into());
    let last = pkg.rsplit('/').next().unwrap_or(&pkg);
    let last = last.split('@').next().unwrap_or(last);
    let name = last
        .trim_start_matches("server-")
        .trim_start_matches("mcp-server-")
        .trim_start_matches("mcp-")
        .trim_end_matches("-mcp-server")
        .trim_end_matches("-mcp")
        .trim_end_matches(".exe")
        .trim_end_matches(".js")
        .trim_end_matches(".py");
    if name.is_empty() { "mcp".into() } else { name.to_lowercase() }
}

fn from_json_entry(name: &str, v: &Value) -> Option<McpServer> {
    let o = v.as_object()?;
    let strmap = |k: &str| -> BTreeMap<String, String> {
        o.get(k)
            .and_then(|e| e.as_object())
            .map(|m| m.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_string())).collect())
            .unwrap_or_default()
    };
    let url = o.get("url").and_then(|u| u.as_str()).unwrap_or("").to_string();
    let ty = o.get("type").and_then(|t| t.as_str()).unwrap_or("");
    Some(McpServer {
        name: name.to_string(),
        transport: if !url.is_empty() || ty == "http" || ty == "sse" { "http".into() } else { "stdio".into() },
        command: o.get("command").and_then(|c| c.as_str()).unwrap_or("").to_string(),
        args: o
            .get("args")
            .and_then(|a| a.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default(),
        env: strmap("env"),
        url,
        headers: strmap("headers"),
        ..Default::default()
    })
}

/// Turns a pasted command, URL or JSON block into one or more servers.
pub fn parse_input(input: &str) -> Result<Vec<McpServer>, String> {
    let s = input.trim();
    if s.is_empty() {
        return Err("nothing to add".into());
    }
    if s.starts_with('{') {
        let v: Value = serde_json::from_str(s).map_err(|e| format!("JSON: {e}"))?;
        let root = v.get("mcpServers").unwrap_or(&v);
        let obj = root.as_object().ok_or("expected a JSON object")?;
        // A single bare entry: {"command": ..., "args": ...}
        if obj.contains_key("command") || obj.contains_key("url") {
            let mut m = from_json_entry("mcp", root).ok_or("bad entry")?;
            m.name = guess_name(&[m.command.clone()].into_iter().chain(m.args.clone()).collect::<Vec<_>>(), &m.url);
            return Ok(vec![m]);
        }
        let list: Vec<McpServer> = obj.iter().filter_map(|(k, v)| from_json_entry(k, v)).collect();
        return if list.is_empty() { Err("no servers in JSON".into()) } else { Ok(list) };
    }
    if s.starts_with("http://") || s.starts_with("https://") {
        let url = s.split_whitespace().next().unwrap_or(s).to_string();
        return Ok(vec![McpServer { name: guess_name(&[], &url), transport: "http".into(), url, ..Default::default() }]);
    }
    let mut parts = split_command(s);
    // Accept `claude mcp add <name> -- <cmd...>` pastes.
    if parts.len() > 3 && parts[0] == "claude" && parts[1] == "mcp" && parts[2] == "add" {
        if let Some(i) = parts.iter().position(|p| p == "--") {
            let name = parts[3].clone();
            let rest = parts[i + 1..].to_vec();
            return Ok(vec![McpServer {
                name,
                command: rest.first().cloned().unwrap_or_default(),
                args: rest.get(1..).map(|r| r.to_vec()).unwrap_or_default(),
                ..Default::default()
            }]);
        }
    }
    let name = guess_name(&parts, "");
    let command = parts.remove(0);
    Ok(vec![McpServer { name, command, args: parts, ..Default::default() }])
}

/// The JSON Claude Code takes via `--mcp-config`.
pub fn claude_config(servers: &[McpServer], extra: Option<(String, Value)>) -> Value {
    let mut m = Map::new();
    for s in servers.iter().filter(|s| s.enabled) {
        let entry = if s.transport == "http" {
            json!({"type": "http", "url": s.url, "headers": s.headers})
        } else {
            json!({"type": "stdio", "command": s.command, "args": s.args, "env": s.env})
        };
        m.insert(s.name.clone(), entry);
    }
    if let Some((k, v)) = extra {
        m.insert(k, v);
    }
    json!({ "mcpServers": m })
}

/// Reads the user-scope servers from `~/.claude.json`.
pub fn import_from_claude() -> Vec<McpServer> {
    let path = dirs::home_dir().unwrap_or_default().join(".claude.json");
    let Ok(text) = std::fs::read_to_string(path) else { return vec![] };
    let Ok(v) = serde_json::from_str::<Value>(&text) else { return vec![] };
    v.get("mcpServers")
        .and_then(|m| m.as_object())
        .map(|m| m.iter().filter_map(|(k, v)| from_json_entry(k, v)).collect())
        .unwrap_or_default()
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct TestResult {
    pub ok: bool,
    pub tools: Vec<String>,
    pub error: Option<String>,
}

/// Connects to a server, runs the MCP handshake and lists its tools.
pub async fn test(server: &McpServer) -> TestResult {
    let res = tokio::time::timeout(Duration::from_secs(30), async {
        if server.transport == "http" { test_http(server).await } else { test_stdio(server).await }
    })
    .await;
    match res {
        Ok(Ok(tools)) => TestResult { ok: true, tools, error: None },
        Ok(Err(e)) => TestResult { ok: false, tools: vec![], error: Some(e.to_string()) },
        Err(_) => TestResult { ok: false, tools: vec![], error: Some("timed out after 30s".into()) },
    }
}

fn init_msg() -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "protocolVersion":"2025-06-18","capabilities":{},
        "clientInfo":{"name":"routee","version":env!("CARGO_PKG_VERSION")}}})
}

fn tool_names(v: &Value) -> Vec<String> {
    v.pointer("/result/tools")
        .and_then(|t| t.as_array())
        .map(|a| a.iter().filter_map(|t| t.get("name")?.as_str().map(String::from)).collect())
        .unwrap_or_default()
}

async fn test_stdio(s: &McpServer) -> anyhow::Result<Vec<String>> {
    let bin = proc_util::resolve_program(&s.command)
        .ok_or_else(|| anyhow::anyhow!("command not found: {}", s.command))?;
    let mut cmd = proc_util::command(&bin);
    cmd.args(&s.args).envs(&s.env).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = proc_util::spawn(&mut cmd)?;
    let mut stdin = child.stdin.take().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap()).lines();
    let send = |v: Value| format!("{}\n", v);
    stdin.write_all(send(init_msg()).as_bytes()).await?;
    let mut tools = None;
    while let Some(line) = out.next_line().await? {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        match v.get("id").and_then(|i| i.as_i64()) {
            Some(1) => {
                if let Some(e) = v.get("error") {
                    anyhow::bail!("initialize failed: {e}");
                }
                stdin.write_all(send(json!({"jsonrpc":"2.0","method":"notifications/initialized"})).as_bytes()).await?;
                stdin.write_all(send(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).as_bytes()).await?;
            }
            Some(2) => {
                tools = Some(tool_names(&v));
                break;
            }
            _ => {}
        }
    }
    if let Some(pid) = child.id() {
        proc_util::kill_tree(pid).await;
    }
    tools.ok_or_else(|| anyhow::anyhow!("server closed before listing tools"))
}

/// Streamable HTTP replies are JSON or an SSE stream with `data:` lines.
fn parse_http_body(body: &str) -> Option<Value> {
    serde_json::from_str(body).ok().or_else(|| {
        body.lines()
            .filter_map(|l| l.strip_prefix("data:"))
            .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
            .find(|v| v.get("id").is_some())
    })
}

async fn test_http(s: &McpServer) -> anyhow::Result<Vec<String>> {
    let client = crate::net::client()?;
    let post = |body: Value, sid: Option<String>| {
        let mut r = client
            .post(&s.url)
            .header("Accept", "application/json, text/event-stream")
            .json(&body);
        for (k, v) in &s.headers {
            r = r.header(k, v);
        }
        if let Some(id) = sid {
            r = r.header("Mcp-Session-Id", id);
        }
        r.send()
    };
    let res = post(init_msg(), None).await?;
    if res.status().as_u16() == 401 {
        anyhow::bail!("server needs sign-in (401)");
    }
    let sid = res.headers().get("mcp-session-id").and_then(|h| h.to_str().ok()).map(String::from);
    let _ = parse_http_body(&res.error_for_status()?.text().await?).ok_or_else(|| anyhow::anyhow!("bad initialize reply"))?;
    let _ = post(json!({"jsonrpc":"2.0","method":"notifications/initialized"}), sid.clone()).await;
    let res = post(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}), sid).await?;
    let v = parse_http_body(&res.error_for_status()?.text().await?).ok_or_else(|| anyhow::anyhow!("bad tools/list reply"))?;
    Ok(tool_names(&v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_npx_command() {
        let s = parse_input("npx -y @modelcontextprotocol/server-github").unwrap();
        assert_eq!(s[0].name, "github");
        assert_eq!(s[0].command, "npx");
        assert_eq!(s[0].args, vec!["-y", "@modelcontextprotocol/server-github"]);
    }

    #[test]
    fn parses_url() {
        let s = parse_input("https://mcp.sentry.dev/mcp").unwrap();
        assert_eq!(s[0].transport, "http");
        assert_eq!(s[0].name, "sentry");
    }

    #[test]
    fn parses_mcp_servers_json() {
        let s = parse_input(r#"{"mcpServers":{"fs":{"command":"npx","args":["-y","x"],"env":{"A":"1"}},"remote":{"type":"http","url":"https://x.dev/mcp"}}}"#).unwrap();
        assert_eq!(s.len(), 2);
        let fs = s.iter().find(|m| m.name == "fs").unwrap();
        assert_eq!(fs.env.get("A").unwrap(), "1");
        assert_eq!(s.iter().find(|m| m.name == "remote").unwrap().transport, "http");
    }

    #[test]
    fn parses_claude_mcp_add_paste() {
        let s = parse_input("claude mcp add pg -- npx -y @x/postgres \"postgres://localhost/db\"").unwrap();
        assert_eq!(s[0].name, "pg");
        assert_eq!(s[0].args.last().unwrap(), "postgres://localhost/db");
    }

    #[test]
    fn quoted_args_split() {
        assert_eq!(split_command(r#"a "b c" 'd' """#), vec!["a", "b c", "d", ""]);
    }

    #[test]
    fn claude_config_skips_disabled() {
        let mut a = parse_input("npx a-mcp").unwrap().remove(0);
        a.enabled = false;
        let b = parse_input("npx b-mcp").unwrap().remove(0);
        let v = claude_config(&[a, b], None);
        let m = v["mcpServers"].as_object().unwrap();
        assert_eq!(m.len(), 1);
        assert!(m.contains_key("b"));
    }

    #[test]
    fn sse_body_parses() {
        let v = parse_http_body("event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"tools\":[{\"name\":\"t\"}]}}\n\n").unwrap();
        assert_eq!(tool_names(&v), vec!["t"]);
    }
}
