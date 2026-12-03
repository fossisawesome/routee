//! routee's own record of every session: transcript, tasks, and which Claude session holds it.
//! Owning this is what makes account failover possible without losing context.

use crate::config::routee_home;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Task {
    pub content: String,
    /// "pending", "in_progress" or "completed".
    pub status: String,
}

/// One rendered line of the transcript. Text deltas are folded into `Assistant` before saving.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Entry {
    User { text: String, ts: i64 },
    Route { decision: crate::router::Decision, account: Option<String> },
    Assistant { text: String, provider: String },
    /// What the model showed of its thinking (a summary for Claude). Kept for the user only:
    /// never part of the digest handed to other models.
    Thinking { text: String, provider: String },
    ToolUse { id: String, name: String, input: serde_json::Value, subagent: bool },
    ToolResult { tool_use_id: String, content: String, is_error: bool },
    Subagent { model: String, prompt: String, output: String, ok: bool, elapsed_ms: u64 },
    Notice { level: String, text: String },
    /// The judge wants more information before running; `prompt` is what the user sent.
    Clarify { questions: Vec<String>, prompt: String },
    TurnDone { cost_usd: f64, input_tokens: u64, output_tokens: u64, account: Option<String> },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub created: i64,
    pub updated: i64,
    /// Claude Code's own session id, for `--resume`.
    pub claude_session_id: Option<String>,
    /// Account whose config dir holds that Claude transcript.
    pub claude_account: Option<String>,
    pub entries: Vec<Entry>,
    pub tasks: Vec<Task>,
    /// Tokens in the Claude context after the last turn, for auto-compact.
    #[serde(default)]
    pub context_tokens: u64,
    /// routee's own agent loop: the conversation in provider-neutral form.
    #[serde(default)]
    pub agent_log: Vec<crate::llm::Msg>,
    /// For each runner ("claude", "routee"), how many entries existed when its last turn ended,
    /// so a runner can be told what other models did in the meantime.
    #[serde(default)]
    pub seen: BTreeMap<String, usize>,
    /// Codex's thread id, for `codex exec resume`, and the sandbox that thread runs in.
    #[serde(default)]
    pub codex_thread: Option<String>,
    #[serde(default)]
    pub codex_sandbox: Option<String>,
    /// The Codex account whose CODEX_HOME holds `codex_thread`; a thread can't move between homes.
    #[serde(default)]
    pub codex_account: Option<String>,
    /// A plain chat from the chat tab: no project, no tools, no approvals.
    #[serde(default)]
    pub chat: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: String,
    pub title: String,
    pub cwd: String,
    pub updated: i64,
    pub open_tasks: usize,
    pub chat: bool,
}

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn sessions_dir() -> PathBuf {
    routee_home().join("sessions")
}

fn session_path(id: &str) -> PathBuf {
    // Ids are uuids we generate; keep only safe characters anyway.
    let safe: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    sessions_dir().join(format!("{safe}.json"))
}

impl Session {
    pub fn new(cwd: String) -> Session {
        let t = now();
        Session {
            id: uuid::Uuid::new_v4().to_string(),
            title: "new session".into(),
            cwd,
            created: t,
            updated: t,
            claude_session_id: None,
            claude_account: None,
            entries: vec![],
            tasks: vec![],
            context_tokens: 0,
            agent_log: vec![],
            seen: BTreeMap::new(),
            codex_thread: None,
            codex_sandbox: None,
            codex_account: None,
            chat: false,
        }
    }

    /// Digest of entries `from..to` only: what happened since a runner last saw the session.
    pub fn digest_range(&self, from: usize, to: usize, max_chars: usize) -> String {
        let to = to.min(self.entries.len());
        if from >= to {
            return String::new();
        }
        let part = Session { entries: self.entries[from..to].to_vec(), ..Session::new(String::new()) };
        part.digest(max_chars)
    }

    pub fn summary(&self) -> SessionSummary {
        SessionSummary {
            id: self.id.clone(),
            title: self.title.clone(),
            cwd: self.cwd.clone(),
            updated: self.updated,
            open_tasks: self.open_tasks().len(),
            chat: self.chat,
        }
    }

