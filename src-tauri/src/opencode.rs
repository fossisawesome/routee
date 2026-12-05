//! opencode integration: free models for light work, a judge for the router, and a subagent.
//!
//! Uses `opencode run --model <provider/model[#variant]> <message>` (the documented CLI).
//! With an API key, judge calls to paid models go straight to the OpenAI-compatible endpoint.

use crate::config::Config;
use crate::proc_util;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::mpsc;

/// opencode Zen's OpenAI-compatible endpoint (https://opencode.ai/docs/zen).
pub const ZEN_BASE_URL: &str = "https://opencode.ai/zen/v1";
pub const ZEN_CHAT_URL: &str = "https://opencode.ai/zen/v1/chat/completions";

pub fn api_key(cfg: &Config) -> Option<String> {
    cfg.opencode
        .api_key
        .clone()
        .filter(|k| !k.trim().is_empty())
        .or_else(|| std::env::var("OPENCODE_API_KEY").ok())
}

pub fn is_free(cfg: &Config, model: &str) -> bool {
    model.contains("-free")
        || model.ends_with("big-pickle")
        || cfg.router.catalog.iter().any(|m| m.id == model && m.free)
}

pub fn selector(model: &str, effort: Option<&str>) -> String {
    match effort {
        Some(e) if !model.contains('#') => format!("{model}#{e}"),
        _ => model.to_string(),
    }
}

/// Writes the prompt to a file and returns a short message that points opencode at it.
/// Prompts never go on the command line, so no shell escaping can bite.
fn prompt_file(prompt: &str) -> anyhow::Result<(PathBuf, String)> {
    let dir = crate::config::routee_home().join("tmp");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("prompt-{}.md", uuid::Uuid::new_v4()));
    std::fs::write(&path, prompt)?;
    let msg = format!(
        "Your full instructions are in the file {}. Read that file first and follow it exactly.",
        path.display()
    );
    Ok((path, msg))
}

pub struct RunOutcome {
    pub ok: bool,
    pub output: String,
    pub stderr: String,
}

/// Runs one opencode prompt in `cwd`, streaming cleaned stdout lines to `lines`.
/// Short single-line prompts go as the message itself; anything else goes through a file.
pub async fn run(
    cfg: &Config,
    cwd: &str,
    model: &str,
    effort: Option<&str>,
    prompt: &str,
    lines: Option<mpsc::UnboundedSender<String>>,
    pid_out: Option<tokio::sync::oneshot::Sender<u32>>,
) -> anyhow::Result<RunOutcome> {
    let bin = proc_util::resolve_program(&cfg.opencode_path)
        .ok_or_else(|| anyhow::anyhow!("opencode CLI not found; install it or set its path"))?;
    let simple = prompt.len() < 2000 && !prompt.contains(['\n', '"', '%', '^', '&', '|', '<', '>']);
    // Deleted on drop, so a caller's timeout can't leave the prompt on disk.
    let (_tmp, message) = if simple { (None, prompt.to_string()) } else {
        let (p, m) = prompt_file(prompt)?;
        (Some(PromptFile(p)), m)
    };
    let variant = if cfg.opencode.use_variants { effort } else { None };
    let mut outcome = run_once(&bin, cwd, &selector(model, variant), &message, lines.clone(), pid_out).await?;
    // An unknown variant is a model-resolution error: retry once without it.
    if !outcome.ok && variant.is_some() {
        let err = outcome.stderr.to_ascii_lowercase();
        if err.contains("variant") || err.contains("model") {
            outcome = run_once(&bin, cwd, model, &message, lines, None).await?;
        }
    }
    Ok(outcome)
}

struct PromptFile(PathBuf);

