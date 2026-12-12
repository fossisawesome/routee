//! Multiple-choice questions an agent asks the user (`ask_user_question`), and what it gets back.
//!
//! The desktop and the phone both answer through these rules, so a question is checked, shown
//! and resolved the same way wherever the user answers it, and every runner (routee's own loop,
//! Claude Code, Codex) hears the same answer:
//!
//! - `{"answers": {"<question>": "<label, label or typed text>"}}` when answered,
//! - `{"dismissed": true}` when the user closed it,
//! - `{"timed_out": true}` when nobody answered in time,
//! - `{"unavailable": true, "reason": "..."}` when no one could be asked (no window, no phone).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// The tool's name in routee's own loop and on routee's MCP server.
pub const TOOL: &str = "ask_user_question";
pub const MAX_QUESTIONS: usize = 4;
pub const MIN_OPTIONS: usize = 2;
pub const MAX_OPTIONS: usize = 4;
/// Longest chip text, in characters.
pub const MAX_HEADER: usize = 12;
/// Most words in an option's label.
pub const MAX_LABEL_WORDS: usize = 5;
/// Longest question, in characters, so it fits a phone screen.
pub const MAX_QUESTION: usize = 400;
/// Longest option description, in characters.
pub const MAX_DESCRIPTION: usize = 200;
/// Longest typed answer kept, in characters.
pub const MAX_TEXT: usize = 2000;
/// Why a question goes unasked when nobody is there.
pub const NO_USER: &str = "no user connected";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionOption {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub question: String,
    pub header: String,
    pub options: Vec<QuestionOption>,
    /// More than one option may be picked. False: they exclude each other.
    #[serde(rename = "multiSelect", default)]
    pub multi_select: bool,
}

/// What the user did with one question: options picked (by label) and anything typed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    #[serde(default)]
    pub selected: Vec<String>,
    #[serde(default)]
    pub text: String,
}

/// How a question ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Question text → the answer.
    Answered(BTreeMap<String, String>),
    Dismissed,
    TimedOut,
    Unavailable(String),
}

impl Outcome {
    /// What the agent gets back, the same for every runner.
    pub fn to_json(&self) -> Value {
        match self {
            Outcome::Answered(a) => json!({ "answers": a }),
            Outcome::Dismissed => json!({ "dismissed": true }),
            Outcome::TimedOut => json!({ "timed_out": true }),
            Outcome::Unavailable(why) => json!({ "unavailable": true, "reason": why }),
        }
    }
}

/// The JSON schema of the tool's input, for the model.
pub fn input_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "questions": {
                "type": "array",
                "minItems": 1,
                "maxItems": MAX_QUESTIONS,
                "items": {
                    "type": "object",
                    "properties": {
                        "question": {"type": "string", "description": "The full question, one sentence ending in \"?\"."},
                        "header": {"type": "string", "maxLength": MAX_HEADER, "description": "A short label shown as a chip, at most 12 characters."},
                        "options": {
                            "type": "array",
                            "minItems": MIN_OPTIONS,
                            "maxItems": MAX_OPTIONS,
                            "items": {
                                "type": "object",
                                "properties": {
                                    "label": {"type": "string", "description": "1 to 5 words."},
                                    "description": {"type": "string", "description": "One short line on what picking it means."}
                                },
                                "required": ["label"]
                            }
                        },
                        "multiSelect": {"type": "boolean", "description": "True when several options may be picked together."}
                    },
                    "required": ["question", "header", "options", "multiSelect"]
                }
            }
        },
        "required": ["questions"]
    })
}

pub const DESCRIPTION: &str = "Ask the user one to four multiple-choice questions when you need a decision only they can make \
(a choice between approaches, a preference, missing requirements). The user can always type their own answer instead. \
Returns {\"answers\": {question: label(s) or typed text}}; multi-select labels are comma-joined. Returns {\"dismissed\": true} \
if they close it, {\"timed_out\": true} if they don't answer in time, or {\"unavailable\": true} when no one can be asked: \
then pick a sensible default and say so, or stop. Don't ask what you can find out yourself.";

fn words(s: &str) -> usize {
    s.split_whitespace().count()
}

