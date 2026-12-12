//! The tools routee's own agent loop gives a model, and the rules for when each needs the
//! user's approval. Names and arguments follow Claude Code's (Read, Edit, Bash, …) so models
//! already know them and the transcript renders them the same way.

use crate::llm::ToolDef;
use crate::proc_util;
use regex::RegexBuilder;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

pub const SKIP_DIRS: &[&str] = &[".git", "node_modules", "target", "dist", "build", ".next", ".venv", "venv", "__pycache__", ".turbo", ".cache"];

fn def(name: &str, description: &str, schema: Value) -> ToolDef {
    ToolDef { name: name.into(), description: description.into(), schema }
}

/// The shell the Bash tool runs, described for the model.
pub struct Shell {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub label: String,
}

/// Git Bash on Windows when installed (never WSL's bash.exe), otherwise PowerShell; bash or sh elsewhere.
pub fn shell() -> Shell {
    #[cfg(windows)]
    {
        let mut candidates = vec![PathBuf::from(r"C:\Program Files\Git\bin\bash.exe")];
        if let Ok(git) = which::which("git") {
            if let Some(root) = git.parent().and_then(|p| p.parent()) {
                candidates.insert(0, root.join("bin").join("bash.exe"));
            }
        }
        if let Some(p) = candidates.into_iter().find(|p| p.exists()) {
            return Shell { program: p, args: vec!["-c".into()], label: "bash (Git Bash on Windows; use POSIX syntax and forward slashes)".into() };
        }
        Shell {
            program: PathBuf::from("powershell.exe"),
            args: vec!["-NoProfile".into(), "-NonInteractive".into(), "-Command".into()],
            label: "Windows PowerShell 5.1 (no && or ||; use ; and if ($?) { })".into(),
        }
    }
    #[cfg(not(windows))]
    {
        let p = which::which("bash").unwrap_or_else(|_| PathBuf::from("/bin/sh"));
        Shell { program: p, args: vec!["-c".into()], label: "bash".into() }
    }
}

pub fn defs(design: &[ToolDef], subagent: bool, shell_label: &str) -> Vec<ToolDef> {
    let mut v = vec![
        def("Read", "Read a text file. Returns numbered lines. Use offset/limit for large files.", json!({
            "type": "object",
            "properties": {
                "file_path": {"type": "string", "description": "Path, absolute or relative to the project folder."},
                "offset": {"type": "integer", "description": "First line to read, 1-based."},
                "limit": {"type": "integer", "description": "Number of lines (default 2000)."}
            },
            "required": ["file_path"]
        })),
        def("Write", "Create or overwrite a file with the given content. Read an existing file before overwriting it; prefer Edit for changes.", json!({
            "type": "object",
            "properties": {"file_path": {"type": "string"}, "content": {"type": "string"}},
            "required": ["file_path", "content"]
        })),
        def("Edit", "Replace text in a file. old_string must match exactly once (including whitespace) unless replace_all is true. Read the file first.", json!({
            "type": "object",
            "properties": {
                "file_path": {"type": "string"},
                "old_string": {"type": "string"},
                "new_string": {"type": "string"},
                "replace_all": {"type": "boolean"}
            },
            "required": ["file_path", "old_string", "new_string"]
        })),
        def("Bash", &format!("Run a shell command in the project folder and return its output. Shell: {shell_label}. Avoid interactive commands."), json!({
            "type": "object",
            "properties": {
                "command": {"type": "string"},
                "timeout_secs": {"type": "integer", "description": "Default 120, max 600."}
            },
            "required": ["command"]
        })),
        def("Grep", "Search file contents with a regular expression. Returns path:line: text. Skips .git, node_modules, target and similar folders.", json!({
            "type": "object",
            "properties": {
                "pattern": {"type": "string"},
                "path": {"type": "string", "description": "File or folder to search (default: project folder)."},
                "glob": {"type": "string", "description": "Only files matching this glob, e.g. *.rs or src/**/*.ts"},
                "ignore_case": {"type": "boolean"}
            },
            "required": ["pattern"]
        })),
        def("Glob", "Find files by name pattern, e.g. **/*.ts or src/*.rs. A pattern without / matches file names at any depth. Newest first.", json!({
            "type": "object",
            "properties": {"pattern": {"type": "string"}, "path": {"type": "string"}},
            "required": ["pattern"]
        })),
        def("LS", "List a folder's entries.", json!({
            "type": "object",
            "properties": {"path": {"type": "string"}}
        })),
        def("TodoWrite", "Replace the task list for this session. Use it for multi-step work and keep exactly one task in_progress.", json!({
            "type": "object",
            "properties": {
                "todos": {"type": "array", "items": {"type": "object", "properties": {
                    "content": {"type": "string"},
                    "status": {"type": "string", "enum": ["pending", "in_progress", "completed"]}
                }, "required": ["content", "status"]}}
            },
            "required": ["todos"]
        })),
    ];
    v.extend(design.iter().cloned());
    if subagent {
        v.push(def(
            "opencode_task",
            "Delegate a self-contained side task (doc comments, search, boilerplate, simple tests, summaries) to an opencode model working in the same folder. It cannot see this conversation, so give it complete instructions. Returns its answer.",
            json!({"type": "object", "properties": {"prompt": {"type": "string"}}, "required": ["prompt"]}),
        ));
    }
    v
}

