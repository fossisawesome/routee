//! The route log: one row per routing decision, one outcome row per turn, and one followup row per
//! prompt that came after a routed turn, in `~/.routee/router/decisions.jsonl`. Observation only:
//! nothing here changes a routing choice.
//!
//! Rows are appended. An outcome or followup row carries the id of the decision it belongs to;
//! `merge` joins them. The file rotates when it passes `ROTATE_BYTES`, and the newest `KEEP_FILES`
//! are kept. Prompts are never stored, only their hash and length.

use crate::router::{Decision, Effort, Level};
use crate::store::Entry;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const ROTATE_BYTES: u64 = 10 * 1024 * 1024;
pub const KEEP_FILES: usize = 5;

/// Where the log lives.
pub fn log_path() -> PathBuf {
    crate::config::routee_home().join("router").join("decisions.jsonl")
}

/// `sha256:<hex>` of the prompt text. The prompt itself is not logged.
pub fn prompt_hash(prompt: &str) -> String {
    let digest = Sha256::digest(prompt.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("sha256:{hex}")
}

/// Everything the route log knows about one decision, as the judge saw it and as it was carried out.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DecisionRow {
    pub id: String,
    pub session: String,
    pub ts: i64,
    pub prompt_hash: String,
    pub prompt_chars: usize,
    pub history_msgs: usize,
    pub attached: usize,
    pub mode: String,
    pub judged: bool,
    #[serde(default)]
    pub task: Option<String>,
    pub judge_model: Option<String>,
    pub judge_error: Option<String>,
    pub judge_ms: u64,
    /// The level and effort the judge picked, before tempering.
    pub judged_level: String,
    pub judged_effort: String,
    /// The level and effort routed, after tempering, clamping and stickiness.
    pub level: String,
    pub effort: String,
    pub model: String,
    pub source: String,
    pub sticky: bool,
    pub fallbacks: Vec<String>,
    /// Hash of the judge prompt in force when this decision was made.
    pub prompt_version: String,
}

/// What the engine knows about a decision that the `Decision` itself doesn't carry.
pub struct DecisionInputs<'a> {
    pub id: String,
    pub session: &'a str,
    pub ts: i64,
    /// The prompt as routed (overrides stripped). Only its hash and length are kept.
    pub prompt: &'a str,
    pub history_msgs: usize,
    pub attached: usize,
    pub mode: &'a str,
    pub judge_ms: u64,
    /// The level and effort the judge picked, before tempering.
    pub judged_pick: (Level, Effort),
    pub sticky: bool,
    pub prompt_version: String,
}

/// Builds the decision row from the routed decision and what the engine saw getting there.
pub fn decision_row(d: &Decision, i: DecisionInputs) -> DecisionRow {
    DecisionRow {
        id: i.id,
        session: i.session.into(),
        ts: i.ts,
        prompt_hash: prompt_hash(i.prompt),
        prompt_chars: i.prompt.chars().count(),
        history_msgs: i.history_msgs,
        attached: i.attached,
        mode: i.mode.into(),
        judged: d.judged_by.is_some(),
        task: d.trace.task.clone(),
        judge_model: d.judged_by.clone(),
        judge_error: d.judge_error.clone(),
        judge_ms: i.judge_ms,
        judged_level: i.judged_pick.0.as_str().into(),
        judged_effort: i.judged_pick.1.as_str().into(),
        level: d.level.as_str().into(),
        effort: d.effort.as_str().into(),
        model: d.model.clone(),
        source: format!("{:?}", d.source).to_lowercase(),
        sticky: i.sticky,
        fallbacks: d.fallbacks.clone(),
        prompt_version: i.prompt_version,
    }
}

/// How a turn ended, written after it does.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Outcome {
    /// "done", "error", "stopped".
    pub end: String,
    pub tool_calls: u32,
    pub tool_errors: u32,
    /// Models tried after the routed one (failovers and refusals).
    pub fallbacks_used: u32,
    pub elapsed_ms: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub test_commands: u32,
    pub test_failures: u32,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct OutcomeRow {
    pub id: String,
    pub outcome: Outcome,
}

