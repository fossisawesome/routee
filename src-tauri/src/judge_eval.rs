//! Live judge eval: runs the golden set (`tests/judge/golden.jsonl`) through the judge the app uses,
//! and writes a report. It calls a real judge model, so it is `#[ignore]`d and never runs in CI.
//!
//! Run:  `cargo test --lib judge_eval -- --ignored --nocapture`
//! Env:  `ROUTEE_EVAL_MODEL` picks the judge (default: the configured judge model).
//!
//! The judge prompt and config are read from the user's routee home (read-only). Results go to
//! `docs/judge-eval/` (gitignored, kept on disk).

use crate::router::{self, HistLine};
use serde::Deserialize;
use std::time::{Duration, Instant};

const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../tests/judge/golden.jsonl");

#[derive(Deserialize)]
struct Turn {
    role: String,
    text: String,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<String>,
}

#[derive(Deserialize)]
struct Expect {
    level: Vec<String>,
    effort: Vec<String>,
}

#[derive(Deserialize)]
struct Case {
    id: String,
    prompt: String,
    #[serde(default)]
    history: Vec<Turn>,
    expect: Expect,
    #[serde(default)]
    notes: String,
}

/// Index of a level name on the scale, so over- and under-calls can be counted.
fn level_rank(name: &str) -> Option<u8> {
    ["light", "mid", "strong", "frontier"].iter().position(|l| *l == name).map(|i| i as u8)
}

fn effort_rank(name: &str) -> Option<u8> {
    ["low", "medium", "high", "xhigh", "max"].iter().position(|e| *e == name).map(|i| i as u8)
}

fn history(turns: &[Turn]) -> Vec<HistLine> {
    turns
        .iter()
        .map(|t| HistLine {
            role: if t.role == "assistant" { "assistant" } else { "user" },
            text: t.text.clone(),
            model: t.model.clone(),
            effort: t.effort.clone(),
        })
        .collect()
}

/// One scored case.
struct Scored {
    id: String,
    got_level: String,
    got_effort: String,
    level_ok: bool,
    effort_ok: bool,
    /// Level above the band's highest level, or below its lowest.
    level_over: bool,
    level_under: bool,
    effort_over: bool,
    ms: u64,
    error: Option<String>,
}

/// The judge prompt the app would use, read without writing anything. Mirrors `Engine::judge_prompt`:
/// an empty file, or one that is an old unedited default, falls back to the current default.
fn read_judge_prompt() -> String {
    let path = crate::config::routee_home().join("router").join("judge.md");
    match std::fs::read_to_string(&path) {
        Ok(t) if !t.trim().is_empty() && !router::is_previous_default(&t) => t,
        _ => router::DEFAULT_JUDGE_PROMPT.to_string(),
    }
}

/// The last 12 learned examples, as the app adds them to the judge input (read-only).
fn read_learned_examples() -> Vec<String> {
    let path = crate::config::routee_home().join("router").join("examples.jsonl");
    std::fs::read_to_string(path)
        .map(|t| router::recent_examples(&t))
        .unwrap_or_default()
}

