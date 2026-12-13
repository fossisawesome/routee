//! Judge accuracy figures from the route log (audit 7.5): per judge model and per judge prompt
//! version, how often it failed, how slow it was, how often its pick was changed afterwards
//! (tempering, stickiness) and how often the user pushed back on the answer. Read-only.

use crate::router_log::Joined;
use serde::Serialize;
use std::collections::BTreeMap;

/// One row of the dashboard: all the decisions made by one judge model, or under one prompt version.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Row {
    pub key: String,
    pub decisions: u32,
    /// Decisions whose judge gave an answer.
    pub judged: u32,
    /// Decisions where the judge was asked and failed.
    pub judge_errors: u32,
    pub avg_judge_ms: u64,
    /// The routed level differs from the judge's: tempering or an override changed it.
    pub level_changed: u32,
    /// Of those, the routed level was higher / lower than the judge's.
    pub raised: u32,
    pub lowered: u32,
    pub sticky: u32,
    /// Turns with an outcome row, and how they ended.
    pub with_outcome: u32,
    pub done: u32,
    pub tool_calls: u32,
    pub tool_errors: u32,
    /// The next prompt pushed back on the answer.
    pub corrected: u32,
    pub voted_higher: u32,
    pub voted_lower: u32,
    pub test_commands: u32,
    pub test_failures: u32,
}

fn rank(level: &str) -> i32 {
    match level {
        "light" => 0,
        "mid" => 1,
        "strong" => 2,
        "frontier" => 3,
        _ => -1,
    }
}

#[derive(Default)]
struct Acc {
    row: Row,
    ms_sum: u64,
    ms_n: u32,
}

fn add(acc: &mut Acc, j: &Joined) {
    let d = &j.decision;
    let s = |k: &str| d.get(k).and_then(|v| v.as_str()).unwrap_or("");
    let r = &mut acc.row;
    r.decisions += 1;
    r.voted_higher += u32::from(s("feedback") == "higher");
    r.voted_lower += u32::from(s("feedback") == "lower");
    if d.get("judged").and_then(|v| v.as_bool()).unwrap_or(false) {
        r.judged += 1;
        acc.ms_sum += d.get("judge_ms").and_then(|v| v.as_u64()).unwrap_or(0);
        acc.ms_n += 1;
    }
    if d.get("judge_error").is_some_and(|e| !e.is_null()) {
        r.judge_errors += 1;
    }
    let (judged_level, level) = (rank(s("judged_level")), rank(s("level")));
    if judged_level >= 0 && level >= 0 && judged_level != level {
        r.level_changed += 1;
        if level > judged_level {
            r.raised += 1;
        } else {
            r.lowered += 1;
        }
    }
    if d.get("sticky").and_then(|v| v.as_bool()).unwrap_or(false) {
        r.sticky += 1;
    }
    if let Some(o) = &j.outcome {
        r.with_outcome += 1;
        r.test_commands += o.get("test_commands").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        r.test_failures += o.get("test_failures").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        if o.get("end").and_then(|v| v.as_str()) == Some("done") {
            r.done += 1;
        }
        r.tool_calls += o.get("tool_calls").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        r.tool_errors += o.get("tool_errors").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    }
    if j.followup.as_ref().and_then(|f| f.get("corrected")).and_then(|v| v.as_bool()).unwrap_or(false) {
        r.corrected += 1;
    }
}