/// The id of the last decision in `entries` that has one (the route the turn ended on).
pub fn last_log_id(entries: &[Entry]) -> Option<String> {
    entries.iter().rev().find_map(|e| match e {
        Entry::Route { decision, .. } => decision.log_id.clone(),
        _ => None,
    })
}

/// The outcome row for the turn whose new entries are `entries`. It belongs to the last route the
/// turn took. A turn with no route (a clarifying question, say) has no row.
pub fn outcome_row(entries: &[Entry], end: &str, elapsed_ms: u64) -> Option<OutcomeRow> {
    let id = last_log_id(entries)?;
    let routes = entries.iter().filter(|e| matches!(e, Entry::Route { .. })).count() as u32;
    let (mut input_tokens, mut output_tokens) = (0u64, 0u64);
    for e in entries {
        if let Entry::TurnDone { input_tokens: i, output_tokens: o, .. } = e {
            input_tokens += i;
            output_tokens += o;
        }
    }
    let mut tests = std::collections::HashSet::new();
    let (mut test_commands, mut test_failures) = (0, 0);
    for entry in entries {
        match entry {
            Entry::ToolUse { id, input, .. } if is_test_command(input) => { tests.insert(id); }
            Entry::ToolResult { tool_use_id, is_error, .. } if tests.remove(tool_use_id) => {
                test_commands += 1;
                test_failures += u32::from(*is_error);
            }
            _ => {}
        }
    }
    Some(OutcomeRow {
        id,
        outcome: Outcome {
            end: end.into(),
            tool_calls: entries.iter().filter(|e| matches!(e, Entry::ToolUse { .. })).count() as u32,
            tool_errors: entries.iter().filter(|e| matches!(e, Entry::ToolResult { is_error: true, .. })).count() as u32,
            fallbacks_used: routes.saturating_sub(1),
            elapsed_ms,
            input_tokens,
            output_tokens, test_commands, test_failures,
        },
    })
}

fn is_test_command(input: &serde_json::Value) -> bool {
    let Some(command) = input.get("command").and_then(|v| v.as_str()) else { return false };
    command_runs_tests(command, 0)
}

/// Whether a shell command runs a test suite, also through a wrapper (`bash -lc "cargo test"`,
/// `powershell -Command ...`, `cmd /c ...`) or after `cd x &&`.
pub(crate) fn command_runs_tests(command: &str, depth: u8) -> bool {
    let command = command.trim();
    if depth > 3 || command.is_empty() {
        return false;
    }
    if let Some(inner) = unwrap_shell(command) {
        return command_runs_tests(&inner, depth + 1);
    }
    let segments: Vec<&str> = command.split(|c| c == ';' || c == '\n').flat_map(|s| s.split("&&")).flat_map(|s| s.split("||")).collect();
    if segments.len() > 1 {
        return segments.iter().any(|s| command_runs_tests(s, depth + 1));
    }
    let words: Vec<&str> = command
        .split_whitespace()
        .map(|w| w.trim_matches(|c| c == '"' || c == '\''))
        .skip_while(|w| w.contains('=') && !w.starts_with('-'))
        .take(3)
        .collect();
    matches!(words.as_slice(), ["cargo" | "npm" | "pnpm" | "yarn" | "go", "test", ..] | ["pytest" | "vitest", ..] | ["python" | "python3", "-m", "pytest" | "unittest"])
}