#[test]
#[ignore]
fn judge_eval() {
    let cfg = crate::config::load();
    let engine = crate::engine::Engine::build(None, cfg.clone());
    let model = std::env::var("ROUTEE_EVAL_MODEL").unwrap_or_else(|_| engine.judge_chain(&cfg).into_iter().next().expect("no configured judge available"));
    let system = router::judge_system(&read_judge_prompt());
    let examples = read_learned_examples();
    let prompt_hash = crate::router_log::prompt_hash(&system);
    let timeout = Duration::from_millis(cfg.router.judge_timeout_ms.max(60_000));

    let text = std::fs::read_to_string(GOLDEN).expect("golden set is missing");
    let cases: Vec<Case> = text.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).expect("bad golden line")).collect();

    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let mut results: Vec<Scored> = vec![];
    let mut samples = vec![];
    for (index, c) in cases.iter().enumerate() {
        let input = router::judge_user(&examples, &c.prompt, &history(&c.history), None);
        let started = Instant::now();
        let reply = rt.block_on(engine.ask_once_as(&model, &system, &input, timeout, true));
        let ms = started.elapsed().as_millis() as u64;
        let parsed = reply.map_err(|e| e.to_string()).and_then(|t| router::parse_judge(&t));
        let r = match parsed {
            Ok(j) => {
                samples.push((index, j.axes));
                let (lv, ef) = (j.level.as_str().to_string(), j.effort.as_str().to_string());
                let lr = level_rank(&lv).unwrap_or(0);
                let er = effort_rank(&ef).unwrap_or(0);
                let lo = c.expect.level.iter().filter_map(|l| level_rank(l)).min().unwrap_or(0);
                let hi = c.expect.level.iter().filter_map(|l| level_rank(l)).max().unwrap_or(3);
                let eh = c.expect.effort.iter().filter_map(|e| effort_rank(e)).max().unwrap_or(4);
                Scored {
                    id: c.id.clone(),
                    level_ok: c.expect.level.contains(&lv),
                    effort_ok: c.expect.effort.contains(&ef),
                    level_over: lr > hi,
                    level_under: lr < lo,
                    effort_over: er > eh,
                    got_level: lv,
                    got_effort: ef,
                    ms,
                    error: None,
                }
            }
            Err(e) => Scored {
                id: c.id.clone(),
                got_level: "-".into(),
                got_effort: "-".into(),
                level_ok: false,
                effort_ok: false,
                level_over: false,
                level_under: false,
                effort_over: false,
                ms,
                error: Some(e),
            },
        };
        println!("{:<5} level {:<9} effort {:<7} {} {}", r.id, r.got_level, r.got_effort, if r.level_ok && r.effort_ok { "PASS" } else { "miss" }, r.error.clone().unwrap_or_default());
        results.push(r);
    }

    let n = results.len() as f64;
    let both = results.iter().filter(|r| r.level_ok && r.effort_ok).count();
    let level_ok = results.iter().filter(|r| r.level_ok).count();
    let effort_ok = results.iter().filter(|r| r.effort_ok).count();
    let over = results.iter().filter(|r| r.level_over).count();
    let under = results.iter().filter(|r| r.level_under).count();
    let eover = results.iter().filter(|r| r.effort_over).count();
    let errors = results.iter().filter(|r| r.error.is_some()).count();
    let mut lat: Vec<u64> = results.iter().map(|r| r.ms).collect();
    lat.sort();
    let p = |q: f64| lat[((lat.len() as f64 - 1.0) * q).round() as usize];

    let pct = |k: usize| format!("{:.0}% ({k}/{})", 100.0 * k as f64 / n, n as usize);
    let mut md = format!(
        "# Judge eval\n\n- Judge: `{model}`\n- Judge prompt: `{prompt_hash}`\n- Cases: {}\n- Errors: {errors}\n\n\
         | measure | result |\n|---|---|\n| level and effort in band | {} |\n| level in band | {} |\n| effort in band | {} |\n\
         | level over-call | {} |\n| level under-call | {} |\n| effort over-call | {} |\n| latency p50 / p95 | {} / {} ms |\n\n\
         Bands are Opus 5.5 proposals, not human-reviewed. Read misses before trusting the numbers.\n\n\
         | id | got level | got effort | level ok | effort ok | notes |\n|---|---|---|---|---|---|---|\n",
        results.len(),
        pct(both),
        pct(level_ok),
        pct(effort_ok),
        pct(over),
        pct(under),
        pct(eover),
        p(0.5),
        p(0.95),
    );
    for (c, r) in cases.iter().zip(&results) {
        md.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} |\n",
            r.id,
            r.got_level,
            r.got_effort,
            if r.level_ok { "yes" } else { "**no**" },
            if r.effort_ok { "yes" } else { "**no**" },
            c.notes.replace('|', "/"),
        ));
    }
    md.push_str(&calibration(&cases, &samples));
    let stamp = jiff::Zoned::now().strftime("%Y-%m-%d-%H%M%S").to_string();
    let dir = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/judge-eval")).to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join(report_name(&stamp, &model, &prompt_hash));
    std::fs::write(&out, md).unwrap();
    println!("\nlevel and effort in band: {}/{}  level in band: {}  effort in band: {}  errors: {errors}", both, results.len(), level_ok, effort_ok);
    println!("report: {}", out.display());
}

