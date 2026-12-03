//! Picking an account, detecting usage limits, and locating Claude transcripts for failover.

use crate::config::{Account, Config, FailoverPolicy};
use crate::store::{now, RuntimeState};
use regex::RegexBuilder;
use std::path::PathBuf;

/// Accounts in the order failover should try them, skipping disabled and limited ones.
pub fn candidates<'a>(cfg: &'a Config, state: &RuntimeState, t: i64) -> Vec<&'a Account> {
    let mut list: Vec<&Account> = cfg
        .accounts
        .iter()
        .filter(|a| a.enabled)
        .filter(|a| !state.accounts.get(&a.id).map(|s| s.is_limited(t)).unwrap_or(false))
        .collect();
    match cfg.failover.order.as_str() {
        "least-used" => list.sort_by_key(|a| state.accounts.get(&a.id).map(|s| s.window_tokens).unwrap_or(0)),
        "round-robin" => list.sort_by_key(|a| state.accounts.get(&a.id).map(|s| s.last_used).unwrap_or(0)),
        _ => {}
    }
    list
}

/// The account the next turn should use: the active one if still usable, else the first candidate.
pub fn pick<'a>(cfg: &'a Config, state: &RuntimeState) -> Option<&'a Account> {
    let t = now();
    let cands = candidates(cfg, state, t);
    if cfg.failover.order == "priority" {
        if let Some(active) = &state.active_account {
            if let Some(a) = cands.iter().find(|a| &a.id == active) {
                if !over_early_threshold(a, state, &cfg.failover) {
                    return Some(a);
                }
            }
        }
    }
    cands
        .iter()
        .find(|a| !over_early_threshold(a, state, &cfg.failover))
        .or(cands.first())
        .copied()
}

/// True when the estimated window usage is past the early-switch percentage.
pub fn over_early_threshold(a: &Account, state: &RuntimeState, policy: &FailoverPolicy) -> bool {
    if policy.switch_early_pct == 0 || a.token_budget_5h == 0 {
        return false;
    }
    let used = state.accounts.get(&a.id).map(|s| s.window_tokens).unwrap_or(0);
    used * 100 >= a.token_budget_5h * policy.switch_early_pct as u64
}

/// Does this error text look like a subscription usage limit?
pub fn is_limit_text(text: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|p| {
        RegexBuilder::new(p)
            .case_insensitive(true)
            .build()
            .map(|re| re.is_match(text))
            .unwrap_or(false)
    })
}

/// Does this error text say the account is not signed in? Claude Code prints
/// "Not logged in · Please run /login" with `error: authentication_failed`.
pub fn is_signed_out_text(text: &str) -> bool {
    let t = text.to_ascii_lowercase();
    t.contains("not logged in") || t.contains("please run /login") || t.contains("authentication_failed") || t.contains("invalid api key")
}

/// Tries to read a reset time out of a limit message. Handles `...|<unix seconds>`,
/// `resets 3pm` / `resets at 15:30`, and relative times like `try again in 2 hours` or
/// `in 1h 30m`. Falls back to `cooldown_minutes` from now.
pub fn parse_reset(text: &str, cooldown_minutes: u32) -> i64 {
    reset_time(text).unwrap_or_else(|| now() + cooldown_minutes as i64 * 60)
}

/// The reset time a limit message states, if it states one.
pub fn reset_time(text: &str) -> Option<i64> {
    let t = now();
    if let Some(caps) = regex::Regex::new(r"\|(\d{10})\b").unwrap().captures(text) {
        if let Ok(ts) = caps[1].parse::<i64>() {
            if ts > t {
                return Some(ts);
            }
        }
    }
    if let Some(secs) = relative_wait(text) {
        return Some(t + secs);
    }
    let re = RegexBuilder::new(r"resets?\s+(?:at\s+)?(\d{1,2})(?::(\d{2}))?\s*(am|pm)?")
        .case_insensitive(true)
        .build()
        .unwrap();
    if let Some(c) = re.captures(text) {
        let mut hour: u32 = c[1].parse().unwrap_or(0);
        let min: u32 = c.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
        if let Some(ampm) = c.get(3) {
            let pm = ampm.as_str().eq_ignore_ascii_case("pm");
            hour %= 12;
            if pm {
                hour += 12;
            }
        }
        if hour < 24 && min < 60 {
            use chrono::{Local, TimeZone, Timelike};
            let local_now = Local::now();
            if let Some(today) = local_now.with_hour(hour).and_then(|d| d.with_minute(min)).and_then(|d| d.with_second(0)) {
                let mut target = today.timestamp();
                if target <= t {
                    target += 24 * 3600;
                }
                if Local.timestamp_opt(target, 0).single().is_some() {
                    return Some(target);
                }
            }
        }
    }
    None
}