/// The questions in a tool call, checked against the contract. The error says what to fix.
pub fn parse(input: &Value) -> Result<Vec<Question>, String> {
    let list = input.get("questions").ok_or("`questions` is required")?;
    let mut qs: Vec<Question> = serde_json::from_value(list.clone()).map_err(|e| format!("`questions` is malformed: {e}"))?;
    if qs.is_empty() || qs.len() > MAX_QUESTIONS {
        return Err(format!("ask 1 to {MAX_QUESTIONS} questions, not {}", qs.len()));
    }
    for q in &mut qs {
        q.question = q.question.trim().to_string();
        q.header = q.header.trim().to_string();
        let name = if q.question.is_empty() { "a question" } else { q.question.as_str() };
        if q.question.is_empty() || !q.question.ends_with('?') {
            return Err(format!("{name}: a question must be a full sentence ending in \"?\""));
        }
        if q.question.chars().count() > MAX_QUESTION {
            return Err(format!("{name}: keep the question under {MAX_QUESTION} characters"));
        }
        if q.header.is_empty() || q.header.chars().count() > MAX_HEADER {
            return Err(format!("{name}: `header` must be 1 to {MAX_HEADER} characters (\"{}\" has {})", q.header, q.header.chars().count()));
        }
        if q.options.len() < MIN_OPTIONS || q.options.len() > MAX_OPTIONS {
            return Err(format!("{name}: give {MIN_OPTIONS} to {MAX_OPTIONS} options, not {}", q.options.len()));
        }
        for o in &mut q.options {
            o.label = o.label.trim().to_string();
            o.description = o.description.as_ref().map(|d| d.trim().to_string()).filter(|d| !d.is_empty());
            let n = words(&o.label);
            if n == 0 || n > MAX_LABEL_WORDS {
                return Err(format!("{name}: option labels are 1 to {MAX_LABEL_WORDS} words (\"{}\")", o.label));
            }
            if let Some(d) = &o.description {
                if d.contains('\n') || d.chars().count() > MAX_DESCRIPTION {
                    return Err(format!("{name}: the description of \"{}\" must be one short line", o.label));
                }
            }
        }
        let mut labels: Vec<String> = q.options.iter().map(|o| o.label.to_lowercase()).collect();
        labels.sort();
        labels.dedup();
        if labels.len() != q.options.len() {
            return Err(format!("{name}: two options have the same label"));
        }
    }
    let mut texts: Vec<&str> = qs.iter().map(|q| q.question.as_str()).collect();
    texts.sort();
    texts.dedup();
    if texts.len() != qs.len() {
        return Err("two questions are the same; answers are keyed by the question text".into());
    }
    Ok(qs)
}

/// The answer to one question, or None when it has none yet. Picked labels come in the
/// question's own order. Typed text is kept as typed (only the ends trimmed): for a
/// single-choice question it replaces the pick, for a multiple-choice one it comes last.
pub fn answer_text(q: &Question, r: &Reply) -> Result<Option<String>, String> {
    for s in &r.selected {
        if !q.options.iter().any(|o| &o.label == s) {
            return Err(format!("\"{s}\" isn't an option of \"{}\"", q.question));
        }
    }
    if !q.multi_select && r.selected.len() > 1 {
        return Err(format!("\"{}\" takes one answer", q.question));
    }
    let text: String = r.text.trim().chars().take(MAX_TEXT).collect();
    if !q.multi_select && !text.is_empty() {
        return Ok(Some(text));
    }
    let mut parts: Vec<String> = q.options.iter().filter(|o| r.selected.contains(&o.label)).map(|o| o.label.clone()).collect();
    if !text.is_empty() {
        parts.push(text);
    }
    Ok((!parts.is_empty()).then(|| parts.join(", ")))
}