#[derive(Debug, Clone, PartialEq)]
pub enum Gate {
    Allow,
    Ask,
    Deny(String),
}

const READ_ONLY_CMDS: &[&str] = &[
    "ls", "dir", "pwd", "cat", "type", "head", "tail", "wc", "echo", "which", "where", "rg", "grep", "tree",
    "git status", "git diff", "git log", "git show", "git branch", "git rev-parse", "git ls-files", "git blame",
    "cargo check", "cargo test", "cargo build", "npm test", "npm run build", "npm run typecheck", "npx tsc",
    "node --version", "python --version", "go test", "go build", "go vet", "pytest",
];

const DANGEROUS: &[&str] = &[
    r"\brm\s+-[a-z]*r", r"\brm\s+-[a-z]*f", r"\bdel\s+/[sq]", r"\brmdir\s+/s", r"remove-item\b.*-recurse", r"\bformat\s+[a-z]:",
    r"\bmkfs", r"\bdd\s+if=", r"\bshutdown\b", r"\breboot\b", r"git\s+push\b.*(--force|\s-f\b)", r"git\s+reset\s+--hard",
    r"git\s+clean\s+-[a-z]*f", r"(curl|wget|iwr|invoke-webrequest)\b.*\|\s*(sh|bash|iex|powershell)", r"chmod\s+-R\s+777",
    r":\(\)\s*\{", r">\s*/dev/sd", r"\bnpm\s+publish\b", r"\bcargo\s+publish\b",
];

fn is_read_only(cmd: &str) -> bool {
    let c = cmd.trim().to_ascii_lowercase();
    if c.contains([';', '|', '>', '<', '`', '&']) || c.contains("$(") {
        return false;
    }
    READ_ONLY_CMDS.iter().any(|p| c == *p || c.starts_with(&format!("{p} ")))
}

fn is_dangerous(cmd: &str) -> bool {
    DANGEROUS.iter().any(|p| RegexBuilder::new(p).case_insensitive(true).build().map(|r| r.is_match(cmd)).unwrap_or(false))
}

pub fn resolve(cwd: &str, p: &str) -> PathBuf {
    let path = PathBuf::from(p);
    if path.is_absolute() { path } else { Path::new(cwd).join(path) }
}

/// Whether `path` (relative to `cwd`, or absolute) is inside the project folder.
pub fn in_project(cwd: &str, path: &str) -> bool {
    !cwd.is_empty() && inside(cwd, &resolve(cwd, path))
}

fn inside(cwd: &str, p: &Path) -> bool {
    let norm = |x: &Path| x.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    let root = norm(Path::new(cwd));
    let path = norm(p);
    !path.contains("/../") && (path == root || path.starts_with(&format!("{}/", root.trim_end_matches('/'))))
}