    /// Whether a model already did something (ran a tool or replied) for the latest request.
    pub fn work_since_last_request(&self) -> bool {
        let from = self.entries.iter().rposition(|e| matches!(e, Entry::User { .. })).map_or(0, |i| i + 1);
        self.entries[from..].iter().any(|e| matches!(e, Entry::ToolUse { .. } | Entry::Assistant { .. }))
    }

    pub fn open_tasks(&self) -> Vec<&Task> {
        self.tasks.iter().filter(|t| t.status != "completed").collect()
    }

    /// A compact text digest of the conversation, used to seed a fresh session after failover
    /// or to give an opencode run the context it lacks.
    pub fn digest(&self, max_chars: usize) -> String {
        let mut lines: Vec<String> = vec![];
        for e in &self.entries {
            match e {
                Entry::User { text, .. } => lines.push(format!("USER: {}", clip(text, 1200))),
                Entry::Assistant { text, .. } => lines.push(format!("ASSISTANT: {}", clip(text, 1500))),
                Entry::ToolUse { name, input, .. } => {
                    lines.push(format!("TOOL {name}: {}", clip(&input.to_string(), 300)))
                }
                Entry::ToolResult { content, is_error, .. } => {
                    let tag = if *is_error { "TOOL ERROR" } else { "TOOL RESULT" };
                    lines.push(format!("{tag}: {}", clip(content, 300)))
                }
                Entry::Subagent { model, output, .. } => {
                    lines.push(format!("SUBAGENT {model}: {}", clip(output, 600)))
                }
                _ => {}
            }
        }
        // Keep the most recent lines that fit.
        let mut out: Vec<String> = vec![];
        let mut used = 0;
        for l in lines.into_iter().rev() {
            if used + l.len() > max_chars {
                break;
            }
            used += l.len() + 1;
            out.push(l);
        }
        out.reverse();
        out.join("\n")
    }

    pub fn tasks_text(&self) -> String {
        self.tasks
            .iter()
            .map(|t| {
                let mark = match t.status.as_str() {
                    "completed" => "[x]",
                    "in_progress" => "[~]",
                    _ => "[ ]",
                };
                format!("{mark} {}", t.content)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(n).collect();
        t.push('…');
        t
    }
}

pub fn save(s: &Session) -> anyhow::Result<()> {
    std::fs::create_dir_all(sessions_dir())?;
    let tmp = session_path(&s.id).with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(s)?)?;
    std::fs::rename(tmp, session_path(&s.id))?;
    Ok(())
}

pub fn load(id: &str) -> anyhow::Result<Session> {
    let bytes = std::fs::read(session_path(id))?;
    Ok(serde_json::from_slice(&bytes)?)
}

pub fn delete(id: &str) -> anyhow::Result<()> {
    std::fs::remove_file(session_path(id))?;
    Ok(())
}

pub fn list() -> Vec<SessionSummary> {
    let mut out = vec![];
    if let Ok(rd) = std::fs::read_dir(sessions_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            if let Ok(bytes) = std::fs::read(&p) {
                if let Ok(s) = serde_json::from_slice::<Session>(&bytes) {
                    out.push(s.summary());
                }
            }
        }
    }
    out.sort_by(|a, b| b.updated.cmp(&a.updated));
    out
}

/// Runtime usage per account, kept apart from config so editing config never loses it.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AccountState {
    pub limited_until: Option<i64>,
    pub last_error: Option<String>,
    pub window_start: i64,
    pub window_tokens: u64,
    pub window_cost: f64,
    pub week_start: i64,
    pub week_tokens: u64,
    pub last_used: i64,
    /// The limit message gave no reset time, so `limited_until` is the cooldown guess.
    pub limit_estimated: bool,
    /// Share of the provider's own usage window, when the provider reports it (Codex does).
    pub used_pct: Option<f64>,
}

impl AccountState {
    const WINDOW: i64 = 5 * 3600;
    const WEEK: i64 = 7 * 24 * 3600;

    pub fn roll(&mut self, t: i64) {
        if t - self.window_start >= Self::WINDOW {
            self.window_start = t;
            self.window_tokens = 0;
            self.window_cost = 0.0;
        }
        if t - self.week_start >= Self::WEEK {
            self.week_start = t;
            self.week_tokens = 0;
        }
        if matches!(self.limited_until, Some(u) if u <= t) {
            self.limited_until = None;
        }
    }

