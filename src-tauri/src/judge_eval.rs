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

/// The same split the app makes (engine.rs `ask_once_entry`): a model of an API provider (Zen
/// included) is asked through routee's own model client, anything else is a Claude alias run with
/// `claude -p` in routee's assistant folder, with the same flags and the judge input on stdin.
async fn ask(cfg: &crate::config::Config, model: &str, input: &str, timeout: Duration) -> anyhow::Result<String> {
    let provider = match cfg.router.catalog.iter().find(|m| m.id == model) {
        Some(m) => m.provider.clone(),
        None => model.split_once('/').map(|(p, _)| p.to_string()).unwrap_or_default(),
    };
    if let Some(p) = cfg.providers.iter().find(|p| p.id == provider && provider != "claude" && provider != "codex") {
        let name = model.strip_prefix(&format!("{provider}/")).unwrap_or(model);
        let messages = [crate::llm::Msg::User { text: input.to_string() }];
        let req = crate::llm::Request {
            provider: p,
            key: p.key(),
            model: name,
            system: "Answer exactly as the instructions say.",
            messages: &messages,
            tools: &[],
            effort: crate::router::Effort::Low,
            json: false,
        };
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (mut quirks, mut on_text) = (crate::llm::Quirks::default(), |_: &str| {});
        let fut = crate::llm::complete(&req, &mut quirks, &mut on_text, &cancel);
        let reply = tokio::time::timeout(timeout, fut).await.map_err(|_| anyhow::anyhow!("{model} timed out"))?.map_err(|e| anyhow::anyhow!(e.message))?;
        return Ok(reply.text);
    }
    let dir = crate::config::routee_home().join("assistant");
    std::fs::create_dir_all(&dir)?;
    let sys = dir.join(format!("eval-system-{}.md", uuid::Uuid::new_v4()));
    std::fs::write(&sys, "Answer exactly as the instructions say.")?;
    let bin = crate::proc_util::resolve_program("claude").ok_or_else(|| anyhow::anyhow!("claude CLI not found"))?;
    let mut cmd = tokio::process::Command::new(bin);
    cmd.args(crate::engine::claude_once_args(model, &sys, false))
        .args(crate::claude::UNTRUSTED_FLAGS)
        .current_dir(&dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd.spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        stdin.write_all(input.as_bytes()).await?;
    }
    let out = tokio::time::timeout(timeout, child.wait_with_output()).await;
    let _ = std::fs::remove_file(&sys);
    let out = out.map_err(|_| anyhow::anyhow!("{model} timed out after {} ms", timeout.as_millis()))??;
    if !out.status.success() {
        anyhow::bail!("claude exited with an error: {}", String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or(""));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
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
        .map(|t| t.lines().rev().take(12).map(String::from).collect::<Vec<_>>().into_iter().rev().collect())
        .unwrap_or_default()
}

#[test]
#[ignore]
fn judge_eval() {
    let cfg = crate::config::load();
    let model = std::env::var("ROUTEE_EVAL_MODEL").unwrap_or_else(|_| cfg.router.judge_model.clone());
    let system = read_judge_prompt();
    let examples = read_learned_examples();
    let prompt_hash = crate::router_log::prompt_hash(&system);
    let timeout = Duration::from_millis(cfg.router.judge_timeout_ms.max(60_000));

    let text = std::fs::read_to_string(GOLDEN).expect("golden set is missing");
    let cases: Vec<Case> = text.lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).expect("bad golden line")).collect();

    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let mut results: Vec<Scored> = vec![];
    for c in &cases {
        let input = router::judge_input(&system, &examples, &c.prompt, &history(&c.history), None);
        let started = Instant::now();
        let reply = rt.block_on(ask(&cfg, &model, &input, timeout));
        let ms = started.elapsed().as_millis() as u64;
        let parsed = reply.map_err(|e| e.to_string()).and_then(|t| router::parse_judge(&t));
        let r = match parsed {
            Ok(j) => {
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
    let stamp = jiff::Zoned::now().strftime("%Y-%m-%d-%H%M%S").to_string();
    let dir = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/judge-eval")).to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join(report_name(&stamp, &model, &prompt_hash));
    std::fs::write(&out, md).unwrap();
    println!("\nlevel and effort in band: {}/{}  level in band: {}  effort in band: {}  errors: {errors}", both, results.len(), level_ok, effort_ok);
    println!("report: {}", out.display());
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