/// Whether a tool call may run in `mode` without asking.
/// `trusted` is whether the user trusts the project folder; an untrusted folder is read-only
/// whatever the mode.
pub fn gate(name: &str, args: &Value, mode: &str, cwd: &str, trusted: bool) -> Gate {
    let s = |k: &str| args.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    match name {
        "Read" | "Grep" | "Glob" | "LS" | "TodoWrite" | "design_overview" | "design_read" | "memory_read" => Gate::Allow,
        // A question asks the user for a decision; it isn't a permission check, so every mode
        // and folder may ask (auto mode included).
        routee_phone_core::question::TOOL => Gate::Allow,
        _ if !trusted => Gate::Deny(
            "This folder isn't trusted, so this session is read-only: no edits, commands or subagents. Describe what you would do instead; the user can trust the folder to allow changes."
                .into(),
        ),
        "Write" | "Edit" => match mode {
            "plan" => Gate::Deny("Plan mode: don't change files. Describe the change in your plan instead.".into()),
            "manual" => Gate::Ask,
            _ if inside(cwd, &resolve(cwd, &s("file_path"))) => Gate::Allow,
            _ => Gate::Ask,
        },
        "Bash" => {
            let cmd = s("command");
            if is_dangerous(&cmd) {
                Gate::Ask
            } else if mode == "auto" || (mode != "manual" && is_read_only(&cmd)) {
                Gate::Allow
            } else {
                Gate::Ask
            }
        }
        n if n.starts_with("design_") => {
            if mode == "plan" { Gate::Deny("Plan mode: don't change the design yet.".into()) } else { Gate::Allow }
        }
        // Memory is the agent's own notebook, so it isn't asked about; untrusted folders were
        // refused above, and plan mode changes nothing.
        "memory_write" | "memory_edit" => {
            if mode == "plan" { Gate::Deny("Plan mode: don't change memory yet.".into()) } else { Gate::Allow }
        }
        "opencode_task" => match mode {
            // The subagent edits and runs commands on its own, so plan mode can't let it run.
            "plan" => Gate::Deny("Plan mode: opencode subagents can change files, so they don't run now.".into()),
            "manual" => Gate::Ask,
            _ => Gate::Allow,
        },
        _ => Gate::Ask,
    }
}

// ---------- file tools ----------

fn clip_out(s: String, max: usize) -> String {
    if s.len() <= max {
        return s;
    }
    let mut cut = max;
    while !s.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}\n… (output cut at {max} characters)", &s[..cut])
}

fn read(cwd: &str, args: &Value) -> Result<String, String> {
    let path = resolve(cwd, args.get("file_path").and_then(|v| v.as_str()).ok_or("file_path is required")?);
    let bytes = std::fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if bytes.iter().take(8192).any(|b| *b == 0) {
        return Err(format!("{} looks like a binary file", path.display()));
    }
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().collect();
    let offset = args.get("offset").and_then(|v| v.as_u64()).unwrap_or(1).max(1) as usize;
    let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(2000).max(1) as usize;
    if lines.is_empty() {
        return Ok("(empty file)".into());
    }
    let end = (offset - 1 + limit).min(lines.len());
    let mut out = String::new();
    for (i, l) in lines.iter().enumerate().take(end).skip(offset - 1) {
        let l = if l.chars().count() > 2000 { format!("{}…", l.chars().take(2000).collect::<String>()) } else { l.to_string() };
        out.push_str(&format!("{:>6}\t{}\n", i + 1, l));
    }
    if end < lines.len() || offset > 1 {
        out.push_str(&format!("(lines {}-{} of {})\n", offset, end, lines.len()));
    }
    Ok(out)
}

fn write(cwd: &str, args: &Value) -> Result<String, String> {
    let path = resolve(cwd, args.get("file_path").and_then(|v| v.as_str()).ok_or("file_path is required")?);
    let content = args.get("content").and_then(|v| v.as_str()).ok_or("content is required")?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let existed = path.exists();
    std::fs::write(&path, content).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(format!("{} {} ({} lines)", if existed { "overwrote" } else { "created" }, path.display(), content.lines().count()))
}