    pub fn record(&mut self, tokens: u64, cost: f64) {
        let t = now();
        self.roll(t);
        self.window_tokens += tokens;
        self.window_cost += cost;
        self.week_tokens += tokens;
        self.last_used = t;
    }

    pub fn is_limited(&self, t: i64) -> bool {
        matches!(self.limited_until, Some(u) if u > t)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct RuntimeState {
    pub accounts: BTreeMap<String, AccountState>,
    /// Account used last; the next turn starts there.
    pub active_account: Option<String>,
    /// Outcomes per catalog model id, shown to the judge when it ranks models.
    #[serde(default)]
    pub model_stats: BTreeMap<String, crate::ranking::ModelStats>,
    /// When the catalog was last ranked (unix seconds).
    #[serde(default)]
    pub last_ranked: i64,
    /// Codex usage and limits per Codex account id, kept like a Claude account's.
    #[serde(default)]
    pub codex_accounts: BTreeMap<String, AccountState>,
    /// Before several Codex accounts: the one account's state. Moved into `codex_accounts`.
    #[serde(default, skip_serializing)]
    pub codex: Option<AccountState>,
}

fn state_path() -> PathBuf {
    routee_home().join("state.json")
}

pub fn load_state() -> RuntimeState {
    let mut s: RuntimeState = std::fs::read(state_path())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    migrate_state(&mut s);
    s
}

/// State from before several Codex accounts: its one Codex entry becomes the default account's.
fn migrate_state(s: &mut RuntimeState) {
    if let Some(old) = s.codex.take() {
        s.codex_accounts.entry(crate::config::CodexAccount::DEFAULT_ID.into()).or_insert(old);
    }
}

pub fn save_state(s: &RuntimeState) {
    let _ = std::fs::create_dir_all(routee_home());
    let _ = std::fs::write(state_path(), serde_json::to_vec_pretty(s).unwrap_or_default());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_leaves_out_thinking() {
        let mut s = Session::new(String::new());
        s.entries.push(Entry::User { text: "q".into(), ts: 0 });
        s.entries.push(Entry::Thinking { text: "secret musing".into(), provider: "m".into() });
        s.entries.push(Entry::Assistant { text: "a".into(), provider: "m".into() });
        let d = s.digest(10_000);
        assert!(d.contains("USER: q") && d.contains("ASSISTANT: a"));
        assert!(!d.contains("musing"));
    }

    #[test]
    fn old_codex_state_moves_to_the_default_account() {
        let mut s: RuntimeState = serde_json::from_str(r#"{"codex":{"limited_until":1900000000,"last_error":"limit"}}"#).unwrap();
        migrate_state(&mut s);
        assert_eq!(s.codex_accounts["default"].limited_until, Some(1_900_000_000));
        let out = serde_json::to_string(&s).unwrap();
        assert!(!out.contains("\"codex\":"), "the old field isn't written back");
    }

    #[test]
    fn work_since_last_request_sees_tools_and_replies_only() {
        let mut s = Session::new(".".into());
        s.entries.push(Entry::User { text: "a".into(), ts: 0 });
        s.entries.push(Entry::Assistant { text: "done".into(), provider: "x".into() });
        s.entries.push(Entry::User { text: "b".into(), ts: 0 });
        s.entries.push(Entry::Notice { level: "warn".into(), text: "limit".into() });
        assert!(!s.work_since_last_request());
        s.entries.push(Entry::ToolUse { id: "1".into(), name: "Bash".into(), input: serde_json::json!({}), subagent: false });
        assert!(s.work_since_last_request());
    }

    #[test]
    fn digest_keeps_most_recent_lines() {
        let mut s = Session::new(".".into());
        for i in 0..50 {
            s.entries.push(Entry::User { text: format!("message number {i}"), ts: 0 });
        }
        let d = s.digest(200);
        assert!(d.contains("message number 49"));
        assert!(!d.contains("message number 0\n"));
        assert!(d.len() <= 200);
    }

    #[test]
    fn window_rolls_after_five_hours() {
        let mut a = AccountState { window_start: 0, window_tokens: 500, ..Default::default() };
        a.roll(5 * 3600 + 1);
        assert_eq!(a.window_tokens, 0);
    }

    #[test]
    fn limit_expires() {
        let mut a = AccountState { limited_until: Some(100), ..Default::default() };
        assert!(a.is_limited(50));
        a.roll(101);
        assert!(!a.is_limited(101));
    }
}