/// The command inside a shell invocation, or None when `command` isn't one.
fn unwrap_shell(command: &str) -> Option<String> {
    let mut words = command.split_whitespace();
    let program = words.next()?.trim_matches(|c| c == '"' || c == '\'').rsplit(['/', '\\']).next()?.to_ascii_lowercase();
    let program = program.strip_suffix(".exe").unwrap_or(&program);
    let run_flags: &[&str] = match program {
        "bash" | "sh" | "zsh" | "dash" | "fish" => &["-c", "-lc", "-ic", "-cl", "-ci"],
        "powershell" | "pwsh" => &["-command", "-c"],
        "cmd" => &["/c", "/k"],
        _ => return None,
    };
    let rest: Vec<&str> = words.collect();
    let at = rest.iter().position(|w| run_flags.contains(&w.to_ascii_lowercase().as_str()))?;
    let inner = rest[at + 1..].join(" ");
    let inner = inner.trim();
    let inner = ['"', '\''].iter().find_map(|q| inner.strip_prefix(*q).and_then(|s| s.strip_suffix(*q))).unwrap_or(inner);
    Some(inner.to_string())
}

/// Whether a prompt opens by pushing back on the last answer ("no, that's wrong", "undo that").
/// A rough cue, not a judgment: it counts how often a routed answer got a correction next.
pub fn is_correction(prompt: &str) -> bool {
    let t = prompt.trim().to_lowercase();
    if NOT_CORRECTIONS.iter().any(|p| starts_with_word(&t, p)) {
        return false;
    }
    CORRECTION_CUES.iter().any(|p| starts_with_word(&t, p))
}

const CORRECTION_CUES: &[&str] = &[
    "no", "nope", "wrong", "undo", "revert", "try again", "not that", "not what", "that's not", "that is not", "that's wrong",
    "that is wrong", "that didn't", "that did not", "that doesn't", "that does not", "that broke", "you broke", "still broken", "still failing", "still wrong",
];
const NOT_CORRECTIONS: &[&str] = &["no problem", "no need", "no worries", "no rush", "no thanks", "no, thanks"];

/// `t` starts with the word `p`: followed by a space, punctuation or the end, not by more letters.
fn starts_with_word(t: &str, p: &str) -> bool {
    t.strip_prefix(p).is_some_and(|rest| !rest.chars().next().is_some_and(|c| c.is_alphanumeric()))
}

/// What the next prompt said about a routed turn: `{"id": <decision>, "followup": {"corrected": bool}}`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Followup {
    pub corrected: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FollowupRow {
    pub id: String,
    pub followup: Followup,
}

/// The followup row for the prompt that came after the turn routed as `prev_id`.
/// The followup row for a prompt that pushes back on the turn before it, or nothing. Only
/// corrections are logged, so the file holds no row for an ordinary follow-up.
pub fn correction_row(prev_id: &str, prompt: &str) -> Option<FollowupRow> {
    is_correction(prompt).then(|| followup_row(prev_id, prompt))
}

pub fn followup_row(prev_id: &str, prompt: &str) -> FollowupRow {
    FollowupRow { id: prev_id.into(), followup: Followup { corrected: is_correction(prompt) } }
}

pub fn save_feedback(id: &str, direction: &str) -> anyhow::Result<()> {
    anyhow::ensure!(matches!(direction, "higher" | "lower"), "Invalid route feedback");
    append(&log_path(), &serde_json::json!({"id": id, "feedback": direction}).to_string())?;
    Ok(())
}

/// Appends one line to `path`, rotating first when the file is too big.
pub fn append(path: &Path, line: &str) -> std::io::Result<()> {
    append_with_limit(path, line, ROTATE_BYTES)
}

fn append_with_limit(path: &Path, line: &str, limit: u64) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if std::fs::metadata(path).map(|m| m.len() >= limit).unwrap_or(false) {
        rotate(path)?;
    }
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(f, "{line}")
}

/// Renames the full file to `decisions-<stamp>.jsonl` and drops the oldest rotated files beyond
/// `KEEP_FILES`. The stamp has microseconds, so two rotations in a row don't collide.
fn rotate(path: &Path) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("decisions").to_string();
    let stamp = jiff::Zoned::now().strftime("%Y%m%d-%H%M%S-%f").to_string();
    std::fs::rename(path, dir.join(format!("{stem}-{stamp}.jsonl")))?;
    let prefix = format!("{stem}-");
    let mut rotated: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".jsonl")))
        .collect();
    rotated.sort();
    let excess = rotated.len().saturating_sub(KEEP_FILES);
    for old in rotated.into_iter().take(excess) {
        let _ = std::fs::remove_file(old);
    }
    Ok(())
}