impl Drop for PromptFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A reply from `opencode run` without the header lines it prints before the answer
/// ("> build · model").
pub fn reply_text(output: &str) -> String {
    output
        .lines()
        .skip_while(|l| l.trim().is_empty() || (l.trim_start().starts_with("> ") && l.contains(" · ")))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

async fn run_once(
    bin: &PathBuf,
    cwd: &str,
    model: &str,
    message: &str,
    lines: Option<mpsc::UnboundedSender<String>>,
    pid_out: Option<tokio::sync::oneshot::Sender<u32>>,
) -> anyhow::Result<RunOutcome> {
    let mut cmd = proc_util::command(bin);
    cmd.arg("run").arg("--model").arg(model).arg(message);
    if !cwd.is_empty() {
        cmd.current_dir(cwd);
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn()?;
    if let (Some(tx), Some(pid)) = (pid_out, child.id()) {
        let _ = tx.send(pid);
    }
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let err_task = tokio::spawn(async move {
        let mut buf = String::new();
        let mut r = BufReader::new(stderr).lines();
        while let Ok(Some(l)) = r.next_line().await {
            buf.push_str(&proc_util::strip_ansi(&l));
            buf.push('\n');
        }
        buf
    });
    let mut out = String::new();
    let mut r = BufReader::new(stdout).lines();
    while let Ok(Some(l)) = r.next_line().await {
        let clean = proc_util::strip_ansi(&l);
        if let Some(tx) = &lines {
            let _ = tx.send(clean.clone());
        }
        out.push_str(&clean);
        out.push('\n');
    }
    let status = child.wait().await?;
    let stderr = err_task.await.unwrap_or_default();
    Ok(RunOutcome { ok: status.success(), output: out.trim_end().to_string(), stderr })
}

/// Asks the judge model for a routing decision. Returns the raw reply text.
pub async fn judge(cfg: &Config, prompt: &str) -> anyhow::Result<String> {
    let timeout = Duration::from_millis(cfg.router.judge_timeout_ms.max(500));
    ask(cfg, &cfg.router.judge_model, prompt, timeout, 400).await
}

/// One question to an opencode model, with no tools and no project folder. Paid models use the
/// Zen API when a key is set; free ones go through the opencode CLI.
pub async fn ask(cfg: &Config, model: &str, prompt: &str, timeout: Duration, max_tokens: u32) -> anyhow::Result<String> {
    let model = model.to_string();
    let fut = async {
        if let (Some(key), false) = (api_key(cfg), is_free(cfg, &model)) {
            judge_http(&key, &model, prompt, max_tokens).await
        } else {
            // A neutral cwd so the judge never touches the user's project.
            let cwd = crate::config::routee_home().join("judge");
            std::fs::create_dir_all(&cwd)?;
            let o = run(cfg, &cwd.to_string_lossy(), &model, Some("low"), prompt, None, None).await?;
            if !o.ok {
                anyhow::bail!("judge exited with an error: {}", o.stderr.lines().last().unwrap_or(""));
            }
            Ok(o.output)
        }
    };
    tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| anyhow::anyhow!("{model} timed out after {} ms", timeout.as_millis()))?
}

async fn judge_http(key: &str, model: &str, prompt: &str, max_tokens: u32) -> anyhow::Result<String> {
    let model_id = model.strip_prefix("opencode/").unwrap_or(model);
    let body = serde_json::json!({
        "model": model_id,
        "messages": [{"role": "user", "content": prompt}],
        "temperature": 0,
        "max_tokens": max_tokens
    });
    let res: serde_json::Value = crate::net::client()?
        .post(ZEN_CHAT_URL)
        .bearer_auth(key)
        .json(&body)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(res
        .pointer("/choices/0/message/content")
        .and_then(|c| c.as_str())
        .unwrap_or_default()
        .to_string())
}

/// Lists models with `opencode models`, falling back to the configured free list.
pub async fn list_models(cfg: &Config) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    if let Some(bin) = proc_util::resolve_program(&cfg.opencode_path) {
        let mut cmd = proc_util::command(&bin);
        cmd.arg("models").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        if let Ok(Ok(o)) = tokio::time::timeout(Duration::from_secs(20), cmd.output()).await {
            for l in String::from_utf8_lossy(&o.stdout).lines() {
                let l = proc_util::strip_ansi(l).trim().to_string();
                if l.contains('/') && !l.contains(' ') {
                    out.push(l);
                }
            }
        }
    }
    if out.is_empty() {
        out = cfg.router.catalog.iter().filter(|m| m.provider == "opencode").map(|m| m.id.clone()).collect();
    }
    out
}

pub async fn version(path: &str) -> Option<String> {
    let bin = proc_util::resolve_program(path)?;
    let mut cmd = proc_util::command(&bin);
    cmd.arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let o = tokio::time::timeout(Duration::from_secs(15), cmd.output()).await.ok()?.ok()?;
    Some(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variant_is_appended_once() {
        assert_eq!(selector("opencode/big-pickle", Some("high")), "opencode/big-pickle#high");
        assert_eq!(selector("opencode/x#low", Some("high")), "opencode/x#low");
        assert_eq!(selector("opencode/x", None), "opencode/x");
    }

    #[test]
    fn free_detection() {
        let cfg = Config::default();
        assert!(is_free(&cfg, "opencode/deepseek-v4.1-flash-free"));
        assert!(is_free(&cfg, "opencode/big-pickle"));
        assert!(!is_free(&cfg, "opencode/claude-haiku-5-5"));
    }
}