fn edit(cwd: &str, args: &Value) -> Result<String, String> {
    let path = resolve(cwd, args.get("file_path").and_then(|v| v.as_str()).ok_or("file_path is required")?);
    let old = args.get("old_string").and_then(|v| v.as_str()).ok_or("old_string is required")?;
    let new = args.get("new_string").and_then(|v| v.as_str()).ok_or("new_string is required")?;
    let all = args.get("replace_all").and_then(|v| v.as_bool()).unwrap_or(false);
    if old.is_empty() {
        return Err("old_string is empty; use Write to create a file".into());
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    // Files with CRLF endings: match the model's LF text against them too.
    let crlf = text.contains("\r\n") && !old.contains("\r\n");
    let (old_m, new_m) = if crlf { (old.replace('\n', "\r\n"), new.replace('\n', "\r\n")) } else { (old.to_string(), new.to_string()) };
    let n = text.matches(&old_m).count();
    if n == 0 {
        return Err(format!("old_string not found in {}. Read the file again and copy the text exactly.", path.display()));
    }
    if n > 1 && !all {
        return Err(format!("old_string occurs {n} times in {}; add surrounding lines to make it unique, or set replace_all", path.display()));
    }
    let out = if all { text.replace(&old_m, &new_m) } else { text.replacen(&old_m, &new_m, 1) };
    std::fs::write(&path, out).map_err(|e| e.to_string())?;
    Ok(format!("edited {} ({} replacement{})", path.display(), if all { n } else { 1 }, if all && n != 1 { "s" } else { "" }))
}

// ---------- search ----------

/// Converts a glob to a regex over `/`-separated relative paths.
pub fn glob_regex(glob: &str) -> Option<regex::Regex> {
    let g = glob.replace('\\', "/");
    let any_depth = !g.contains('/');
    let mut re = String::from(if any_depth { "(?:^|.*/)" } else { "^" });
    let chars: Vec<char> = g.chars().collect();
    let mut i = 0;
    let mut in_group = false;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '*' if chars.get(i + 1) == Some(&'*') => {
                if chars.get(i + 2) == Some(&'/') {
                    re.push_str("(?:.*/)?");
                    i += 3;
                } else {
                    re.push_str(".*");
                    i += 2;
                }
                continue;
            }
            '*' => re.push_str("[^/]*"),
            '?' => re.push_str("[^/]"),
            '{' => {
                re.push_str("(?:");
                in_group = true;
            }
            '}' if in_group => {
                re.push(')');
                in_group = false;
            }
            ',' if in_group => re.push('|'),
            c => re.push_str(&regex::escape(&c.to_string())),
        }
        i += 1;
    }
    re.push('$');
    RegexBuilder::new(&re).case_insensitive(cfg!(windows)).build().ok()
}

fn walk(root: &Path, out: &mut Vec<PathBuf>, limit: usize) {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            match e.file_type() {
                Ok(t) if t.is_dir() => {
                    if !SKIP_DIRS.contains(&name.as_str()) {
                        stack.push(p);
                    }
                }
                Ok(t) if t.is_file() => {
                    out.push(p);
                    if out.len() >= limit {
                        return;
                    }
                }
                _ => {}
            }
        }
    }
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).to_string_lossy().replace('\\', "/")
}

