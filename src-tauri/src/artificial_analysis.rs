//! Artificial Analysis benchmarks (audit 8.1, replacing our own weekly probe run). The free V2
//! endpoint lists each model and each effort variant with an intelligence index and a price per
//! million tokens. The judge sees the Claude and GPT rows, so it can weigh "Haiku at xhigh" against
//! "Sonnet at low" by what each one costs. The key is the user's own, set in Models or the
//! ARTIFICIAL_ANALYSIS_API_KEY variable; nothing here ships one.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

/// The public leaderboard page, used when there is no key. It lists one row per model at its default
/// effort, with the index and the cost of a task (no per-token price).
pub const LEADERBOARD: &str = "https://artificialanalysis.ai/leaderboards/models";
const LABEL_EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

pub const ENDPOINT: &str = "https://artificialanalysis.ai/api/v2/language/models/free";
pub const ENV_KEY: &str = "ARTIFICIAL_ANALYSIS_API_KEY";
/// Refresh the cached table once it is older than this.
pub const STALE_SECS: i64 = 24 * 3600;
const MAX_PAGES: u32 = 10;
/// Effort words AA appends to a slug, e.g. `claude-haiku-5-5-xhigh`.
const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// One listed model or effort variant.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Row {
    pub slug: String,
    /// The slug without its effort word, e.g. `claude-haiku-5-5`.
    pub base: String,
    /// The effort word, or None for the model's default.
    pub effort: Option<String>,
    pub name: String,
    pub index: Option<f64>,
    pub price_in: Option<f64>,
    pub price_out: Option<f64>,
    /// Dollars for one task, from the leaderboard (which has no per-token price).
    #[serde(default)]
    pub cost_task: Option<f64>,
}

/// Splits `claude-haiku-5-5-xhigh` into (`claude-haiku-5-5`, Some("xhigh")). A slug without an effort
/// word is its own base with no effort.
pub fn split_effort(slug: &str) -> (String, Option<String>) {
    if let Some((base, last)) = slug.rsplit_once('-') {
        if EFFORTS.contains(&last) {
            return (base.to_string(), Some(last.to_string()));
        }
    }
    (slug.to_string(), None)
}

fn row(m: &Value) -> Option<Row> {
    let slug = m.get("slug")?.as_str()?.to_string();
    let (base, effort) = split_effort(&slug);
    // A slug with no effort word is the model's default, which the leaderboard labels Max.
    let effort = effort.or_else(|| Some("max".to_string()));
    let num = |p: &str| m.pointer(p).and_then(|v| v.as_f64());
    Some(Row {
        name: m.get("name").and_then(|v| v.as_str()).unwrap_or(&slug).to_string(),
        index: num("/evaluations/artificial_analysis_intelligence_index"),
        price_in: num("/pricing/price_1m_input_tokens"),
        price_out: num("/pricing/price_1m_output_tokens"),
        cost_task: None,
        slug,
        base,
        effort,
    })
}

/// The rows of one page, and whether another page follows.
pub fn parse_page(v: &Value) -> (Vec<Row>, bool) {
    let rows = v.get("data").and_then(|d| d.as_array()).map(|a| a.iter().filter_map(row).collect()).unwrap_or_default();
    let more = v.pointer("/pagination/has_more").and_then(|b| b.as_bool()).unwrap_or(false);
    (rows, more)
}

/// The key to use: the one in Models, else the environment variable. Blank counts as not set.
pub fn key_from(configured: &str, env: Option<String>) -> Option<String> {
    let c = configured.trim();
    if !c.is_empty() {
        return Some(c.to_string());
    }
    env.map(|e| e.trim().to_string()).filter(|e| !e.is_empty())
}

pub fn key(configured: &str) -> Option<String> {
    key_from(configured, std::env::var(ENV_KEY).ok())
}

