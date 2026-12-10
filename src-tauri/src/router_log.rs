//! The route log: one row per routing decision, and one outcome row per turn, in
//! `~/.routee/router/decisions.jsonl`. Observation only: nothing here changes a routing choice.
//!
//! Rows are appended. An outcome row carries the id of the decision it belongs to; `merge` joins
//! them. The file rotates when it passes `ROTATE_BYTES`, and the newest `KEEP_FILES` are kept.
//! Prompts are never stored, only their hash and length.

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
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct OutcomeRow {
    pub id: String,
    pub outcome: Outcome,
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

/// Joins outcome rows to their decision rows by id. Input is the raw lines, decisions and outcomes
/// mixed in any order. Outcomes with no decision are dropped, and a decision with several outcomes
/// keeps the last one. Lines that don't parse are skipped.
pub fn merge<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<(serde_json::Value, Option<serde_json::Value>)> {
    let mut decisions: Vec<(String, serde_json::Value)> = vec![];
    let mut outcomes: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    for line in lines {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let Some(id) = v.get("id").and_then(|i| i.as_str()).map(String::from) else { continue };
        if let Some(o) = v.get("outcome") {
            outcomes.insert(id, o.clone());
        } else {
            decisions.push((id, v));
        }
    }
    decisions
        .into_iter()
        .map(|(id, d)| {
            let o = outcomes.get(&id).cloned();
            (d, o)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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
            judge_model: Some("opencode/deepseek-v4.1-flash-free".into()),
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
            outcome: Outcome { end: "done".into(), tool_calls: 12, tool_errors: 1, fallbacks_used: 0, elapsed_ms: 94_000, input_tokens: 18_200, output_tokens: 940 },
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

    #[test]
    fn an_outcome_row_has_the_documented_fields() {
        let v = serde_json::to_value(outcome("d1")).unwrap();
        assert_eq!(v["id"], "d1");
        for key in ["end", "tool_calls", "tool_errors", "fallbacks_used", "elapsed_ms", "input_tokens", "output_tokens"] {
            assert!(v["outcome"].get(key).is_some(), "missing outcome.{key}");
        }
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
        assert_eq!(merged[0].0["id"], "d1");
        assert_eq!(merged[0].1.as_ref().unwrap()["end"], "done");
        assert_eq!(merged[1].0["id"], "d2");
        assert!(merged[1].1.is_none(), "a decision with no outcome yet has none");
    }

    #[test]
    fn merge_keeps_the_last_outcome_for_a_decision() {
        let d = serde_json::to_string(&decision("d1")).unwrap();
        let first = serde_json::to_string(&outcome("d1")).unwrap();
        let mut second = outcome("d1");
        second.outcome.end = "error".into();
        let second = serde_json::to_string(&second).unwrap();
        let merged = merge([d.as_str(), first.as_str(), second.as_str()].into_iter());
        assert_eq!(merged[0].1.as_ref().unwrap()["end"], "error");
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
        assert!(n >= 45, "expected at least 45 cases, found {n}");
    }
}