/// One decision with the rows that were written about it afterwards.
#[derive(Debug, Clone, PartialEq)]
pub struct Joined {
    pub decision: serde_json::Value,
    pub outcome: Option<serde_json::Value>,
    pub followup: Option<serde_json::Value>,
}

/// Joins outcome and followup rows to their decision rows by id. Input is the raw lines, in any
/// order. Rows that point at no decision are dropped, and a decision with several outcomes (or
/// followups) keeps the last one. Lines that don't parse are skipped.
pub fn merge<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<Joined> {
    let mut decisions: Vec<(String, serde_json::Value)> = vec![];
    let mut outcomes: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    let mut followups: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    let mut feedback = BTreeMap::new();
    for line in lines {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let Some(id) = v.get("id").and_then(|i| i.as_str()).map(String::from) else { continue };
        if let Some(o) = v.get("outcome") {
            outcomes.insert(id, o.clone());
        } else if let Some(f) = v.get("followup") {
            followups.insert(id, f.clone());
        } else if let Some(direction) = v.get("feedback").and_then(|v| v.as_str()) {
            feedback.insert(id, direction.to_owned());
        } else {
            decisions.push((id, v));
        }
    }
    decisions
        .into_iter()
        .map(|(id, mut decision)| {
            if let Some(direction) = feedback.get(&id) { decision["feedback"] = direction.clone().into(); }
            Joined {
            outcome: outcomes.get(&id).cloned(),
            followup: followups.get(&id).cloned(),
            decision,
        }})
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Entry;

    #[test]
    fn test_commands_are_recognised_through_shell_wrappers() {
        for c in [
            "cargo test", "npm test -- --watch=false", "FOO=1 cargo test --lib", "cd src-tauri && cargo test", "pytest -q",
            r#"bash -lc "cargo test""#, "sh -c 'npm test'", r#"bash -lc "cd app && go test ./...""#,
            r#"powershell -NoProfile -Command "cargo test""#, "pwsh -c npm test", "cmd /c npm test", r"C:\Windows\System32\cmd.exe /c cargo test",
        ] {
            assert!(command_runs_tests(c, 0), "{c}");
        }
        for c in ["cargo build", "ls tests", r#"bash -lc "cargo build""#, "echo cargo test", "cmd /c dir", "npm install", ""] {
            assert!(!command_runs_tests(c, 0), "{c}");
        }
        assert!(is_test_command(&serde_json::json!({"command": "bash -lc \"cargo test\""})));
    }

    fn decision_value(log_id: Option<&str>) -> Decision {
        serde_json::from_value(serde_json::json!({
            "axes": {},
            "level": "strong",
            "effort": "medium",
            "model": "sonnet",
            "alias": "sonnet",
            "provider": "claude",
            "why": "test",
            "source": "judge",
            "elapsed_ms": 5,
            "log_id": log_id,
        }))
        .unwrap()
    }

    fn route(log_id: Option<&str>) -> Entry {
        Entry::Route { decision: decision_value(log_id), account: None }
    }

    fn tool_use() -> Entry {
        Entry::ToolUse { id: "t".into(), name: "Read".into(), input: serde_json::Value::Null, subagent: false }
    }

    fn tool_result(is_error: bool) -> Entry {
        Entry::ToolResult { tool_use_id: "t".into(), content: String::new(), is_error }
    }

    fn turn_done(input: u64, output: u64) -> Entry {
        Entry::TurnDone { cost_usd: 0.0, input_tokens: input, output_tokens: output, account: None }
    }

    fn decision(id: &str) -> DecisionRow {
        DecisionRow {
            id: id.into(),
            session: "s1".into(),
            ts: 1_765_300_000,
            prompt_hash: prompt_hash("fix the parser"),
            prompt_chars: 15,
            history_msgs: 2,
            attached: 0,
            mode: "auto".into(),
            judged: true,
            task: None,
            judge_model: Some("zen/deepseek-v4.1-flash-free".into()),
            judge_error: None,
            judge_ms: 812,
            judged_level: "strong".into(),
            judged_effort: "high".into(),
            level: "strong".into(),
            effort: "medium".into(),
            model: "sonnet".into(),
            source: "judge".into(),
            sticky: false,
            fallbacks: vec!["haiku".into()],
            prompt_version: "sha256:abc".into(),
        }
    }

    fn outcome(id: &str) -> OutcomeRow {
        OutcomeRow {
            id: id.into(),
            outcome: Outcome { end: "done".into(), tool_calls: 12, tool_errors: 1, fallbacks_used: 0, test_commands: 0, test_failures: 0, elapsed_ms: 94_000, input_tokens: 18_200, output_tokens: 940 },
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("routee-log-{name}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_decision_row_has_the_documented_fields_and_no_prompt_text() {
        let v = serde_json::to_value(decision("d1")).unwrap();
        for key in [
            "id", "session", "ts", "prompt_hash", "prompt_chars", "history_msgs", "attached", "mode", "judged", "judge_model", "judge_error",
            "judge_ms", "judged_level", "judged_effort", "level", "effort", "model", "source", "sticky", "fallbacks", "prompt_version",
        ] {
            assert!(v.get(key).is_some(), "missing {key}");
        }
        assert!(!v.to_string().contains("fix the parser"), "the prompt text must not be logged");
    }

    fn inputs<'a>(prompt: &'a str, attached: usize) -> DecisionInputs<'a> {
        DecisionInputs {
            id: "d1".into(),
            session: "s1",
            ts: 1_765_300_000,
            prompt,
            history_msgs: 4,
            attached,
            mode: "auto",
            judge_ms: 700,
            judged_pick: (Level::Frontier, Effort::Xhigh),
            sticky: true,
            prompt_version: "sha256:v".into(),
        }
    }

    #[test]
    fn decision_row_takes_the_attached_count_and_the_judged_and_routed_picks() {
        let mut d = decision_value(None);
        d.judged_by = Some("haiku".into());
        d.fallbacks = vec!["sonnet".into()];
        let row = decision_row(&d, inputs("fix the parser", 3));
        assert_eq!(row.attached, 3);
        assert_eq!((row.judged_level.as_str(), row.judged_effort.as_str()), ("frontier", "xhigh"));
        assert_eq!((row.level.as_str(), row.effort.as_str()), ("strong", "medium"));
        assert!(row.judged && row.sticky);
        assert_eq!(row.judge_model.as_deref(), Some("haiku"));
        assert_eq!(row.fallbacks, vec!["sonnet".to_string()]);
        assert_eq!(row.prompt_hash, prompt_hash("fix the parser"));
        assert_eq!(row.prompt_chars, 14);
        assert_eq!(row.prompt_version, "sha256:v");
        assert_eq!(row.source, "judge");
    }

    #[test]
    fn decision_row_of_an_unjudged_route_says_so() {
        let d = decision_value(None);
        let row = decision_row(&d, inputs("hi", 0));
        assert!(!row.judged);
        assert!(row.judge_model.is_none());
        assert_eq!(row.attached, 0);
    }

    #[test]
    fn an_outcome_row_has_the_documented_fields() {
        let v = serde_json::to_value(outcome("d1")).unwrap();
        assert_eq!(v["id"], "d1");
        for key in ["end", "tool_calls", "tool_errors", "fallbacks_used", "elapsed_ms", "input_tokens", "output_tokens"] {
            assert!(v["outcome"].get(key).is_some(), "missing outcome.{key}");
        }
    }

    #[test]
    fn outcome_row_counts_the_turn_and_points_at_its_last_route() {
        let entries = vec![
            route(Some("d1")),
            tool_use(),
            tool_result(false),
            tool_use(),
            tool_result(true),
            turn_done(100, 20),
            route(Some("d2")),
            turn_done(50, 5),
        ];
        let row = outcome_row(&entries, "done", 1234).unwrap();
        assert_eq!(row.id, "d2");
        assert_eq!(row.outcome.tool_calls, 2);
        assert_eq!(row.outcome.tool_errors, 1);
        assert_eq!(row.outcome.fallbacks_used, 1, "two routes in one turn is one fallback");
        assert_eq!((row.outcome.input_tokens, row.outcome.output_tokens), (150, 25));
        assert_eq!((row.outcome.end.as_str(), row.outcome.elapsed_ms), ("done", 1234));
    }

    #[test]
    fn outcome_row_skips_routes_that_have_no_log_id_and_turns_with_no_route() {
        let entries = vec![route(Some("d1")), route(None), tool_use()];
        assert_eq!(outcome_row(&entries, "stopped", 1).unwrap().id, "d1");
        assert!(outcome_row(&[Entry::Notice { level: "dim".into(), text: "hi".into() }], "done", 1).is_none());
        assert!(outcome_row(&[route(None)], "done", 1).is_none(), "an unlogged route has nothing to join to");
    }

    #[test]
    fn last_log_id_is_the_newest_logged_route() {
        assert_eq!(last_log_id(&[route(Some("a")), route(Some("b")), route(None)]).as_deref(), Some("b"));
        assert_eq!(last_log_id(&[]), None);
    }

    #[test]
    fn corrections_are_pushback_at_the_start_of_a_prompt() {
        for p in [
            "no, that's wrong",
            "Nope, use the other file",
            "undo that",
            "that broke the build",
            "Try again with the parser",
            "not that file, the other one",
            "still broken after your change",
        ] {
            assert!(is_correction(p), "should read as a correction: {p}");
        }
    }

    #[test]
    fn ordinary_follow_ups_are_not_corrections() {
        for p in [
            "add a test for the parser",
            "no problem, thanks",
            "no need to change the docs",
            "notes on the parser please",
            "now also add docs",
            "can you explain why that works",
            "",
        ] {
            assert!(!is_correction(p), "should not read as a correction: {p}");
        }
    }

    #[test]
    fn followup_row_is_keyed_to_the_decision_it_follows() {
        let v = serde_json::to_value(followup_row("d1", "no, that's wrong")).unwrap();
        assert_eq!(v, serde_json::json!({"id": "d1", "followup": {"corrected": true}}));
        let v = serde_json::to_value(followup_row("d1", "now add docs")).unwrap();
        assert_eq!(v["followup"]["corrected"], false);
    }

    #[test]
    fn only_corrections_get_a_followup_row() {
        assert!(correction_row("d1", "no, that's wrong").is_some());
        assert!(correction_row("d1", "now add docs").is_none(), "an ordinary follow-up writes nothing");
    }

    #[test]
    fn prompt_hash_is_stable_and_hides_the_text() {
        let h = prompt_hash("fix the parser");
        assert_eq!(h, prompt_hash("fix the parser"));
        assert_ne!(h, prompt_hash("fix the parser!"));
        assert!(h.starts_with("sha256:") && h.len() == "sha256:".len() + 64);
        assert!(!h.contains("parser"));
    }

    #[test]
    fn append_writes_one_line_per_row() {
        let dir = scratch("append");
        let path = dir.join("decisions.jsonl");
        append(&path, &serde_json::to_string(&decision("d1")).unwrap()).unwrap();
        append(&path, &serde_json::to_string(&outcome("d1")).unwrap()).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_file_rotates_past_the_limit_and_keeps_the_newest_files() {
        let dir = scratch("rotate");
        let path = dir.join("decisions.jsonl");
        for i in 0..(KEEP_FILES + 3) {
            append_with_limit(&path, &format!("{{\"id\":\"{i}\"}}"), 1).unwrap();
        }
        let rotated = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with("decisions-"))
            .count();
        assert_eq!(rotated, KEEP_FILES, "older rotated files are dropped");
        assert!(path.exists(), "the live file is recreated");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn merge_joins_each_outcome_to_its_decision_by_id() {
        let d1 = serde_json::to_string(&decision("d1")).unwrap();
        let d2 = serde_json::to_string(&decision("d2")).unwrap();
        let o1 = serde_json::to_string(&outcome("d1")).unwrap();
        let orphan = serde_json::to_string(&outcome("nope")).unwrap();
        let lines = [d1.as_str(), o1.as_str(), d2.as_str(), orphan.as_str(), "not json", "{\"no\":\"id\"}"];
        let merged = merge(lines.into_iter());
        assert_eq!(merged.len(), 2, "orphan outcomes and bad lines are dropped");
        assert_eq!(merged[0].decision["id"], "d1");
        assert_eq!(merged[0].outcome.as_ref().unwrap()["end"], "done");
        assert_eq!(merged[1].decision["id"], "d2");
        assert!(merged[1].outcome.is_none(), "a decision with no outcome yet has none");
    }

    #[test]
    fn merge_keeps_the_last_outcome_for_a_decision() {
        let d = serde_json::to_string(&decision("d1")).unwrap();
        let first = serde_json::to_string(&outcome("d1")).unwrap();
        let mut second = outcome("d1");
        second.outcome.end = "error".into();
        let second = serde_json::to_string(&second).unwrap();
        let merged = merge([d.as_str(), first.as_str(), second.as_str()].into_iter());
        assert_eq!(merged[0].outcome.as_ref().unwrap()["end"], "error");
    }

    #[test]
    fn merge_joins_followups_and_never_counts_them_as_decisions() {
        let d = serde_json::to_string(&decision("d1")).unwrap();
        let f = serde_json::to_string(&followup_row("d1", "no, that's wrong")).unwrap();
        let o = serde_json::to_string(&outcome("d1")).unwrap();
        let orphan = serde_json::to_string(&followup_row("gone", "no")).unwrap();
        let merged = merge([d.as_str(), f.as_str(), orphan.as_str(), o.as_str()].into_iter());
        assert_eq!(merged.len(), 1, "followups without a decision are dropped");
        assert_eq!(merged[0].decision["id"], "d1");
        assert!(merged[0].decision.get("followup").is_none());
        assert_eq!(merged[0].followup.as_ref().unwrap()["corrected"], true);
        assert_eq!(merged[0].outcome.as_ref().unwrap()["end"], "done");
    }

    /// The golden set is checked in, so its shape is checked here: ids unique, bands use real level
    /// and effort names, and no case is empty.
    #[test]
    fn the_golden_set_is_well_formed() {
        let text = include_str!("../../tests/judge/golden.jsonl");
        let levels = ["light", "mid", "strong", "frontier"];
        let efforts = ["low", "medium", "high", "xhigh", "max"];
        let mut ids = std::collections::HashSet::new();
        let mut n = 0;
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            n += 1;
            let v: serde_json::Value = serde_json::from_str(line).unwrap_or_else(|e| panic!("bad JSON line {n}: {e}"));
            let id = v["id"].as_str().unwrap_or_else(|| panic!("case {n} has no id"));
            assert!(ids.insert(id.to_string()), "duplicate id {id}");
            assert!(!v["prompt"].as_str().unwrap_or("").trim().is_empty(), "{id} has no prompt");
            for (key, valid) in [("level", &levels[..]), ("effort", &efforts[..])] {
                let band = v["expect"][key].as_array().unwrap_or_else(|| panic!("{id} has no expect.{key}"));
                assert!(!band.is_empty(), "{id} has an empty {key} band");
                for name in band {
                    let name = name.as_str().unwrap_or_else(|| panic!("{id}: {key} band entry is not text"));
                    assert!(valid.contains(&name), "{id}: unknown {key} {name}");
                }
            }
        }
        assert!(n >= 49, "expected at least 49 cases, found {n}");
    }
}