/// Every page of the list. A refused key or an error answer is an error with the server's message.
pub async fn fetch_all(key: &str) -> anyhow::Result<Vec<Row>> {
    let client = crate::net::client_builder().timeout(std::time::Duration::from_secs(30)).build()?;
    let mut out = vec![];
    for page in 1..=MAX_PAGES {
        let res = client.get(ENDPOINT).query(&[("page", page)]).header("x-api-key", key).send().await?;
        let status = res.status();
        let v: Value = res.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            let msg = v.get("error").and_then(|e| e.as_str()).or_else(|| v.get("message").and_then(|m| m.as_str())).unwrap_or("no message");
            anyhow::bail!("Artificial Analysis answered {}: {msg}", status.as_u16());
        }
        let (rows, more) = parse_page(&v);
        out.extend(rows);
        if !more {
            return Ok(out);
        }
    }
    anyhow::bail!("Artificial Analysis listed more than {MAX_PAGES} pages; stopped")
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Cache {
    pub fetched_at: i64,
    /// "api" or "leaderboard".
    #[serde(default)]
    pub source: String,
    pub rows: Vec<Row>,
}

pub fn cache_path() -> std::path::PathBuf {
    crate::config::routee_home().join("router").join("artificial_analysis.json")
}

pub fn load_cache() -> Option<Cache> {
    serde_json::from_str(&std::fs::read_to_string(cache_path()).ok()?).ok()
}

pub fn save_cache(c: &Cache) -> std::io::Result<()> {
    let p = cache_path();
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(p, serde_json::to_string(c).unwrap_or_default())
}

/// Whether the cached table is missing or older than a day.
pub fn is_stale(cache: Option<&Cache>, now: i64) -> bool {
    cache.is_none_or(|c| now - c.fetched_at >= STALE_SECS)
}

