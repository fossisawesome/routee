//! Artificial Analysis benchmarks (audit 8.1, replacing our own weekly probe run). The free V2
//! endpoint lists each model and each effort variant with an intelligence index and a price per
//! million tokens. The judge sees the Claude and GPT rows, so it can weigh "Haiku at xhigh" against
//! "Sonnet at low" by what each one costs. The key is the user's own, set in Models or the
//! ARTIFICIAL_ANALYSIS_API_KEY variable; nothing here ships one.

use serde::{Deserialize, Serialize};
use serde_json::Value;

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
    let num = |p: &str| m.pointer(p).and_then(|v| v.as_f64());
    Some(Row {
        name: m.get("name").and_then(|v| v.as_str()).unwrap_or(&slug).to_string(),
        index: num("/evaluations/artificial_analysis_intelligence_index"),
        price_in: num("/pricing/price_1m_input_tokens"),
        price_out: num("/pricing/price_1m_output_tokens"),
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
            let price = match (r.price_in, r.price_out) {
                (Some(i), Some(o)) => format!("${i}/${o} per 1M in/out"),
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
        assert_eq!(rows[0].index, Some(35.0));
        assert_eq!(rows[2].index, None);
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

    #[test]
    fn a_missing_or_old_cache_is_stale() {
        assert!(is_stale(None, 100));
        let c = Cache { fetched_at: 0, rows: vec![] };
        assert!(!is_stale(Some(&c), STALE_SECS - 1));
        assert!(is_stale(Some(&c), STALE_SECS));
    }
}
