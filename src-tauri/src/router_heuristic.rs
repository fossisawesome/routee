//! A local, deterministic guess at a prompt's level and effort (audit 4.2). It is the baseline
//! used when the judge can't answer and the session has no earlier turn to inherit from; it
//! never replaces a judge's answer. Cues: code fences, stack traces, file paths, verbs and length.

use crate::router::{Effort, Level};

const EXPLAIN: &[&str] = &["what does", "what is", "explain", "why does", "why is", "how does", "what's", "show me", "list", "where is", "where's"];
const MECHANICAL: &[&str] = &["rename", "typo", "fix the import", "bump", "format", "reword", "change the text", "update the version"];
const WIDE: &[&str] = &["refactor", "migrate", "rewrite", "architecture", "redesign", "across the", "every ", "all the ", "whole ", "entire ", "overhaul"];
const CAREFUL: &[&str] = &["race", "deadlock", "concurren", "security", "auth", "vulnerab", "leak", "corrupt", "data loss", "migration", "encrypt", "intermittent", "flaky"];
const BUILD: &[&str] = &["add ", "implement", "build", "create", "support ", "fix", "debug", "make "];

fn has(t: &str, words: &[&str]) -> bool {
    words.iter().any(|w| t.contains(w))
}

/// Counts tokens that look like file paths or source file names.
fn paths(t: &str) -> usize {
    t.split_whitespace()
        .filter(|w| {
            let w = w.trim_matches(|c: char| !c.is_alphanumeric() && c != '/' && c != '.' && c != '_' && c != '-');
            (w.contains('/') && w.len() > 3) || [".rs", ".ts", ".svelte", ".py", ".kt", ".js", ".go", ".java", ".toml", ".css"].iter().any(|e| w.ends_with(e))
        })
        .count()
}

/// The guess, with a short reason. Score: a build verb (add, fix, make, …) is one step up, a
/// wide word two, an error or code paste one, several file paths one, a long prompt one; a score
/// of 0 is light, 1 mid, 2 or more strong. Effort: care words mean high, light means low, else medium.
pub fn guess(prompt: &str) -> (Level, Effort, String) {
    let t = prompt.to_lowercase();
    let words = t.split_whitespace().count();
    let mut score = 0i32;
    let mut why: Vec<&str> = vec![];
    if has(&t, BUILD) && !has(&t, EXPLAIN) && !has(&t, MECHANICAL) {
        score += 1;
        why.push("a change");
    }
    if has(&t, WIDE) {
        score += 2;
        why.push("wide");
    }
    if t.contains("```") || t.contains("traceback") || t.contains("stack trace") || t.contains("panicked at") || t.contains("error:") {
        score += 1;
        why.push("has code or an error");
    }
    if paths(&t) >= 3 {
        score += 1;
        why.push("several files");
    }
    if words > 120 {
        score += 1;
        why.push("long");
    }
    let level = match score {
        i32::MIN..=0 => Level::Light,
        1 => Level::Mid,
        _ => Level::Strong,
    };
    let effort = if has(&t, CAREFUL) {
        why.push("needs care");
        Effort::High
    } else if level == Level::Light {
        Effort::Low
    } else {
        Effort::Medium
    };
    (level, effort, format!("local guess: {}", if why.is_empty() { "no cues".to_string() } else { why.join(", ") }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_and_mechanical_edits_are_light_and_low() {
        assert_eq!(guess("what does this regex match: abc").0, Level::Light);
        assert_eq!(guess("explain how the router picks a model").1, Effort::Low);
        assert_eq!(guess("rename Order to Purchase").0, Level::Light);
    }

    #[test]
    fn careful_work_gets_high_effort_and_wide_work_a_bigger_level() {
        assert_eq!(guess("fix the race condition in the queue").1, Effort::High);
        assert!(guess("refactor the whole provider layer").0 >= Level::Strong);
    }

    #[test]
    fn an_error_paste_raises_the_level() {
        let plain = guess("fix the build").0;
        let pasted = guess("fix the build\n```\nerror: cannot find value x\n```").0;
        assert!(pasted > plain);
    }

    #[test]
    fn many_file_paths_raise_a_light_ask_to_mid() {
        assert_eq!(guess("rename Order").0, Level::Light);
        assert_eq!(guess("update src/a.rs, src/b.rs and src/c.rs to take the new type").0, Level::Mid);
    }

    #[test]
    fn a_build_verb_is_a_change_but_a_question_about_it_is_not() {
        assert_eq!(guess("add a button to the toolbar").0, Level::Mid);
        assert_eq!(guess("what does the build step add to the output?").0, Level::Light);
    }

    #[test]
    fn it_never_goes_past_strong_by_itself() {
        let long = format!("refactor and migrate every module across the whole codebase ```x``` {}", "word ".repeat(200));
        assert_eq!(guess(&long).0, Level::Strong, "frontier is for the judge to say");
    }

    /// How the guess does on the golden set, as a floor so a change to the cues can't quietly
    /// make it much worse. The live judge scores 41/49 on level (37 on both); the fixed strong/medium
    /// default it replaces scores 9/49. The cues were tuned on this same set, so the floor is not a
    /// held-out figure.
    #[test]
    fn the_guess_stays_near_the_golden_set_bands() {
        #[derive(serde::Deserialize)]
        struct Exp {
            level: Vec<String>,
            effort: Vec<String>,
        }
        #[derive(serde::Deserialize)]
        struct Case {
            prompt: String,
            expect: Exp,
        }
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/judge/golden.jsonl");
        let text = std::fs::read_to_string(path).expect("golden set");
        let cases: Vec<Case> = text.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).unwrap()).collect();
        let (mut level_ok, mut both_ok) = (0, 0);
        for c in &cases {
            let (l, e, _) = guess(&c.prompt);
            let lo = c.expect.level.iter().any(|x| x == l.as_str());
            let eo = c.expect.effort.iter().any(|x| x == e.as_str());
            level_ok += lo as usize;
            both_ok += (lo && eo) as usize;
        }
        eprintln!("heuristic: level {level_ok}/{n}, both {both_ok}/{n}", n = cases.len());
        assert!(level_ok * 100 >= cases.len() * FLOOR_LEVEL_PCT, "level in band {level_ok}/{}", cases.len());
    }

    const FLOOR_LEVEL_PCT: usize = 60;
}