/// A model name as a slug: "GPT-6.3 Astra" becomes "gpt-6-3-astra", the same base the API uses.
pub fn slug_of_name(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in name.chars().flat_map(|c| c.to_lowercase()) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

/// The rows of the public leaderboard page. Each model row gives its name, its effort label (the
/// default, e.g. "Max"), the intelligence index and the cost of a task. Rows whose label is not an
/// effort word (open-weight "Reasoning", "64K Context") are skipped, as are repeats.
pub fn parse_leaderboard(html: &str) -> Vec<Row> {
    let name_re = regex::Regex::new(r#"alt="[^"]*"[^>]*/>([^<]+)<!-- --> <span class="font-normal text-neutral-500">([^<]+)</span>"#).expect("valid regex");
    let cell_re = regex::Regex::new(r#"<div class="text-center">([^<]*)</div>"#).expect("valid regex");
    let mut seen = HashSet::new();
    let mut out = vec![];
    for seg in html.split("<tr").skip(1) {
        let Some(c) = name_re.captures(seg) else { continue };
        let name = c[1].trim().to_string();
        let label = c[2].split(',').next().unwrap_or("").trim().to_lowercase();
        if !LABEL_EFFORTS.contains(&label.as_str()) {
            continue;
        }
        let base = slug_of_name(&name);
        if !seen.insert((base.clone(), label.clone())) {
            continue;
        }
        let cells: Vec<String> = cell_re.captures_iter(seg).map(|m| m[1].trim().to_string()).collect();
        let index = cells.first().and_then(|s| s.parse::<f64>().ok());
        let cost_task = cells.get(1).and_then(|s| s.trim_start_matches('$').replace(',', "").parse::<f64>().ok());
        out.push(Row {
            slug: format!("{base}-{label}"),
            base,
            effort: Some(label),
            name,
            index,
            price_in: None,
            price_out: None,
            cost_task,
        });
    }
    out
}

/// Fetches the public leaderboard. A page with no model rows (a layout change) is an error, so the
/// cache is not overwritten with nothing.
pub async fn fetch_leaderboard() -> anyhow::Result<Vec<Row>> {
    let client = crate::net::client_builder().timeout(std::time::Duration::from_secs(30)).build()?;
    let res = client.get(LEADERBOARD).send().await?;
    let status = res.status();
    anyhow::ensure!(status.is_success(), "the leaderboard answered {}", status.as_u16());
    let rows = parse_leaderboard(&res.text().await?);
    anyhow::ensure!(!rows.is_empty(), "the leaderboard page had no model rows (layout changed?)");
    Ok(rows)
}

/// The judge's table: the Claude and GPT rows with an index, one line each, best index first within
/// a family. `families` are slug prefixes (e.g. `claude-`, `gpt-`). Empty when there is nothing to show.
pub fn judge_table(rows: &[Row], families: &[&str], max_lines: usize) -> String {
    let mut picked: Vec<&Row> = rows
        .iter()
        .filter(|r| r.index.is_some() && families.iter().any(|f| r.base.starts_with(f)))
        .collect();
    picked.sort_by(|a, b| a.base.cmp(&b.base).then(b.index.partial_cmp(&a.index).unwrap_or(std::cmp::Ordering::Equal)));
    picked
        .iter()
        .take(max_lines)
        .map(|r| {
            let effort = r.effort.as_deref().map(|e| format!(" {e}")).unwrap_or_default();
            let price = match (r.price_in, r.price_out, r.cost_task) {
                (Some(i), Some(o), _) => format!("${i}/${o} per 1M in/out"),
                (_, _, Some(c)) => format!("${c} per task"),
                _ => "price unknown".into(),
            };
            format!("- {}{effort}: intelligence index {}, {price}", r.base, r.index.unwrap_or_default())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn page() -> Value {
        json!({
            "pagination": {"page": 1, "has_more": true},
            "data": [
                {"slug": "claude-haiku-5-5-xhigh", "name": "Claude Haiku 5.5 (Xhigh)",
                 "evaluations": {"artificial_analysis_intelligence_index": 35},
                 "pricing": {"price_1m_input_tokens": 0.1, "price_1m_output_tokens": 0.5}},
                {"slug": "claude-sonnet-5-5-low", "name": "Claude Sonnet 5.5 (Low)",
                 "evaluations": {"artificial_analysis_intelligence_index": 26},
                 "pricing": {"price_1m_input_tokens": 2, "price_1m_output_tokens": 10}},
                {"name": "no slug, skipped"},
                {"slug": "gpt-6-luna-medium", "name": "GPT-6 Luna (Medium)",
                 "evaluations": {"artificial_analysis_intelligence_index": null},
                 "pricing": {"price_1m_input_tokens": null, "price_1m_output_tokens": null}}
            ]
        })
    }

    #[test]
    fn an_effort_word_is_split_off_the_slug() {
        assert_eq!(split_effort("claude-haiku-5-5-xhigh"), ("claude-haiku-5-5".into(), Some("xhigh".into())));
        assert_eq!(split_effort("claude-haiku-5-5"), ("claude-haiku-5-5".into(), None));
        assert_eq!(split_effort("gpt-6-1-sol-non-reasoning"), ("gpt-6-1-sol-non-reasoning".into(), None), "not an effort word");
    }

    #[test]
    fn a_page_gives_its_rows_and_whether_more_follow() {
        let (rows, more) = parse_page(&page());
        assert!(more);
        assert_eq!(rows.len(), 3, "a row without a slug is dropped, one without an index is kept");
        assert_eq!(rows[0].base, "claude-haiku-5-5");
        assert_eq!(rows[0].effort.as_deref(), Some("xhigh"));
        assert_eq!(rows[1].effort.as_deref(), Some("low"));
        assert_eq!(rows[0].index, Some(35.0));
        assert_eq!(rows[2].index, None);
    }

    #[test]
    fn a_slug_with_no_effort_word_is_the_max_default() {
        let v = json!({"data": [{"slug": "claude-haiku-5-5", "name": "Claude Haiku 5.5", "evaluations": {"artificial_analysis_intelligence_index": 37}}]});
        let (rows, _) = parse_page(&v);
        assert_eq!(rows[0].base, "claude-haiku-5-5");
        assert_eq!(rows[0].effort.as_deref(), Some("max"));
    }

    #[test]
    fn the_configured_key_wins_and_blank_means_not_set() {
        assert_eq!(key_from(" k1 ", Some("env".into())), Some("k1".into()));
        assert_eq!(key_from("", Some("env".into())), Some("env".into()));
        assert_eq!(key_from("  ", None), None);
        assert_eq!(key_from("", Some(" ".into())), None);
    }

    #[test]
    fn the_judge_table_shows_the_cheap_high_effort_row_next_to_the_expensive_low_one() {
        let (rows, _) = parse_page(&page());
        let table = judge_table(&rows, &["claude-"], 20);
        assert_eq!(
            table,
            "- claude-haiku-5-5 xhigh: intelligence index 35, $0.1/$0.5 per 1M in/out\n- claude-sonnet-5-5 low: intelligence index 26, $2/$10 per 1M in/out"
        );
        assert_eq!(judge_table(&rows, &["gpt-"], 20), "", "rows without an index are left out");
        assert_eq!(judge_table(&rows, &["claude-"], 1).lines().count(), 1, "the line cap holds");
    }

    /// Calls the live endpoint with the key from ARTIFICIAL_ANALYSIS_API_KEY. Run by hand:
    /// `ARTIFICIAL_ANALYSIS_API_KEY=... cargo test --lib live_fetch -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn live_fetch() {
        let key = key("").expect("set ARTIFICIAL_ANALYSIS_API_KEY");
        let rows = fetch_all(&key).await.unwrap();
        eprintln!("rows {} with index {}", rows.len(), rows.iter().filter(|r| r.index.is_some()).count());
        eprintln!("{}", judge_table(&rows, &["claude-", "gpt-"], 40));
        assert!(rows.len() > 100);
    }

    const LEADERBOARD_SNIPPET: &str = r#"<table><tr><th>Model</th></tr>
<tr><td><button><img alt="Anthropic" src="/img/a.svg"/>Claude Haiku 5.5<!-- --> <span class="font-normal text-neutral-500">Max</span></button></td><td><div class="text-center">37</div></td><td><div class="text-center">$1.87</div></td><td><div class="text-center">14.6</div></td></tr>
<tr><td><button><img alt="OpenAI" src="/img/o.svg"/>GPT-6.3 Astra<!-- --> <span class="font-normal text-neutral-500">Max</span></button></td><td><div class="text-center">64</div></td><td><div class="text-center">$26.54</div></td></tr>
<tr><td><button><img alt="Open" src="/img/x.svg"/>Nemotron 3 Ultra<!-- --> <span class="font-normal text-neutral-500">Reasoning</span></button></td><td><div class="text-center">20</div></td><td><div class="text-center">$0.10</div></td></tr>
<tr><td><button><img alt="Anthropic" src="/img/a.svg"/>Claude Haiku 5.5<!-- --> <span class="font-normal text-neutral-500">Max</span></button></td><td><div class="text-center">37</div></td><td><div class="text-center">$1.87</div></td></tr>
</table>"#;

    #[test]
    fn a_leaderboard_row_gives_its_slug_default_effort_index_and_cost() {
        let rows = parse_leaderboard(LEADERBOARD_SNIPPET);
        assert_eq!(rows.len(), 2, "the reasoning-label row and the repeat are left out");
        assert_eq!(rows[0].base, "claude-haiku-5-5");
        assert_eq!(rows[0].effort.as_deref(), Some("max"));
        assert_eq!(rows[0].index, Some(37.0));
        assert_eq!(rows[0].cost_task, Some(1.87));
        assert_eq!(rows[1].base, "gpt-6-3-astra");
        assert_eq!(rows[1].cost_task, Some(26.54));
    }

    #[test]
    fn names_become_the_api_slugs() {
        assert_eq!(slug_of_name("GPT-6.3 Astra"), "gpt-6-3-astra");
        assert_eq!(slug_of_name("Claude Haiku 5.5"), "claude-haiku-5-5");
        assert_eq!(slug_of_name("GPT-6 Luna"), "gpt-6-luna");
    }

    #[test]
    fn a_cost_only_row_prints_its_cost_per_task() {
        let rows = parse_leaderboard(LEADERBOARD_SNIPPET);
        assert_eq!(judge_table(&rows, &["claude-"], 5), "- claude-haiku-5-5 max: intelligence index 37, $1.87 per task");
    }

    /// Scrapes the live leaderboard page. Run by hand: `cargo test --lib live_leaderboard -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn live_leaderboard() {
        let rows = fetch_leaderboard().await.unwrap();
        eprintln!("rows {}", rows.len());
        eprintln!("{}", judge_table(&rows, &["claude-", "gpt-"], 60));
        assert!(rows.len() > 20);
    }

    #[test]
    fn a_missing_or_old_cache_is_stale() {
        assert!(is_stale(None, 100));
        let c = Cache { fetched_at: 0, source: String::new(), rows: vec![] };
        assert!(!is_stale(Some(&c), STALE_SECS - 1));
        assert!(is_stale(Some(&c), STALE_SECS));
    }
}