fn grep(cwd: &str, args: &Value) -> Result<String, String> {
    let pattern = args.get("pattern").and_then(|v| v.as_str()).ok_or("pattern is required")?;
    let ic = args.get("ignore_case").and_then(|v| v.as_bool()).unwrap_or(false);
    let re = RegexBuilder::new(pattern).case_insensitive(ic).build().map_err(|e| format!("bad regex: {e}"))?;
    let root = resolve(cwd, args.get("path").and_then(|v| v.as_str()).unwrap_or("."));
    let filter = args.get("glob").and_then(|v| v.as_str()).and_then(glob_regex);
    let mut files = vec![];
    if root.is_file() {
        files.push(root.clone());
    } else {
        walk(&root, &mut files, 60_000);
    }
    let base = if root.is_file() { root.parent().map(Path::to_path_buf).unwrap_or_default() } else { root.clone() };
    let mut out = vec![];
    let mut total = 0usize;
    for f in files {
        let r = rel(&base, &f);
        if let Some(fr) = &filter {
            if !fr.is_match(&r) {
                continue;
            }
        }
        let Ok(meta) = f.metadata() else { continue };
        if meta.len() > 2_000_000 {
            continue;
        }
        let Ok(bytes) = std::fs::read(&f) else { continue };
        if bytes.iter().take(8192).any(|b| *b == 0) {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        for (i, line) in text.lines().enumerate() {
            if re.is_match(line) {
                total += 1;
                if out.len() < 250 {
                    let l: String = line.trim().chars().take(300).collect();
                    out.push(format!("{r}:{}: {l}", i + 1));
                }
            }
        }
    }
    if out.is_empty() {
        return Ok("no matches".into());
    }
    if total > out.len() {
        out.push(format!("… {} more matches; narrow the pattern or path", total - out.len()));
    }
    Ok(out.join("\n"))
}

fn glob(cwd: &str, args: &Value) -> Result<String, String> {
    let pattern = args.get("pattern").and_then(|v| v.as_str()).ok_or("pattern is required")?;
    let re = glob_regex(pattern).ok_or("bad glob")?;
    let root = resolve(cwd, args.get("path").and_then(|v| v.as_str()).unwrap_or("."));
    let mut files = vec![];
    walk(&root, &mut files, 100_000);
    let mut hits: Vec<(SystemTime, String)> = files
        .iter()
        .filter_map(|f| {
            let r = rel(&root, f);
            re.is_match(&r).then(|| (f.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH), r))
        })
        .collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0));
    if hits.is_empty() {
        return Ok("no files match".into());
    }
    let n = hits.len();
    let mut out: Vec<String> = hits.into_iter().take(300).map(|(_, r)| r).collect();
    if n > 300 {
        out.push(format!("… {} more", n - 300));
    }
    Ok(out.join("\n"))
}

fn ls(cwd: &str, args: &Value) -> Result<String, String> {
    let root = resolve(cwd, args.get("path").and_then(|v| v.as_str()).unwrap_or("."));
    let mut entries: Vec<String> = std::fs::read_dir(&root)
        .map_err(|e| format!("cannot list {}: {e}", root.display()))?
        .flatten()
        .map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            if e.file_type().map(|t| t.is_dir()).unwrap_or(false) { format!("{n}/") } else { n }
        })
        .collect();
    entries.sort();
    let n = entries.len();
    entries.truncate(500);
    if n > 500 {
        entries.push(format!("… {} more", n - 500));
    }
    Ok(if entries.is_empty() { "(empty)".into() } else { entries.join("\n") })
}

async fn bash(cwd: &str, args: &Value, default_timeout: u64, cancel: &Arc<AtomicBool>) -> Result<String, String> {
    let command = args.get("command").and_then(|v| v.as_str()).ok_or("command is required")?;
    let secs = args.get("timeout_secs").and_then(|v| v.as_u64()).unwrap_or(default_timeout).clamp(1, 600);
    let sh = shell();
    let mut cmd = proc_util::command(&sh.program);
    cmd.args(&sh.args).arg(command).current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = proc_util::spawn(&mut cmd).map_err(|e| format!("could not start {}: {e}", sh.program.display()))?;
    let pid = child.id();
    let fut = child.wait_with_output();
    tokio::pin!(fut);
    let deadline = tokio::time::sleep(Duration::from_secs(secs));
    tokio::pin!(deadline);
    loop {
        tokio::select! {
            out = &mut fut => {
                let o = out.map_err(|e| e.to_string())?;
                let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
                let err = String::from_utf8_lossy(&o.stderr);
                if !err.trim().is_empty() {
                    if !text.is_empty() && !text.ends_with('\n') { text.push('\n'); }
                    text.push_str(&err);
                }
                let code = o.status.code().unwrap_or(-1);
                let text = proc_util::strip_ansi(text.trim_end());
                return if code == 0 {
                    Ok(if text.is_empty() { "(no output)".into() } else { text })
                } else {
                    Err(format!("exit code {code}\n{text}"))
                };
            }
            _ = &mut deadline => {
                if let Some(p) = pid { proc_util::kill_tree(p).await; }
                return Err(format!("timed out after {secs}s"));
            }
            _ = tokio::time::sleep(Duration::from_millis(200)) => {
                if cancel.load(Ordering::SeqCst) {
                    if let Some(p) = pid { proc_util::kill_tree(p).await; }
                    return Err("stopped by the user".into());
                }
            }
        }
    }
}