/// Every question's answer, or why the replies can't be taken (one per question, each answered).
pub fn resolve(qs: &[Question], replies: &[Reply]) -> Result<BTreeMap<String, String>, String> {
    if replies.len() != qs.len() {
        return Err(format!("expected {} answers, got {}", qs.len(), replies.len()));
    }
    let mut out = BTreeMap::new();
    for (q, r) in qs.iter().zip(replies) {
        let a = answer_text(q, r)?.ok_or_else(|| format!("\"{}\" has no answer", q.question))?;
        out.insert(q.question.clone(), a);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> Value {
        json!({"questions": [
            {"question": "Which database should we use?", "header": "Database", "multiSelect": false, "options": [
                {"label": "Postgres", "description": "Relational, already in the stack"},
                {"label": "SQLite"}
            ]},
            {"question": "Which platforms matter?", "header": "Platforms", "multiSelect": true, "options": [
                {"label": "Windows"}, {"label": "macOS"}, {"label": "Linux"}
            ]}
        ]})
    }

    #[test]
    fn a_good_call_parses_and_round_trips() {
        let qs = parse(&input()).unwrap();
        assert_eq!(qs.len(), 2);
        assert!(qs[1].multi_select);
        assert_eq!(qs[0].options[1].description, None);
        let back = serde_json::to_value(&qs).unwrap();
        assert_eq!(back[1]["multiSelect"], true);
        assert!(back[0]["options"][1].get("description").is_none());
        assert_eq!(parse(&json!({"questions": back})).unwrap(), qs);
    }

    #[test]
    fn calls_outside_the_contract_say_what_to_fix() {
        let bad = |f: &dyn Fn(&mut Value)| {
            let mut v = input();
            f(&mut v);
            parse(&v).unwrap_err()
        };
        assert!(bad(&|v| v["questions"] = json!([])).contains("1 to 4"));
        assert!(bad(&|v| { let q = v["questions"][0].clone(); v["questions"] = json!([q.clone(), q.clone(), q.clone(), q.clone(), q]); }).contains("1 to 4"));
        assert!(bad(&|v| v["questions"][0]["question"] = json!("Pick a database")).contains("ending in"));
        assert!(bad(&|v| v["questions"][0]["header"] = json!("Thirteen char")).contains("1 to 12"));
        assert!(bad(&|v| v["questions"][0]["options"] = json!([{"label": "Only"}])).contains("2 to 4"));
        assert!(bad(&|v| v["questions"][0]["options"][0]["label"] = json!("one two three four five six")).contains("1 to 5 words"));
        assert!(bad(&|v| v["questions"][0]["options"][0]["label"] = json!("  ")).contains("1 to 5 words"));
        assert!(bad(&|v| v["questions"][0]["options"][1]["label"] = json!("postgres")).contains("same label"));
        assert!(bad(&|v| v["questions"][0]["options"][0]["description"] = json!("two\nlines")).contains("one short line"));
        assert!(bad(&|v| v["questions"][1]["question"] = json!("Which database should we use?")).contains("same"));
        assert!(bad(&|v| v["questions"][0].as_object_mut().unwrap().remove("options").map(|_| ()).unwrap()).contains("malformed"));
        assert!(parse(&json!({})).unwrap_err().contains("required"));
    }

    #[test]
    fn single_choice_takes_a_pick_or_typed_text_verbatim() {
        let qs = parse(&input()).unwrap();
        let pick = Reply { selected: vec!["SQLite".into()], text: String::new() };
        assert_eq!(answer_text(&qs[0], &pick).unwrap().as_deref(), Some("SQLite"));
        // Typing overrides the pick, and is kept as typed.
        let typed = Reply { selected: vec!["SQLite".into()], text: "  DuckDB, embedded!  ".into() };
        assert_eq!(answer_text(&qs[0], &typed).unwrap().as_deref(), Some("DuckDB, embedded!"));
        assert_eq!(answer_text(&qs[0], &Reply::default()).unwrap(), None);
        let two = Reply { selected: vec!["SQLite".into(), "Postgres".into()], text: String::new() };
        assert!(answer_text(&qs[0], &two).is_err());
        let unknown = Reply { selected: vec!["Mongo".into()], text: String::new() };
        assert!(answer_text(&qs[0], &unknown).is_err());
    }

    #[test]
    fn multiple_choice_joins_labels_in_option_order_then_text() {
        let qs = parse(&input()).unwrap();
        let r = Reply { selected: vec!["Linux".into(), "Windows".into()], text: String::new() };
        assert_eq!(answer_text(&qs[1], &r).unwrap().as_deref(), Some("Windows, Linux"));
        let r = Reply { selected: vec!["macOS".into()], text: "FreeBSD".into() };
        assert_eq!(answer_text(&qs[1], &r).unwrap().as_deref(), Some("macOS, FreeBSD"));
    }

    #[test]
    fn every_question_needs_an_answer() {
        let qs = parse(&input()).unwrap();
        let one = Reply { selected: vec!["Postgres".into()], text: String::new() };
        let none = Reply::default();
        assert!(resolve(&qs, &[one.clone()]).unwrap_err().contains("expected 2"));
        assert!(resolve(&qs, &[one.clone(), none]).unwrap_err().contains("no answer"));
        let all = resolve(&qs, &[one, Reply { selected: vec!["macOS".into()], text: String::new() }]).unwrap();
        assert_eq!(
            Outcome::Answered(all).to_json(),
            json!({"answers": {"Which database should we use?": "Postgres", "Which platforms matter?": "macOS"}})
        );
    }

    #[test]
    fn every_ending_has_one_shape() {
        assert_eq!(Outcome::Dismissed.to_json(), json!({"dismissed": true}));
        assert_eq!(Outcome::TimedOut.to_json(), json!({"timed_out": true}));
        assert_eq!(Outcome::Unavailable(NO_USER.into()).to_json(), json!({"unavailable": true, "reason": "no user connected"}));
    }
}