/// Score only the calibration partition while tuning. Preserve the current cutoffs on ties.
fn calibration(cases: &[Case], samples: &[(usize, router::Axes)]) -> String {
    use router::{score_with, THRESHOLDS};
    let score = |t: [f32;6], holdout: bool| {
        let (mut n, mut both, mut points) = (0, 0, 0);
        for &(i, axes) in samples {
            if (i % 5 == 0) != holdout { continue; }
            let (l, e) = score_with(axes, t);
            let expect = &cases[i].expect;
            let level = expect.level.iter().any(|x| x == l.as_str());
            let effort = expect.effort.iter().any(|x| x == e.as_str());
            n += 1;
            both += (level && effort) as i32;
            points += level as i32 + effort as i32 - (!level && l == router::Level::Light) as i32;
        }
        let distance: f32 = t.iter().zip(THRESHOLDS).map(|(a,b)| (a-b).abs()).sum();
        ((points + 2 * both) as f32 - distance, both, n)
    };
    let mut best = THRESHOLDS;
    let mut top = score(best, false).0;
    let grid: [&[f32];6] = [&[0.12,0.18,0.22,0.26,0.3], &[0.25,0.3,0.35,0.4], &[0.38,0.45,0.52,0.58],
        &[0.45,0.5,0.55,0.6], &[0.16,0.22,0.26,0.3,0.35], &[0.42,0.48,0.54,0.6]];
    for mut k in 0..grid.iter().map(|g| g.len()).product::<usize>() {
        let t = grid.map(|g| {
            let value = g[k % g.len()];
            k /= g.len();
            value
        });
        let value = score(t,false).0;
        if value > top { best = t; top = value; }
    }
    let (_, train, n) = score(best,false);
    let (_, before, count) = score(THRESHOLDS,true);
    let (_, after, _) = score(best,true);
    format!("\n## Threshold calibration\n\nCandidate {best:?} matched both scores on {train}/{n} calibration cases. Held out every fifth case starting at the first. Current {before}/{count}, candidate {after}/{count}. No settings changed.\n")
}

/// Replay a synthetic judge run without any account or network. Rows are id followed by
/// scope, reasoning, ambiguity, risk, context and verification, in judge prompt order.
fn replay_calibration(rows: &str) -> String {
    let cases: Vec<Case> = std::fs::read_to_string(GOLDEN).unwrap().lines().filter(|s| !s.trim().is_empty())
        .map(|s| serde_json::from_str(s).unwrap()).collect();
    let mut samples = Vec::new();
    for row in rows.lines() {
        let (id,scope,reasoning,ambiguity,risk,context,verify): (String,f32,f32,f32,f32,f32,f32) = serde_json::from_str(row).unwrap();
        let i = cases.iter().position(|c| c.id == id).unwrap();
        assert!(!samples.iter().any(|&(index, _)| index == i), "duplicate case {id}");
        samples.push((i,router::Axes {scope,reasoning,ambiguity,risk,context,verify}));
    }
    calibration(&cases,&samples)
}

#[test]
fn replay_haiku_calibration() {
    // Claude Haiku 5.5, low effort. The fitted cutoffs tied the current ones on unseen cases.
    let report = replay_calibration(include_str!("../../tests/judge/haiku-axes.jsonl"));
    println!("{report}");
    assert!(report.contains("30/39 calibration") && report.contains("Current 8/10, candidate 8/10"), "{report}");
}

#[test]
fn replay_luna_calibration() {
    let report = replay_calibration(include_str!("../../tests/judge/luna-axes.jsonl"));
    println!("{report}");
    assert!(report.contains("30/39 calibration") && report.contains("candidate 7/10"), "{report}");
}

#[test]
fn calibration_keeps_held_out_answers_out_of_the_search() {
    let cases: Vec<Case> = std::fs::read_to_string(GOLDEN).unwrap().lines().take(2).map(|s| serde_json::from_str(s).unwrap()).collect();
    let report = calibration(&cases,&[(0,router::Axes::default())]);
    assert!(report.contains(&format!("Candidate {:?}", router::THRESHOLDS)));
    assert!(report.contains("0/0 calibration") && report.contains("/1, candidate"));
}

/// The report's file name. The time is in it, so two runs on the same day, model and prompt
/// don't overwrite each other.
fn report_name(stamp: &str, model: &str, prompt_hash: &str) -> String {
    let safe_model: String = model.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    format!("{stamp}-{safe_model}-{}.md", &prompt_hash[7..19])
}

#[cfg(test)]
mod tests {
    use super::report_name;

    #[test]
    fn two_runs_the_same_day_get_different_report_names() {
        let hash = "sha256:0123456789abcdef";
        let a = report_name("2026-12-12-100000", "haiku", hash);
        let b = report_name("2026-12-12-100500", "haiku", hash);
        assert_ne!(a, b, "a second run must not overwrite the first report");
        assert_eq!(a, "2026-12-12-100000-haiku-0123456789ab.md");
    }
}