/// Runs a file, search or shell tool. Design, task and subagent tools are run by the engine.
pub async fn run(name: &str, args: &Value, cwd: &str, bash_timeout: u64, max_out: usize, cancel: &Arc<AtomicBool>) -> Result<String, String> {
    let r = match name {
        "Read" => read(cwd, args),
        "Write" => write(cwd, args),
        "Edit" => edit(cwd, args),
        "Grep" => grep(cwd, args),
        "Glob" => glob(cwd, args),
        "LS" => ls(cwd, args),
        "Bash" => bash(cwd, args, bash_timeout, cancel).await,
        other => Err(format!("unknown tool {other}")),
    };
    r.map(|s| clip_out(s, max_out)).map_err(|s| clip_out(s, max_out))
}

/// Project instructions the model should follow: AGENTS.md and CLAUDE.md in the project folder.
pub fn project_instructions(cwd: &str) -> String {
    let mut out = String::new();
    for f in ["AGENTS.md", "CLAUDE.md", ".routee/instructions.md"] {
        if let Ok(t) = std::fs::read_to_string(Path::new(cwd).join(f)) {
            if !t.trim().is_empty() {
                out.push_str(&format!("\n<{f}>\n{}\n</{f}>\n", crate::store::clip(t.trim(), 12_000)));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> String {
        let d = std::env::temp_dir().join(format!("routee-tools-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(d.join("src/deep")).unwrap();
        std::fs::create_dir_all(d.join("node_modules/x")).unwrap();
        std::fs::write(d.join("src/main.rs"), "fn main() {\n    println!(\"hi\");\n}\n").unwrap();
        std::fs::write(d.join("src/deep/lib.rs"), "pub fn add() {}\n").unwrap();
        std::fs::write(d.join("node_modules/x/index.js"), "fn main").unwrap();
        d.to_string_lossy().into_owned()
    }

    #[test]
    fn memory_writes_need_a_trusted_folder_and_no_plan_mode() {
        let w = json!({"scope": "global", "content": "x"});
        assert_eq!(gate("memory_read", &json!({"scope": "global"}), "plan", "/p", false), Gate::Allow);
        assert!(matches!(gate("memory_write", &w, "auto", "/p", false), Gate::Deny(_)));
        assert!(matches!(gate("memory_edit", &w, "auto", "/p", false), Gate::Deny(_)));
        assert!(matches!(gate("memory_write", &w, "plan", "/p", true), Gate::Deny(_)));
        for mode in ["auto", "manual", "accept-edits"] {
            assert_eq!(gate("memory_write", &w, mode, "/p", true), Gate::Allow);
        }
    }

    #[test]
    fn read_write_edit() {
        let cwd = tmp();
        let r = read(&cwd, &json!({"file_path": "src/main.rs"})).unwrap();
        assert!(r.contains("     2\t    println!(\"hi\");"));
        edit(&cwd, &json!({"file_path": "src/main.rs", "old_string": "\"hi\"", "new_string": "\"bye\""})).unwrap();
        assert!(read(&cwd, &json!({"file_path": "src/main.rs"})).unwrap().contains("bye"));
        assert!(edit(&cwd, &json!({"file_path": "src/main.rs", "old_string": "nope", "new_string": "x"})).is_err());
        write(&cwd, &json!({"file_path": "new/dir/a.txt", "content": "a\nb"})).unwrap();
        assert_eq!(std::fs::read_to_string(Path::new(&cwd).join("new/dir/a.txt")).unwrap(), "a\nb");
    }

    #[test]
    fn edit_matches_crlf_files() {
        let cwd = tmp();
        std::fs::write(Path::new(&cwd).join("w.txt"), "one\r\ntwo\r\n").unwrap();
        edit(&cwd, &json!({"file_path": "w.txt", "old_string": "one\ntwo", "new_string": "1\n2"})).unwrap();
        assert_eq!(std::fs::read_to_string(Path::new(&cwd).join("w.txt")).unwrap(), "1\r\n2\r\n");
    }

    #[test]
    fn grep_and_glob_skip_vendor_folders() {
        let cwd = tmp();
        let g = grep(&cwd, &json!({"pattern": "fn main"})).unwrap();
        assert!(g.contains("src/main.rs:1:"));
        assert!(!g.contains("node_modules"));
        assert_eq!(glob(&cwd, &json!({"pattern": "*.rs"})).unwrap().lines().count(), 2);
        assert_eq!(glob(&cwd, &json!({"pattern": "src/*.rs"})).unwrap(), "src/main.rs");
        assert!(glob(&cwd, &json!({"pattern": "src/**/*.rs"})).unwrap().contains("src/deep/lib.rs"));
        assert!(grep(&cwd, &json!({"pattern": "add", "glob": "*.rs"})).unwrap().contains("deep/lib.rs:1:"));
    }

    #[test]
    fn gates_follow_the_mode() {
        let cwd = "C:/proj";
        let g = |n: &str, a: &Value, m: &str, c: &str| gate(n, a, m, c, true);
        let edit = json!({"file_path": "src/a.rs"});
        assert_eq!(g("Read", &json!({}), "manual", cwd), Gate::Allow);
        assert_eq!(g("Edit", &edit, "manual", cwd), Gate::Ask);
        assert_eq!(g("Edit", &edit, "accept-edits", cwd), Gate::Allow);
        assert_eq!(g("Edit", &json!({"file_path": "C:/other/a.rs"}), "accept-edits", cwd), Gate::Ask);
        assert!(matches!(g("Write", &edit, "plan", cwd), Gate::Deny(_)));
        assert_eq!(g("Bash", &json!({"command": "git status"}), "accept-edits", cwd), Gate::Allow);
        assert_eq!(g("Bash", &json!({"command": "git status; rm x"}), "accept-edits", cwd), Gate::Ask);
        assert_eq!(g("Bash", &json!({"command": "npm install"}), "auto", cwd), Gate::Allow);
        assert_eq!(g("Bash", &json!({"command": "rm -rf build"}), "auto", cwd), Gate::Ask);
        assert_eq!(g("Bash", &json!({"command": "git push --force"}), "auto", cwd), Gate::Ask);
        assert_eq!(g("design_write", &json!({}), "manual", cwd), Gate::Allow);
    }

    #[test]
    fn untrusted_folders_are_read_only_in_every_mode() {
        let cwd = "C:/proj";
        for mode in ["manual", "accept-edits", "plan", "auto"] {
            assert_eq!(gate("Read", &json!({"file_path": "a.rs"}), mode, cwd, false), Gate::Allow);
            assert_eq!(gate("Grep", &json!({"pattern": "x"}), mode, cwd, false), Gate::Allow);
            assert_eq!(gate("design_read", &json!({"id": "a"}), mode, cwd, false), Gate::Allow);
            for (name, args) in [
                ("Write", json!({"file_path": "a.rs", "content": ""})),
                ("Edit", json!({"file_path": "a.rs"})),
                ("Bash", json!({"command": "git status"})),
                ("opencode_task", json!({"prompt": "x"})),
                ("design_write", json!({"name": "x", "html": "x"})),
                ("some_future_tool", json!({})),
            ] {
                assert!(matches!(gate(name, &args, mode, cwd, false), Gate::Deny(_)), "{name} in {mode}");
            }
        }
    }

    #[test]
    fn questions_are_asked_in_every_mode_and_folder() {
        let q = json!({"questions": []});
        for mode in ["manual", "accept-edits", "plan", "auto"] {
            for trusted in [true, false] {
                assert_eq!(gate("ask_user_question", &q, mode, "C:/proj", trusted), Gate::Allow, "{mode} trusted={trusted}");
            }
        }
    }

    #[test]
    fn plan_mode_never_runs_the_subagent() {
        assert!(matches!(gate("opencode_task", &json!({"prompt": "x"}), "plan", "C:/proj", true), Gate::Deny(_)));
    }

    #[tokio::test]
    async fn bash_runs_and_reports_exit_codes() {
        let cwd = tmp();
        let c = Arc::new(AtomicBool::new(false));
        let ok = bash(&cwd, &json!({"command": "echo routee"}), 30, &c).await.unwrap();
        assert!(ok.contains("routee"));
        let bad = bash(&cwd, &json!({"command": "exit 3"}), 30, &c).await.unwrap_err();
        assert!(bad.starts_with("exit code 3"));
    }
}