fn finish(groups: BTreeMap<String, Acc>) -> Vec<Row> {
    let mut rows: Vec<Row> = groups
        .into_iter()
        .map(|(key, mut a)| {
            a.row.key = key;
            a.row.avg_judge_ms = if a.ms_n > 0 { a.ms_sum / a.ms_n as u64 } else { 0 };
            a.row
        })
        .collect();
    rows.sort_by(|a, b| b.decisions.cmp(&a.decisions).then(a.key.cmp(&b.key)));
    rows
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Stats {
    /// By the judge model that answered ("none" when no judge ran).
    pub by_judge: Vec<Row>,
    /// By the judge prompt version (a hash prefix), so a prompt change can be compared.
    pub by_prompt: Vec<Row>,
    /// By the model the turn was routed to.
    pub by_model: Vec<Row>,
    pub by_task: Vec<Row>,
}

pub fn stats(rows: &[Joined]) -> Stats {
    let (mut judge, mut prompt, mut model): (BTreeMap<String, Acc>, BTreeMap<String, Acc>, BTreeMap<String, Acc>) = Default::default();
    let mut task = BTreeMap::new();
    for j in rows {
        let d = &j.decision;
        let jm = d.get("judge_model").and_then(|v| v.as_str()).unwrap_or("none").to_string();
        let pv = d.get("prompt_version").and_then(|v| v.as_str()).unwrap_or("").trim_start_matches("sha256:").chars().take(8).collect::<String>();
        let m = d.get("model").and_then(|v| v.as_str()).unwrap_or("?").to_string();
        add(judge.entry(jm).or_default(), j);
        add(prompt.entry(if pv.is_empty() { "unknown".into() } else { pv }).or_default(), j);
        add(model.entry(m).or_default(), j);
        add(task.entry(d.get("task").and_then(|t| t.as_str()).unwrap_or("unclassified").to_string()).or_default(), j);
    }
    Stats { by_judge: finish(judge), by_prompt: finish(prompt), by_model: finish(model), by_task: finish(task) }
}

/// The route log as JSON lines for export: each decision with its outcome and follow-up, for one
/// model or (empty `model`) all of them.
pub fn export_text(rows: &[Joined], model: &str) -> String {
    rows.iter()
        .filter(|r| model.is_empty() || r.decision["model"] == model)
        .map(|r| serde_json::json!({"decision": r.decision, "outcome": r.outcome, "followup": r.followup}).to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Reads the live log and its rotated files, oldest first, and computes the figures.
pub fn load() -> Stats { stats(&load_rows()) }

pub fn load_rows() -> Vec<Joined> {
    let path = crate::router_log::log_path();
    let dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("decisions-") && n.ends_with(".jsonl")))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    files.push(path);
    let text: String = files.iter().filter_map(|f| std::fs::read_to_string(f).ok()).collect::<Vec<_>>().join("\n");
    crate::router_log::merge(text.lines())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn joined(decision: serde_json::Value, outcome: Option<serde_json::Value>, followup: Option<serde_json::Value>) -> Joined {
        Joined { decision, outcome, followup }
    }

    fn d(model: &str, judged_level: &str, level: &str, ms: u64) -> serde_json::Value {
        json!({"id": "x", "judged": true, "judge_model": model, "judge_ms": ms, "judged_level": judged_level, "level": level, "sticky": false, "model": "sonnet", "prompt_version": "sha256:abcdef0123456789"})
    }

    #[test]
    fn rows_group_by_judge_and_average_latency_over_judged_calls() {
        let s = stats(&[joined(d("haiku", "mid", "mid", 1000), None, None), joined(d("haiku", "mid", "mid", 3000), None, None), joined(d("opencode/x", "mid", "mid", 500), None, None)]);
        assert_eq!(s.by_judge.len(), 2);
        assert_eq!((s.by_judge[0].key.as_str(), s.by_judge[0].decisions, s.by_judge[0].avg_judge_ms), ("haiku", 2, 2000));
        assert_eq!(s.by_prompt.len(), 1);
        assert_eq!(s.by_prompt[0].key, "abcdef01", "a short version tag");
    }

    #[test]
    fn a_changed_level_is_counted_as_raised_or_lowered() {
        let s = stats(&[joined(d("h", "frontier", "strong", 1), None, None), joined(d("h", "mid", "strong", 1), None, None), joined(d("h", "mid", "mid", 1), None, None)]);
        let r = &s.by_judge[0];
        assert_eq!((r.level_changed, r.lowered, r.raised), (2, 1, 1));
    }

    #[test]
    fn outcomes_and_corrections_are_counted_and_a_failed_judge_is_an_error() {
        let ok = joined(d("h", "mid", "mid", 1), Some(json!({"end": "done", "tool_calls": 4, "tool_errors": 1})), Some(json!({"corrected": true})));
        let err = joined(json!({"id": "y", "judged": false, "judge_error": "timeout", "level": "strong", "judged_level": "strong", "model": "sonnet"}), Some(json!({"end": "error", "tool_calls": 0, "tool_errors": 0})), None);
        let s = stats(&[ok, err]);
        let none = s.by_judge.iter().find(|r| r.key == "none").unwrap();
        assert_eq!((none.judge_errors, none.judged, none.done, none.with_outcome), (1, 0, 0, 1));
        let h = s.by_judge.iter().find(|r| r.key == "h").unwrap();
        assert_eq!((h.done, h.tool_calls, h.tool_errors, h.corrected), (1, 4, 1, 1));
    }

    #[test]
    fn votes_and_test_runs_are_counted_from_the_joined_log() {
        let lines = [
            r#"{"id":"a","judged":true,"judge_model":"h","level":"mid","judged_level":"mid","model":"sonnet"}"#,
            r#"{"id":"b","judged":true,"judge_model":"h","level":"mid","judged_level":"mid","model":"sonnet"}"#,
            r#"{"id":"c","judged":true,"judge_model":"h","level":"mid","judged_level":"mid","model":"sonnet"}"#,
            r#"{"id":"a","feedback":"higher"}"#,
            r#"{"id":"b","feedback":"lower"}"#,
            r#"{"id":"b","feedback":"higher"}"#,
            r#"{"id":"zzz","feedback":"lower"}"#,
            r#"{"id":"a","outcome":{"end":"done","test_commands":3,"test_failures":1}}"#,
            r#"{"id":"c","outcome":{"end":"done","test_commands":2,"test_failures":0}}"#,
        ];
        let s = stats(&crate::router_log::merge(lines.into_iter()));
        let r = &s.by_judge[0];
        assert_eq!((r.decisions, r.voted_higher, r.voted_lower), (3, 2, 0), "the last vote on a decision stands; a vote for nothing is dropped");
        assert_eq!((r.test_commands, r.test_failures), (5, 1));
    }

    #[test]
    fn the_export_holds_one_line_per_decision_of_the_chosen_model() {
        let rows = [joined(d("h", "mid", "mid", 1), Some(json!({"end": "done"})), None), joined(json!({"id": "y", "model": "opus"}), None, None)];
        assert_eq!(export_text(&rows, "").lines().count(), 2);
        let one = export_text(&rows, "opus");
        assert_eq!(one.lines().count(), 1);
        assert!(one.contains("\"decision\"") && one.contains("opus"));
        assert_eq!(export_text(&rows, "none"), "");
    }

    #[test]
    fn an_empty_log_gives_empty_tables() {
        assert_eq!(stats(&[]), Stats::default());
    }
}