/// Seconds in "in 2 hours", "in 45 minutes", "in 1h 30m", "in 3 days" (summed when several).
fn relative_wait(text: &str) -> Option<i64> {
    let lower = text.to_ascii_lowercase();
    let at = lower.find(" in ")?;
    let tail = &lower[at + 4..];
    let re = regex::Regex::new(r"^\s*(?:and\s+|,\s*)?(\d+(?:\.\d+)?)\s*(days?|d|hours?|hrs?|h|minutes?|mins?|m|seconds?|secs?|s)\b").unwrap();
    let (mut rest, mut total) = (tail, 0f64);
    while let Some(c) = re.captures(rest) {
        let n: f64 = c[1].parse().ok()?;
        let unit = match c[2].chars().next()? {
            'd' => 86_400.0,
            'h' => 3_600.0,
            'm' => 60.0,
            _ => 1.0,
        };
        total += n * unit;
        rest = &rest[c.get(0)?.end()..];
    }
    (total > 0.0).then_some(total.round() as i64)
}

/// Claude Code names a project folder after the working directory with every
/// non-alphanumeric character replaced by `-`.
pub fn project_folder_name(cwd: &str) -> String {
    cwd.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// Finds the `.jsonl` transcript of a Claude session inside an account's config dir.
pub fn find_transcript(account: &Account, cwd: &str, session_id: &str) -> Option<PathBuf> {
    let projects = account.resolved_config_dir().join("projects");
    let file = format!("{session_id}.jsonl");
    let direct = projects.join(project_folder_name(cwd)).join(&file);
    if direct.exists() {
        return Some(direct);
    }
    // Long paths get truncated and hashed, so scan as a fallback.
    std::fs::read_dir(&projects)
        .ok()?
        .flatten()
        .map(|e| e.path().join(&file))
        .find(|p| p.exists())
}

/// Copies a transcript into another account's project folder so `--resume <id>` finds it there.
pub fn copy_transcript(src: &PathBuf, to: &Account, cwd: &str) -> anyhow::Result<PathBuf> {
    let dir = to.resolved_config_dir().join("projects").join(project_folder_name(cwd));
    std::fs::create_dir_all(&dir)?;
    let dest = dir.join(src.file_name().unwrap_or_default());
    std::fs::copy(src, &dest)?;
    Ok(dest)
}

/// Opens a visible terminal with this account's config dir set, so the user can run `/login`.
/// routee never sees or stores credentials.
pub fn open_login_terminal(cfg: &Config, account: &Account) -> anyhow::Result<()> {
    let dir = account.resolved_config_dir();
    std::fs::create_dir_all(&dir)?;
    let claude = crate::proc_util::resolve_program(&cfg.claude_path)
        .ok_or_else(|| anyhow::anyhow!("claude CLI not found; set its path in config"))?;
    #[cfg(windows)]
    {
        // A batch file avoids quoting the paths through `start`.
        let script = crate::config::routee_home().join(format!("login-{}.cmd", account.id));
        let body = format!(
            "@echo off\r\ntitle routee login: {name}\r\nset \"CLAUDE_CONFIG_DIR={dir}\"\r\necho Signing in account '{name}'. Run /login, then close this window.\r\n\"{claude}\"\r\n",
            name = account.name.replace(['"', '%', '&', '|', '<', '>', '^'], ""),
            dir = dir.display(),
            claude = claude.display()
        );
        std::fs::write(&script, body)?;
        std::process::Command::new("cmd")
            .args(["/C", "start", "", "cmd", "/K"])
            .arg(&script)
            .spawn()?;
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("x-terminal-emulator")
            .arg("-e")
            .arg(&claude)
            .env("CLAUDE_CONFIG_DIR", &dir)
            .spawn()?;
    }
    Ok(())
}

/// Whether an account's config dir holds credentials (it does not read them).
pub fn has_credentials(account: &Account) -> bool {
    let d = account.resolved_config_dir();
    d.join(".credentials.json").exists() || account.config_dir.is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::AccountState;

    fn cfg3() -> Config {
        let mut c = Config::default();
        c.accounts = ["a", "b", "c"]
            .iter()
            .map(|n| Account { id: n.to_string(), name: n.to_string(), ..Default::default() })
            .collect();
        c
    }

    #[test]
    fn signed_out_text_is_recognised() {
        // Exact text Claude Code 2.1.334 prints for an account that is not signed in.
        assert!(is_signed_out_text("Not logged in · Please run /login"));
        assert!(!is_signed_out_text("Claude AI usage limit reached|1767225600"));
    }

    #[test]
    fn limited_accounts_are_skipped() {
        let c = cfg3();
        let mut s = RuntimeState::default();
        s.accounts.insert("a".into(), AccountState { limited_until: Some(now() + 600), ..Default::default() });
        assert_eq!(pick(&c, &s).unwrap().id, "b");
    }

    #[test]
    fn active_account_sticks_in_priority_order() {
        let c = cfg3();
        let s = RuntimeState { active_account: Some("c".into()), ..Default::default() };
        assert_eq!(pick(&c, &s).unwrap().id, "c");
    }

    #[test]
    fn none_left_when_all_limited() {
        let c = cfg3();
        let mut s = RuntimeState::default();
        for id in ["a", "b", "c"] {
            s.accounts.insert(id.into(), AccountState { limited_until: Some(now() + 600), ..Default::default() });
        }
        assert!(pick(&c, &s).is_none());
    }

    #[test]
    fn early_switch_moves_past_a_nearly_full_account() {
        let mut c = cfg3();
        c.accounts[0].token_budget_5h = 1000;
        let mut s = RuntimeState { active_account: Some("a".into()), ..Default::default() };
        s.accounts.insert("a".into(), AccountState { window_start: now(), window_tokens: 960, ..Default::default() });
        assert_eq!(pick(&c, &s).unwrap().id, "b");
    }

    #[test]
    fn limit_text_fixtures() {
        let p = crate::config::default_limit_patterns();
        for msg in [
            "Claude AI usage limit reached|1767225600",
            "You've hit your session limit · resets 3pm",
            "You've hit your weekly limit",
            "API Error: Request rejected (429)",
            "rate_limit",
        ] {
            assert!(is_limit_text(msg, &p), "{msg}");
        }
        assert!(!is_limit_text("File not found: src/main.rs", &p));
    }

    #[test]
    fn reset_from_epoch_suffix() {
        let future = now() + 3600;
        assert_eq!(parse_reset(&format!("usage limit reached|{future}"), 60), future);
    }

    #[test]
    fn reset_from_clock_time_is_in_the_future() {
        let r = parse_reset("You've hit your session limit · resets 3pm", 60);
        assert!(r > now() && r <= now() + 24 * 3600);
    }

    #[test]
    fn reset_from_relative_times() {
        let near = |text: &str, secs: i64| (parse_reset(text, 60) - (now() + secs)).abs() <= 2;
        assert!(near("You've hit your usage limit. Try again in 2 hours.", 7200));
        assert!(near("rate limited, retry in 45 minutes", 2700));
        assert!(near("limit reached · try again in 1h 30m", 5400));
        assert!(near("try again in 3 days", 3 * 86_400));
    }

    #[test]
    fn reset_falls_back_to_cooldown() {
        let r = parse_reset("limit reached", 30);
        assert!((r - (now() + 1800)).abs() <= 2);
        // Only a stated time counts as exact; the cooldown is a guess.
        assert_eq!(reset_time("limit reached"), None);
        assert!(reset_time("try again in 2 hours").is_some());
    }

    #[test]
    fn project_folder_matches_claude_layout() {
        assert_eq!(project_folder_name(r"C:\Users\example\Documents\routee"), "C--Users-example-Documents-routee");
    }
}
