//! Keeps the catalog's capability levels current.
//!
//! - Claude models have a fixed scheme: Opus is frontier, Sonnet strong, Haiku mid, whatever the
//!   version. OpenAI models use published coding benchmarks.
//! - Zen's paid models change often, so routee reads OpenCode Zen's public model list, adds new
//!   paid chat models (switched off), turns off ones that left the list, and asks the router's judge model to rank
//!   every automatic entry from that metadata and routee's own results with it.
//! - When the judge can't run, a cautious estimate from the metadata stands in, labelled as such.
//! - A level you set yourself is pinned and never changed.

use crate::router::{Level, ModelEntry};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Public model list (no key needed): ids, release dates, limits, capabilities, prices.
pub const ZEN_MODELS_URL: &str = "https://opencode.ai/zen/v1/models";

/// The parts of a Zen model listing that matter for ranking.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ZenModel {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub description: String,
    pub family: String,
    pub release_date: String,
    pub knowledge: String,
    pub context: u64,
    pub output: u64,
    pub tools: bool,
    pub reasoning: bool,
    pub vision: Option<bool>,
    pub efforts: Vec<String>,
    pub open_weights: bool,
    pub price_in: Option<f64>,
    pub price_out: Option<f64>,
}

impl ZenModel {
    /// A paid chat model fit for agent work: tool calls and a price. Joins the catalog switched off.
    pub fn is_paid_chat(&self) -> bool {
        self.kind == "chat" && self.tools && self.price_in.is_some_and(|p| p > 0.0)
    }

    fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "description": self.description,
            "family": self.family,
            "released": self.release_date,
            "knowledge_cutoff": self.knowledge,
            "context_tokens": self.context,
            "max_output_tokens": self.output,
            "reasoning": self.reasoning,
            "effort_levels": self.efforts,
            "open_weights": self.open_weights,
            "price_per_mtok_in_out": [self.price_in, self.price_out],
        })
    }
}

/// Parses `GET /zen/v1/models`. Unknown or missing fields are left empty, never an error.
pub fn parse_zen(v: &Value) -> Vec<ZenModel> {
    let s = |m: &Value, p: &str| m.pointer(p).and_then(|x| x.as_str()).unwrap_or_default().to_string();
    let n = |m: &Value, p: &str| m.pointer(p).and_then(|x| x.as_u64()).unwrap_or(0);
    v.get("data")
        .and_then(|d| d.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|m| {
                    let id = s(m, "/id");
                    (!id.is_empty()).then(|| ZenModel {
                        name: s(m, "/name"),
                        kind: s(m, "/type"),
                        description: s(m, "/description"),
                        family: s(m, "/family"),
                        release_date: s(m, "/release_date"),
                        knowledge: s(m, "/knowledge"),
                        context: n(m, "/limit/context"),
                        output: n(m, "/limit/output"),
                        tools: m.pointer("/capabilities/tools/supported").and_then(|x| x.as_bool()).unwrap_or(false),
                        vision: m.pointer("/modalities/input").and_then(Value::as_array)
                            .map(|items| items.iter().any(|kind| kind == "image")),
                        reasoning: m.pointer("/capabilities/reasoning/supported").and_then(|x| x.as_bool()).unwrap_or(false),
                        efforts: m
                            .pointer("/capabilities/reasoning/effort")
                            .and_then(|x| x.as_array())
                            .map(|a| a.iter().filter_map(|e| e.as_str().map(String::from)).collect())
                            .unwrap_or_default(),
                        open_weights: m.get("open_weights").and_then(|x| x.as_bool()).unwrap_or(false),
                        price_in: m.pointer("/cost/text/input/price").and_then(|x| x.as_f64()),
                        price_out: m.pointer("/cost/text/output/price").and_then(|x| x.as_f64()),
                        id,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub async fn fetch_zen() -> anyhow::Result<Vec<ZenModel>> {
    let v: Value = crate::net::client()?
        .get(ZEN_MODELS_URL)
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let list = parse_zen(&v);
    anyhow::ensure!(!list.is_empty(), "the Zen model list was empty");
    Ok(list)
}

/// Claude's tiers don't move between versions (5.5, 5.6, 6, …): the family decides.
pub fn claude_level(id: &str) -> Option<Level> {
    let id = id.to_ascii_lowercase();
    let last = id.rsplit('/').next().unwrap_or(&id);
    let is_claude = last == "opus" || last == "sonnet" || last == "haiku" || last.contains("claude");
    if !is_claude {
        return None;
    }
    if last.contains("opus") {
        Some(Level::Frontier)
    } else if last.contains("sonnet") {
        Some(Level::Strong)
    } else if last.contains("haiku") {
        Some(Level::Mid)
    } else {
        None
    }
}

/// The model name a provider sees, for matching against Zen's list.
fn model_name(e: &ModelEntry) -> &str {
    e.id.rsplit('/').next().unwrap_or(&e.id)
}

/// Entries whose level comes from ranking (the judge or the metadata fallback).
pub fn is_ranked(e: &ModelEntry) -> bool {
    !e.pinned
        && !(e.provider == "claude" && e.id == "default" && e.claude_listed)
        && claude_level(&e.id).is_none()
        && !is_unknown_claude(&e.id)
        && !is_openai_model(e)
}

fn is_openai_model(e: &ModelEntry) -> bool {
    let id = e.id.to_ascii_lowercase();
    let name = id.rsplit('/').next().unwrap_or(&id);
    matches!(e.provider.as_str(), "codex" | "openai")
        || id.split('/').rev().nth(1) == Some("openai")
        || ["gpt-", "chatgpt-", "codex-"].iter().any(|prefix| name.starts_with(prefix))
        || matches!(name.split('-').next(), Some("o1" | "o3" | "o4"))
}

/// Published scores in tenths of a percent. Each benchmark version has its own tier cutoffs.
fn openai_benchmark(id: &str) -> Option<(Level, String)> {
    let id = id.to_ascii_lowercase();
    let name = id.rsplit('/').next()?;
    let name = name.get(..name.len().saturating_sub(11)).filter(|base| {
        name.strip_prefix(*base).and_then(|suffix| suffix.strip_prefix('-'))
            .is_some_and(|date| date.parse::<jiff::civil::Date>().is_ok())
    }).unwrap_or(name);
    let (benchmark, source, score, frontier, strong, mid) = match name {
        // Terminal-Bench 4.1, max effort, from the model pages at https://artificialanalysis.ai/models
        "gpt-6.3-astra" => ("Terminal-Bench 4.1", "Artificial Analysis", 636, 630, 550, 400),
        "gpt-6.2-astra" => ("Terminal-Bench 4.1", "Artificial Analysis", 646, 630, 550, 400),
        "gpt-6.2-sol" => ("Terminal-Bench 4.1", "Artificial Analysis", 601, 630, 550, 400),
        "gpt-6-astra" => ("Terminal-Bench 4.1", "Artificial Analysis", 591, 630, 550, 400),
        "gpt-6.1-sol" | "gpt-6.1-terra" => ("Terminal-Bench 4.1", "Artificial Analysis", 566, 630, 550, 400),
        "gpt-6-sol" => ("Terminal-Bench 4.1", "Artificial Analysis", 434, 630, 550, 400),
        "gpt-6-luna" => ("Terminal-Bench 4.1", "Artificial Analysis", 126, 630, 550, 400),
        // https://openai.com/index/gpt-5-6/
        "gpt-5.6-sol-ultra" => ("Terminal-Bench 2.1", "OpenAI", 919, 900, 850, 750),
        "gpt-5.6-sol" => ("Terminal-Bench 2.1", "OpenAI", 888, 900, 850, 750),
        "gpt-5.6-terra" => ("Terminal-Bench 2.1", "OpenAI", 874, 900, 850, 750),
        "gpt-5.5" => ("Terminal-Bench 2.1", "OpenAI", 856, 900, 850, 750),
        "gpt-5.6-luna" => ("Terminal-Bench 2.1", "OpenAI", 847, 900, 850, 750),
        // https://openai.com/index/introducing-gpt-5-4/
        "gpt-5.4" => ("Terminal-Bench 2.0", "OpenAI", 751, 820, 700, 550),
        // https://openai.com/index/introducing-gpt-5-3-codex/
        "gpt-5.3-codex" => ("Terminal-Bench 2.0", "OpenAI", 773, 820, 700, 550),
        "gpt-5.2-codex" => ("Terminal-Bench 2.0", "OpenAI", 640, 820, 700, 550),
        "gpt-5.2" => ("Terminal-Bench 2.0", "OpenAI", 622, 820, 700, 550),
        // https://openai.com/index/gpt-5-1-codex-max/
        "gpt-5.1-codex-max" => ("Terminal-Bench 2.0", "OpenAI", 581, 820, 700, 550),
        "gpt-5.1-codex" => ("Terminal-Bench 2.0", "OpenAI", 528, 820, 700, 550),
        // https://openai.com/index/introducing-gpt-5-3-codex-spark/
        "gpt-5.3-codex-spark" => ("Terminal-Bench 2.0", "OpenAI", 584, 820, 700, 550),
        // https://openai.com/index/introducing-gpt-5-4-mini-and-nano/
        "gpt-5.4-mini" => ("Terminal-Bench 2.0", "OpenAI", 600, 820, 700, 550),
        "gpt-5.4-nano" => ("Terminal-Bench 2.0", "OpenAI", 463, 820, 700, 550),
        "gpt-5-mini" => ("Terminal-Bench 2.0", "OpenAI", 382, 820, 700, 550),
        // https://openai.com/index/introducing-gpt-5-for-developers/
        "gpt-5" => ("SWE-bench Verified", "OpenAI", 749, 800, 650, 500),
        "o3" => ("SWE-bench Verified", "OpenAI", 691, 800, 650, 500),
        "o4-mini" => ("SWE-bench Verified", "OpenAI", 681, 800, 650, 500),
        "gpt-5-nano" => ("SWE-bench Verified", "OpenAI", 547, 800, 650, 500),
        "gpt-4.1" => ("SWE-bench Verified", "OpenAI", 546, 800, 650, 500),
        "gpt-4.1-mini" => ("SWE-bench Verified", "OpenAI", 236, 800, 650, 500),
        // https://openai.com/index/introducing-upgrades-to-codex/
        "gpt-5-codex" => ("SWE-bench Verified (500 tasks)", "OpenAI", 745, 800, 650, 500),
        // https://openai.com/index/introducing-gpt-5-1-for-developers/
        "gpt-5.1" => ("SWE-bench Verified", "OpenAI", 763, 800, 650, 500),
        _ => return None,
    };
    let level = if score >= frontier {
        Level::Frontier
    } else if score >= strong {
        Level::Strong
    } else if score >= mid {
        Level::Mid
    } else {
        Level::Light
    };
    Some((level, format!("{benchmark}: {}.{}% ({source})", score / 10, score % 10)))
}

pub fn apply_openai_ranks(catalog: &mut [ModelEntry]) {
    for e in catalog.iter_mut().filter(|e| !e.pinned && is_openai_model(e)) {
        let (level, source, note) = match openai_benchmark(&e.id) {
            Some((level, note)) => (level, "benchmark", note),
            None => (Level::Light, "unbenchmarked", "No coding benchmark in routee's catalog. Uses the light fallback unless pinned.".into()),
        };
        e.level = level;
        e.level_by = source.into();
        e.level_note = note;
        e.pending_level = None;
    }
}

/// A Claude model whose family (opus, sonnet, haiku) isn't in the table, such as a new family name.
pub fn is_unknown_claude(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    let last = id.rsplit('/').next().unwrap_or(&id);
    last.contains("claude") && claude_level(&id).is_none()
}

/// Models ranked per judge call. A long catalog in one call can be cut off mid-reply, and then
/// no model gets a ranking.
pub const RANK_BATCH: usize = 8;

pub fn rank_batches<T>(items: &[T]) -> Vec<&[T]> {
    items.chunks(RANK_BATCH).collect()
}

/// Folds the ranking batches: the ranks from every batch that answered, and one message for each
/// batch that didn't. A failed batch leaves its models as they were.
pub fn collect_ranks(batches: Vec<Result<Vec<(String, Level, String)>, String>>) -> (Vec<(String, Level, String)>, Vec<String>) {
    let mut ranks = vec![];
    let mut failed = vec![];
    for batch in batches {
        match batch {
            Ok(r) => ranks.extend(r),
            Err(e) => failed.push(e),
        }
    }
    (ranks, failed)
}

/// The ids of Claude models whose family the table doesn't know, for the report.
pub fn unknown_claude_ids(catalog: &[ModelEntry]) -> Vec<String> {
    catalog.iter().filter(|m| is_unknown_claude(&m.id)).map(|m| m.id.clone()).collect()
}

/// The override name for a listed Codex model: its own id (`/gpt-x-codex`), or `codex-<id>` when
/// that's taken or means something else.
fn available_alias(id: &str, taken: &[String], provider: &str) -> String {
    let base = id.to_ascii_lowercase();
    let free = |a: &str| !RESERVED.contains(&a) && !taken.iter().any(|t| t.eq_ignore_ascii_case(a));
    [base.clone(), format!("{provider}-{base}")]
        .into_iter()
        .chain((2..).map(|i| format!("{provider}-{base}{i}")))
        .find(|a| free(a))
        .unwrap()
}

/// Refreshes the Claude picker entries while leaving custom, unadvertised IDs usable.
pub fn sync_claude(catalog: &mut Vec<ModelEntry>, models: &[crate::claude::ClaudeModel]) -> SyncReport {
    let mut report = SyncReport::default();
    if models.is_empty() {
        return report;
    }
    for entry in catalog.iter_mut().filter(|e| e.provider == "claude") {
        // Older catalogs shipped these three aliases before discovery was available.
        if (entry.claude_listed || matches!(entry.id.as_str(), "opus" | "sonnet" | "haiku"))
            && entry.enabled && !models.iter().any(|m| m.value == entry.id)
        {
            entry.enabled = false;
            entry.unlisted = true;
            report.turned_off.push(entry.alias.clone());
        }
    }
    for model in models {
        let index = match catalog.iter().position(|e| e.id == model.value) {
            Some(i) if catalog[i].provider == "claude" => i,
            Some(_) => continue,
            None => {
                let taken: Vec<_> = catalog.iter().map(|e| e.alias.clone()).collect();
                let name = model.value.trim_end_matches("[1m]");
                let alias = available_alias(name, &taken, "claude");
                report.added.push(alias.clone());
                catalog.push(ModelEntry { id: model.value.clone(), alias, provider: "claude".into(),
                    level: Level::Strong, ..Default::default() });
                catalog.len() - 1
            }
        };
        let entry = &mut catalog[index];
        entry.claude_listed = true;
        entry.efforts.clone_from(&model.supported_effort_levels);
        if entry.unlisted {
            entry.unlisted = false;
            entry.enabled = true;
            report.back.push(entry.alias.clone());
        }
        apply_fixed(std::slice::from_mut(entry));
        if !entry.pinned && entry.id == "default" {
            entry.level = model.resolved_model.as_deref().and_then(claude_level).unwrap_or(Level::Strong);
            entry.level_by = "family".into();
            entry.level_note = "Claude Code's default model".into();
        }
    }
    report
}

#[cfg(test)]
#[test]
fn claude_sync_preserves_settings_and_tracks_picker_changes() {
    let model = |value: &str| crate::claude::ClaudeModel {
        value: value.into(), resolved_model: None, supported_effort_levels: vec!["high".into()],
    };
    let mut catalog = crate::router::default_catalog();
    let opus = catalog.iter_mut().find(|e| e.id == "opus").unwrap();
    opus.enabled = false;
    opus.alias = "my-opus".into();
    opus.level = Level::Mid;
    opus.pinned = true;
    catalog.push(ModelEntry { id: "custom".into(), provider: "claude".into(), ..Default::default() });
    let first = sync_claude(&mut catalog, &[model("opus"), model("claude-new[1m]")]);
    assert_eq!(first.added, ["claude-new"]);
    assert_eq!(first.turned_off, ["sonnet", "haiku"]);
    let opus = catalog.iter().find(|e| e.id == "opus").unwrap();
    assert_eq!((opus.enabled, opus.alias.as_str(), opus.level), (false, "my-opus", Level::Mid));
    assert!(catalog.iter().find(|e| e.id == "custom").unwrap().enabled);
    let second = sync_claude(&mut catalog, &[model("opus"), model("sonnet")]);
    assert_eq!(second.turned_off, ["claude-new"]);
    assert_eq!(second.back, ["sonnet"]);
    let third = sync_claude(&mut catalog, &[model("sonnet"), model("claude-new[1m]")]);
    assert_eq!(third.back, ["claude-new"]);
    let fourth = sync_claude(&mut catalog, &[model("opus"), model("sonnet"), model("claude-new[1m]")]);
    assert!(fourth.back.is_empty());
    assert!(!catalog.iter().find(|e| e.id == "opus").unwrap().enabled);
}

/// Brings the Codex part of the catalog in line with the models Codex lists (never called with an
/// empty list). Listed models use their benchmark tier. Models that leave the list are turned off.
/// New entries go at the front, so Codex leads the catalog. A `codex/default` entry from an older
/// catalog is dropped: routee no longer lists Codex's default as a model.
pub fn sync_codex(catalog: &mut Vec<ModelEntry>, models: &[crate::codex::CodexModel]) -> SyncReport {
    let mut r = SyncReport::default();
    catalog.retain(|e| e.id != "codex/default");
    for e in catalog.iter_mut().filter(|e| e.provider == "codex") {
        let listed = models.iter().any(|m| format!("codex/{}", m.id) == e.id);
        if !listed && !e.unlisted {
            e.unlisted = true;
            if e.enabled {
                e.enabled = false;
                r.turned_off.push(e.alias.clone());
            }
        } else if listed && e.unlisted {
            e.unlisted = false;
            e.enabled = true;
            r.back.push(e.alias.clone());
        }
    }
    let mut at = 0;
    // The default first, so it leads the Codex entries.
    let mut ordered: Vec<&crate::codex::CodexModel> = models.iter().collect();
    ordered.sort_by_key(|m| !m.is_default);
    for m in ordered {
        let id = format!("codex/{}", m.id);
        if let Some(e) = catalog.iter_mut().find(|e| e.id == id) {
            e.efforts = m.efforts.clone();
            e.vision = m.vision.or(e.vision);
            continue;
        }
        let taken: Vec<String> = catalog.iter().map(|e| e.alias.clone()).collect();
        let alias = available_alias(&m.id, &taken, "codex");
        r.added.push(alias.clone());
        let entry = ModelEntry { id, alias, provider: "codex".into(), enabled: true, vision: m.vision, efforts: m.efforts.clone(), ..Default::default() };
        at = at.min(catalog.len());
        catalog.insert(at, entry);
        at += 1;
    }
    apply_openai_ranks(catalog);
    r
}

/// A cautious estimate from metadata alone, for when the judge can't run. Never frontier.
pub fn metadata_level(m: &ZenModel, today: jiff::civil::Date) -> (Level, String) {
    let id = m.id.to_ascii_lowercase();
    // Whole name parts only: "gemini" contains "mini", "polite" contains "lite".
    let parts: Vec<&str> = id.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    if ["lightning", "nano", "lite", "mini", "tiny", "small"].iter().any(|w| parts.contains(w)) {
        return (Level::Light, "name marks a small, fast model".into());
    }
    if let Some(active) = parts.iter().find_map(|p| p.strip_prefix('a')?.strip_suffix('b')?.parse::<u32>().ok()) {
        return (if active <= 8 { Level::Light } else { Level::Mid }, format!("mixture of experts, {active}B active parameters"));
    }
    if let Some(b) = param_billions(&id) {
        if b <= 15 {
            return (Level::Light, format!("about {b}B parameters"));
        }
        if b <= 80 {
            return (Level::Mid, format!("about {b}B parameters"));
        }
    }
    let months = m.release_date
        .parse::<jiff::civil::Date>()
        .map(|d| (today.duration_since(d).as_hours() / 24 / 30) as i64)
        .unwrap_or(99);
    let window = if m.price_out.is_some_and(|p| p >= 5.0) { 12 } else { 6 };
    if m.reasoning && m.context >= 200_000 && (0..=window).contains(&months) {
        return (Level::Strong, format!("reasoning model from the last {} months, {}k context", months.max(1), m.context / 1000));
    }
    if m.reasoning {
        return (Level::Mid, "reasoning model, older or with a shorter context".into());
    }
    if m.context == 0 && m.release_date.is_empty() && m.price_out.is_none() {
        return (Level::Light, "no capability metadata yet".into());
    }
    (Level::Mid, "no strong signal either way".into())
}

/// "flint-40b" → 40.
fn param_billions(id: &str) -> Option<u32> {
    id.split(|c: char| c == '-' || c == '_' || c == '.')
        .find_map(|t| t.strip_suffix('b').and_then(|n| n.parse::<u32>().ok()))
}

/// Words that mean something else as `/overrides`.
const RESERVED: &[&str] = &["go", "light", "mid", "strong", "frontier", "low", "medium", "med", "high", "xhigh", "max"];

/// A short, unique override name for a new model: "nemotron-3.5-lightning-free" → "lightning"
/// when "nemotron" is taken.
pub fn alias_for(id: &str, taken: &[String]) -> String {
    let base = id.trim_end_matches("-free");
    let words: Vec<&str> = base.split('-').filter(|w| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphabetic())).collect();
    let mut tries: Vec<String> = vec![];
    if let Some(f) = words.first() {
        tries.push(f.to_string());
    }
    if let Some(l) = words.last() {
        tries.push(l.to_string());
    }
    if words.len() >= 2 {
        tries.push(format!("{}-{}", words[0], words[words.len() - 1]));
    }
    tries.push(base.to_string());
    let free = |a: &str| !RESERVED.contains(&a) && !taken.iter().any(|t| t.eq_ignore_ascii_case(a));
    if let Some(a) = tries.into_iter().find(|a| free(a)) {
        return a.to_ascii_lowercase();
    }
    (2..).map(|i| format!("{base}{i}")).find(|a| free(a)).unwrap()
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct SyncReport {
    pub added: Vec<String>,
    pub turned_off: Vec<String>,
    pub back: Vec<String>,
    /// (old, new) when the judge model itself left the list.
    pub judge_replaced: Option<(String, String)>,
}

/// Brings the Zen part of the catalog in line with Zen's list. Never called with an empty list.
pub fn sync_catalog(catalog: &mut Vec<ModelEntry>, zen: &[ZenModel], judge_model: &mut String, today: jiff::civil::Date) -> SyncReport {
    let mut r = SyncReport::default();
    let paid: Vec<&ZenModel> = zen.iter().filter(|m| m.is_paid_chat()).collect();
    let is_listed = |name: &str| paid.iter().any(|m| m.id == name);

    // Models that left the list are turned off. One that comes back stays off: paid models are only
    // ever turned on by the user.
    for e in catalog.iter_mut().filter(|e| e.provider == "zen") {
        let listed = is_listed(model_name(e));
        if !listed && !e.unlisted {
            e.unlisted = true;
            if e.enabled {
                e.enabled = false;
                r.turned_off.push(e.alias.clone());
            }
        } else if listed && e.unlisted {
            e.unlisted = false;
        }
    }

    // Each Zen model's effort levels and prices come from Zen's metadata.
    for e in catalog.iter_mut().filter(|e| e.provider == "zen") {
        if let Some(z) = zen.iter().find(|z| z.id == model_name(e)) {
            e.efforts = z.efforts.clone();
            e.vision = z.vision.or(e.vision);
            e.tools = Some(z.tools);
            e.reasoning = Some(z.reasoning);
            if z.context > 0 { e.context_tokens = z.context; }
            e.price_in = z.price_in;
            e.price_out = z.price_out;
        }
    }

    // New paid models join switched off, with a metadata estimate until the judge ranks them.
    for m in &paid {
        let id = format!("zen/{}", m.id);
        if catalog.iter().any(|e| e.id == id) {
            continue;
        }
        let taken: Vec<String> = catalog.iter().map(|e| e.alias.clone()).collect();
        let (level, why) = metadata_level(m, today);
        let alias = alias_for(&m.id, &taken);
        r.added.push(alias.clone());
        catalog.push(ModelEntry {
            id,
            alias,
            provider: "zen".into(),
            level,
            enabled: false,
            level_by: "metadata".into(),
            level_note: why,
            efforts: m.efforts.clone(),
            vision: m.vision, tools: Some(m.tools), reasoning: Some(m.reasoning), context_tokens: m.context,
            price_in: m.price_in,
            price_out: m.price_out,
            ..Default::default()
        });
    }

    // If the judge model itself left Zen, the judge goes back to automatic (Haiku or GPT Luna).
    // routee doesn't use free models, so none is picked to take over.
    if let Some(name) = judge_model.strip_prefix("zen/") {
        if !zen.iter().any(|m| m.id == name) {
            r.judge_replaced = Some((judge_model.clone(), "automatic".into()));
            judge_model.clear();
        }
    }
    r
}

/// Fixed tiers for Claude models, unless pinned.
pub fn apply_fixed(catalog: &mut [ModelEntry]) {
    for e in catalog.iter_mut().filter(|e| !e.pinned) {
        if let Some(l) = claude_level(&e.id) {
            e.level = l;
            e.level_by = "family".into();
            e.level_note = "Claude tiers are fixed: Opus frontier, Sonnet strong, Haiku mid".into();
        } else if is_unknown_claude(&e.id) {
            e.level = Level::Strong;
            e.level_by = "unknown claude family".into();
            e.level_note = "Claude family not in routee's table yet: kept at strong, and not ranked by the judge".into();
        }
    }
}

/// How a model has done in routee, sent to the judge as evidence.
#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ModelStats {
    /// Exponentially weighted observations, decaying with a week of inactivity.
    pub recent_runs: f64,
    pub recent_losses: f64,
    pub recent_ms: f64,
    pub observed_at: i64,
    pub ok: u32,
    pub failed: u32,
    pub refused: u32,
    pub unavailable: u32,
    /// Judge and ranking calls this model answered (audit 6.4). Not a result of its coding work,
    /// so the ranking prompt leaves it out.
    pub judge_calls: u32,
    pub judge_failures: u32,
    pub judge_ms: u64,
    /// Estimated tokens sent to and read from this model as judge (about four characters a token;
    /// the CLI runners don't report usage for these calls).
    pub judge_in_tokens: u64,
    pub judge_out_tokens: u64,
}

/// A rough token count for a text: four characters a token, rounded up.
pub fn estimate_tokens(text: &str) -> u64 {
    (text.chars().count() as u64).div_ceil(4)
}

impl ModelStats {
    fn weight(&self, now: i64) -> f64 {
        0.5_f64.powf((now - self.observed_at).max(0) as f64 / 604800.0)
    }

    pub fn observe(&mut self, now: i64, loss: bool, ms: u64) {
        let keep = 0.94 * self.weight(now);
        self.recent_runs = keep * self.recent_runs + 1.0;
        self.recent_losses = keep * self.recent_losses + if loss { 1.0 } else { 0.0 };
        self.recent_ms = keep * self.recent_ms + ms as f64;
        self.observed_at = now;
    }

    pub fn reliability(&self, now: i64) -> i32 {
        let k = self.weight(now);
        let n = self.recent_runs * k;
        (1000.0 * (0.5 * n - self.recent_losses * k) / (n + 4.0)) as i32
    }

    pub fn slow(&self, now: i64) -> i32 {
        (self.recent_ms * self.weight(now) / (self.recent_runs + 4.0) / 1000.0).min(90.0) as i32
    }

    pub fn struggling(&self, now: i64) -> bool {
        self.recent_runs * self.weight(now) >= 6.0 && self.recent_losses * 2.0 >= self.recent_runs
    }

    /// Counts one judge call: what was sent, and the reply if there was one (audit 6.4).
    pub fn add_judge_call(&mut self, sent: &str, reply: Option<&str>) {
        self.judge_calls += 1;
        self.judge_in_tokens += estimate_tokens(sent);
        self.judge_out_tokens += reply.map(estimate_tokens).unwrap_or(0);
    }

    /// The counts of its coding work, without the judge calls.
    pub fn coding_only(self) -> ModelStats {
        ModelStats { judge_calls: 0, judge_failures: 0, judge_ms: 0, judge_in_tokens: 0, judge_out_tokens: 0, ..self }
    }
}

/// The judge's instructions and the models to rank.
pub fn rank_prompt(to_rank: &[(&ModelEntry, Option<&ZenModel>)], stats: &BTreeMap<String, ModelStats>) -> String {
    let models: Vec<Value> = to_rank
        .iter()
        .map(|(e, meta)| {
            let mut v = json!({"id": e.id});
            if let Some(m) = meta {
                v["metadata"] = m.to_json();
            }
            if let Some(s) = stats.get(&e.id).filter(|s| s.coding_only() != ModelStats::default()) {
                v["routee_results"] = json!({"turns_done": s.ok, "failed": s.failed, "refused": s.refused, "unavailable": s.unavailable});
            }
            v
        })
        .collect();
    format!(
        "You rank AI coding models for a router. Give each model a capability level: the hardest coding work it handles well.\n\n\
         Levels:\n\
         - light: small, contained edits, lookups, boilerplate, simple questions.\n\
         - mid: everyday features and bug fixes within one area of a codebase.\n\
         - strong: multi-file features, tricky debugging, careful design work.\n\
         - frontier: the hardest and widest work: large refactors, architecture, subtle concurrency or security bugs.\n\n\
         Fixed anchors, not to be ranked: Claude Opus is frontier, Claude Sonnet is strong, Claude Haiku is mid.\n\n\
         Many of these models are newer than your training data. Judge from the metadata given (release date, context size, \
         reasoning support and effort levels, description, open weights) and from what you know of the model family. \
         routee_results, when present, are real outcomes in this app: failures and refusals count against a model. \
         When unsure, choose the lower level.\n\n\
         Models:\n{}\n\n\
         Reply with JSON only, one entry per model, using the ids exactly as given:\n\
         {{\"ranks\":[{{\"id\":\"<id>\",\"level\":\"light|mid|strong|frontier\",\"why\":\"<one short line>\"}}]}}",
        serde_json::to_string_pretty(&models).unwrap_or_default()
    )
}

/// Reads the judge's reply. Entries with an unknown level are dropped; no valid entry is an error.
pub fn parse_ranks(text: &str) -> Result<Vec<(String, Level, String)>, String> {
    // The same scanner as the judge's: the last object with a "ranks" list wins, so a stray brace
    // after the answer does not break it.
    let mut last_err = "no JSON in the reply".to_string();
    let mut found = None;
    for obj in crate::router::json_objects(text).into_iter().rev() {
        match serde_json::from_str::<Value>(obj) {
            Ok(v) if v.get("ranks").is_some() => {
                found = Some(v);
                break;
            }
            Ok(_) => last_err = "no \"ranks\" list".into(),
            Err(e) => last_err = format!("bad JSON: {e}"),
        }
    }
    let v = found.ok_or(last_err)?;
    let list = v.get("ranks").and_then(|r| r.as_array()).ok_or("no \"ranks\" list")?;
    let out: Vec<(String, Level, String)> = list
        .iter()
        .filter_map(|r| {
            let id = r.get("id")?.as_str()?.to_string();
            let level = Level::parse(r.get("level")?.as_str()?)?;
            let why = r.get("why").and_then(|w| w.as_str()).unwrap_or("").chars().take(160).collect();
            Some((id, level, why))
        })
        .collect();
    if out.is_empty() {
        return Err("no usable ranks".into());
    }
    Ok(out)
}

/// Applies ranks to unpinned, ranked entries. Returns how many changed level.
pub fn apply_ranks(catalog: &mut [ModelEntry], ranks: &[(String, Level, String)], by: &str) -> usize {
    let mut changed = 0;
    for (id, level, why) in ranks {
        if let Some(e) = catalog.iter_mut().find(|e| &e.id == id && is_ranked(e)) {
            if e.level != *level {
                changed += 1;
            }
            e.level = *level;
            e.level_by = by.into();
            e.level_note = why.clone();
        }
    }
    changed
}

/// How many ranking changes a model's history keeps.
const RANK_HISTORY_MAX: usize = 10;

/// `apply_ranks` with hysteresis (audit 8.3). A model that already has a judge ranking moves to a
/// different level only when two rankings in a row say so; the first one is held as
/// `pending_level`. A model with only an estimate takes the judge's level at once. Each move is
/// written to `rank_history` with its reason. Returns how many levels changed.
pub fn apply_ranks_steady(catalog: &mut [ModelEntry], ranks: &[(String, Level, String)], today: &str) -> usize {
    let mut changed = 0;
    for (id, level, why) in ranks {
        let Some(e) = catalog.iter_mut().find(|e| &e.id == id && is_ranked(e)) else { continue };
        let had_judge_rank = e.level_by == "judge";
        if e.level == *level {
            e.pending_level = None;
        } else if !had_judge_rank || e.pending_level == Some(*level) {
            e.rank_history.push(format!("{today}: {} to {} ({})", e.level.as_str(), level.as_str(), why));
            if e.rank_history.len() > RANK_HISTORY_MAX {
                e.rank_history.remove(0);
            }
            e.level = *level;
            e.pending_level = None;
            changed += 1;
        } else {
            e.pending_level = Some(*level);
            continue;
        }
        e.level_by = "judge".into();
        e.level_note = why.clone();
    }
    changed
}

/// The judges that may rank this batch: the chain without any model that is in the batch, so a
/// model never ranks itself (audit 8.2). When every judge is in the batch, the chain stands.
pub fn rank_judges(chain: &[String], batch_ids: &[String]) -> Vec<String> {
    let others: Vec<String> = chain.iter().filter(|m| !batch_ids.contains(m)).cloned().collect();
    if others.is_empty() { chain.to_vec() } else { others }
}

/// Copies each model's context window from the provider's metadata (audit 5.5).
pub fn apply_context(catalog: &mut [ModelEntry], zen: &[ZenModel]) {
    for e in catalog.iter_mut() {
        if let Some(m) = meta_for(e, zen).filter(|m| m.context > 0) {
            e.context_tokens = m.context;
        }
    }
}

/// Metadata for a catalog entry, when Zen lists its model.
pub fn meta_for<'a>(e: &ModelEntry, zen: &'a [ZenModel]) -> Option<&'a ZenModel> {
    zen.iter().find(|m| m.id == model_name(e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::router::default_catalog;

    #[test]
    fn repeated_failures_lower_priority_until_the_sample_ages_out() {
        let mut s = ModelStats::default();
        for _ in 0..10 { s.observe(100, true, 6000); }
        assert!(s.struggling(100));
        assert!(s.reliability(100) < 0);
        assert!(!s.struggling(100 + 604800 * 2));
        assert_eq!(s.reliability(100 + 604800 * 20), 0);
    }

    fn zen() -> Vec<ZenModel> {
        parse_zen(&serde_json::from_str(include_str!("testdata/zen_models.json")).unwrap())
    }

    fn today() -> jiff::civil::Date {
        jiff::civil::date(2026, 12, 3)
    }

    #[test]
    fn an_unknown_claude_family_is_not_judge_ranked_and_gets_a_fixed_level() {
        let mut e = default_catalog().into_iter().find(|m| m.provider == "claude").unwrap();
        e.id = "claude-fable-5-2".into();
        e.pinned = false;
        assert!(is_unknown_claude(&e.id));
        assert!(!is_ranked(&e), "the judge must not rank a family routee doesn't know");
        let mut cat = vec![e];
        apply_fixed(&mut cat);
        assert_eq!(cat[0].level, Level::Strong);
        assert_eq!(cat[0].level_by, "unknown claude family");
        let known = default_catalog().into_iter().find(|m| m.provider == "claude").unwrap();
        assert!(!is_unknown_claude(&known.id) || claude_level(&known.id).is_none());
    }

    #[test]
    fn a_failed_batch_keeps_the_others_and_is_reported() {
        let ok = Ok(vec![("a".to_string(), Level::Mid, "x".to_string())]);
        let (ranks, failed) = collect_ranks(vec![ok.clone(), Err("bad JSON: cut off".into()), ok]);
        assert_eq!(ranks.len(), 2, "the batches that answered still apply");
        assert_eq!(failed, vec!["bad JSON: cut off".to_string()]);
    }

    #[test]
    fn unknown_claude_families_are_listed_for_the_report() {
        let mut e = default_catalog().into_iter().find(|m| m.provider == "claude").unwrap();
        e.id = "claude-fable-5-2".into();
        let known = default_catalog().into_iter().find(|m| m.provider == "claude" && claude_level(&m.id).is_some()).unwrap();
        assert_eq!(unknown_claude_ids(&[e.clone(), known]), vec!["claude-fable-5-2".to_string()]);
    }

    #[test]
    fn ranking_goes_in_batches_of_eight() {
        let items: Vec<u32> = (0..20).collect();
        let sizes: Vec<usize> = rank_batches(&items).iter().map(|b| b.len()).collect();
        assert_eq!(sizes, vec![8, 8, 4]);
        assert!(rank_batches::<u32>(&[]).is_empty());
    }

    fn ranked_entry(id: &str, level: Level, level_by: &str) -> ModelEntry {
        ModelEntry { id: id.into(), alias: id.into(), provider: "zen".into(), level, level_by: level_by.into(), ..ModelEntry::default() }
    }

    #[test]
    fn a_changed_ranking_needs_a_second_vote_before_it_moves_a_model() {
        let mut cat = vec![ranked_entry("zen/a", Level::Mid, "judge")];
        let up = vec![("zen/a".to_string(), Level::Strong, "better".to_string())];
        assert_eq!(apply_ranks_steady(&mut cat, &up, "2026-12-12"), 0, "one vote only waits");
        assert_eq!((cat[0].level, cat[0].pending_level), (Level::Mid, Some(Level::Strong)));
        assert_eq!(apply_ranks_steady(&mut cat, &up, "2026-12-13"), 1, "the second agreeing vote moves it");
        assert_eq!((cat[0].level, cat[0].pending_level), (Level::Strong, None));
        assert_eq!(cat[0].rank_history.len(), 1);
        assert!(cat[0].rank_history[0].contains("mid to strong") && cat[0].rank_history[0].contains("better"));
    }

    #[test]
    fn a_vote_that_flips_back_clears_the_wait() {
        let mut cat = vec![ranked_entry("zen/a", Level::Mid, "judge")];
        apply_ranks_steady(&mut cat, &[("zen/a".into(), Level::Strong, "x".into())], "d1");
        apply_ranks_steady(&mut cat, &[("zen/a".into(), Level::Mid, "x".into())], "d2");
        assert_eq!((cat[0].level, cat[0].pending_level), (Level::Mid, None), "a disagreeing day ends the streak");
        // Two different votes in a row don't add up either.
        apply_ranks_steady(&mut cat, &[("zen/a".into(), Level::Strong, "x".into())], "d3");
        apply_ranks_steady(&mut cat, &[("zen/a".into(), Level::Light, "x".into())], "d4");
        assert_eq!((cat[0].level, cat[0].pending_level), (Level::Mid, Some(Level::Light)));
    }

    #[test]
    fn an_estimate_gives_way_to_the_first_judge_ranking_at_once() {
        let mut cat = vec![ranked_entry("zen/a", Level::Mid, "metadata")];
        assert_eq!(apply_ranks_steady(&mut cat, &[("zen/a".into(), Level::Strong, "x".into())], "d"), 1);
        assert_eq!((cat[0].level, cat[0].level_by.as_str()), (Level::Strong, "judge"));
    }

    #[test]
    fn rank_history_keeps_the_last_ten() {
        let mut cat = vec![ranked_entry("zen/a", Level::Mid, "metadata")];
        for i in 0..14 {
            let to = if i % 2 == 0 { Level::Strong } else { Level::Mid };
            cat[0].level_by = "metadata".into();
            apply_ranks_steady(&mut cat, &[("zen/a".into(), to, format!("n{i}"))], "d");
        }
        assert_eq!(cat[0].rank_history.len(), 10);
        assert!(cat[0].rank_history.last().unwrap().contains("n13"));
    }

    #[test]
    fn a_model_does_not_rank_itself() {
        let chain = vec!["zen/a".to_string(), "haiku".to_string()];
        assert_eq!(rank_judges(&chain, &["zen/a".to_string(), "zen/b".to_string()]), vec!["haiku".to_string()]);
        assert_eq!(rank_judges(&chain, &["zen/b".to_string()]), chain);
        assert_eq!(rank_judges(&["zen/a".to_string()], &["zen/a".to_string()]), vec!["zen/a".to_string()], "the only judge still runs");
    }

    #[test]
    fn context_windows_come_from_the_provider_metadata() {
        let z = zen();
        let first = z.first().expect("test data has models");
        let mut cat = vec![ranked_entry(&format!("zen/{}", first.id), Level::Mid, "")];
        apply_context(&mut cat, &z);
        assert_eq!(cat[0].context_tokens, first.context);
        let mut other = vec![ranked_entry("zen/not-listed", Level::Mid, "")];
        other[0].context_tokens = 5;
        apply_context(&mut other, &z);
        assert_eq!(other[0].context_tokens, 5, "an unlisted model keeps what it had");
    }

    #[test]
    fn a_judge_call_is_counted_with_estimated_tokens() {
        let mut s = ModelStats::default();
        s.add_judge_call(&"x".repeat(401), Some(&"y".repeat(40)));
        s.add_judge_call("abc", None);
        assert_eq!((s.judge_calls, s.judge_in_tokens, s.judge_out_tokens), (2, 101 + 1, 10), "a failed call adds its input and no output");
        assert_eq!(s.coding_only(), ModelStats::default());
        assert_eq!(estimate_tokens(""), 0);
    }

    #[test]
    fn judge_calls_do_not_count_as_coding_results_in_the_ranking_prompt() {
        let e = ranked_entry("zen/a", Level::Mid, "");
        let mut stats = BTreeMap::new();
        stats.insert("zen/a".to_string(), ModelStats { judge_calls: 9, ..ModelStats::default() });
        assert!(!rank_prompt(&[(&e, None)], &stats).contains("turns_done"));
        stats.insert("zen/a".to_string(), ModelStats { failed: 1, judge_calls: 9, ..ModelStats::default() });
        assert!(rank_prompt(&[(&e, None)], &stats).contains("turns_done"));
    }

    #[test]
    fn ranks_are_read_from_the_reply_even_with_a_stray_brace() {
        let reply = "{\"ranks\":[{\"id\":\"a\",\"level\":\"mid\",\"why\":\"x\"}]} (see the note {above})";
        let r = parse_ranks(reply).unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].0, "a");
    }

    #[test]
    fn a_size_word_inside_another_word_does_not_mark_a_small_model() {
        let base = zen().into_iter().next().unwrap();
        for id in ["gemini-2.5-flash", "elite-model-9", "polite-7"] {
            let m = ZenModel { id: id.into(), ..base.clone() };
            let (level, _) = metadata_level(&m, today());
            assert_ne!(level, Level::Light, "{id} is not a small model");
        }
        let m = ZenModel { id: "gpt-x-mini".into(), ..base.clone() };
        assert_eq!(metadata_level(&m, today()).0, Level::Light, "a whole-word size marker still counts");
    }

    #[test]
    fn codex_models_lead_the_catalog_and_no_codex_default_is_added() {
        use crate::codex::CodexModel;
        let mut cat = default_catalog();
        let models = vec![
            CodexModel { vision: None, id: "gpt-5.4-mini".into(), name: "mini".into(), is_default: false, efforts: vec![] },
            CodexModel { vision: None, id: "gpt-x-codex".into(), name: "codex".into(), is_default: true, efforts: vec!["low".into(), "high".into()] },
        ];
        let r = sync_codex(&mut cat, &models);
        assert_eq!(r.added, vec!["gpt-x-codex", "gpt-5.4-mini"]);
        assert_eq!(cat[0].id, "codex/gpt-x-codex", "the default leads the Codex entries");
        assert_eq!((cat[0].level, cat[0].level_by.as_str()), (Level::Light, "unbenchmarked"));
        assert!(!is_ranked(&cat[0]));
        assert_eq!(cat[1].level, Level::Mid);
        assert_eq!(cat[1].level_by, "benchmark");
        assert!(!is_ranked(&cat[1]));
        assert!(cat.iter().all(|e| e.id != "codex/default"), "codex/default is not a catalog entry");
        assert!(r.turned_off.is_empty());

        // A model that leaves the list is turned off. Becoming the default preserves the benchmark tier.
        let r = sync_codex(&mut cat, &[CodexModel { vision: None, id: "gpt-5.4-mini".into(), name: "mini".into(), is_default: true, efforts: vec!["low".into(), "high".into()] }]);
        assert_eq!(r.turned_off, vec!["gpt-x-codex"]);
        let mini = cat.iter().find(|e| e.id == "codex/gpt-5.4-mini").unwrap();
        assert_eq!(mini.level, Level::Mid);
        let old = cat.iter().find(|e| e.id == "codex/gpt-x-codex").unwrap();
        assert!(!old.enabled);
    }

    #[test]
    fn openai_benchmarks_replace_estimates_and_respect_pins() {
        let mut cat = vec![
            ranked_entry("openrouter/openai/gpt-6.3-astra-2026-12-11", Level::Mid, "judge"),
            ranked_entry("openai/gpt-6-luna", Level::Frontier, "judge"),
            ranked_entry("codex/gpt-5.4-mini", Level::Frontier, "codex"),
            ranked_entry("openai/gpt-unpublished", Level::Frontier, "judge"),
            ranked_entry("zen/big-pickle", Level::Strong, "judge"),
        ];
        cat[0].pending_level = Some(Level::Light);
        cat[2].pinned = true;
        apply_openai_ranks(&mut cat);
        assert_eq!((cat[0].level, cat[0].level_by.as_str()), (Level::Frontier, "benchmark"));
        assert_eq!(cat[0].level_note, "Terminal-Bench 4.1: 63.6% (Artificial Analysis)");
        assert_eq!(cat[0].pending_level, None);
        assert_eq!(cat[1].level, Level::Light);
        assert_eq!(cat[2].level, Level::Frontier);
        assert_eq!((cat[3].level, cat[3].level_by.as_str()), (Level::Light, "unbenchmarked"));
        assert!(cat[..4].iter().all(|e| !is_ranked(e)));
        assert!(is_ranked(&cat[4]));
        cat[2].pinned = false;
        apply_openai_ranks(&mut cat);
        assert_eq!((cat[2].level, cat[2].level_by.as_str()), (Level::Mid, "benchmark"));
    }

    #[test]
    fn codex_aliases_avoid_reserved_and_taken_names() {
        assert_eq!(available_alias("GPT-Y", &[], "codex"), "gpt-y");
        assert_eq!(available_alias("max", &[], "codex"), "codex-max");
        assert_eq!(available_alias("gpt-y", &["gpt-y".into()], "codex"), "codex-gpt-y");
    }

    #[test]
    fn only_paid_chat_models_with_tools_are_picked_out_of_the_zen_list() {
        let z = zen();
        let paid: Vec<&str> = z.iter().filter(|m| m.is_paid_chat()).map(|m| m.id.as_str()).collect();
        assert_eq!(paid, vec!["gpt-6.1-sol"], "free, decision and embedding models are left out");
        let pickle = z.iter().find(|m| m.id == "big-pickle").unwrap();
        assert_eq!(pickle.context, 200_000);
        assert!(pickle.reasoning && pickle.tools);
    }

    #[test]
    fn claude_tiers_follow_the_family_not_the_version() {
        assert_eq!(claude_level("opus"), Some(Level::Frontier));
        assert_eq!(claude_level("anthropic/claude-sonnet-6-1"), Some(Level::Strong));
        assert_eq!(claude_level("openrouter/anthropic/claude-haiku-5.5"), Some(Level::Mid));
        assert_eq!(claude_level("zen/claude-opus-5-5"), Some(Level::Frontier));
        assert_eq!(claude_level("zen/big-pickle"), None);
        assert_eq!(claude_level("openai/sonnet-like"), None);
    }

    #[test]
    fn free_zen_models_never_join_the_catalog() {
        let mut cat = default_catalog();
        let mut judge = String::new();
        let r = sync_catalog(&mut cat, &zen(), &mut judge, today());
        assert_eq!(r.added.len(), 1, "only the paid chat model joins: {:?}", r.added);
        assert!(!cat.iter().any(|e| crate::router::is_free_zen_id(&e.id)), "no free model is added");
    }

    #[test]
    fn paid_zen_models_join_switched_off_and_never_switch_themselves_on() {
        let mut cat = default_catalog();
        let mut judge = String::new();
        let r = sync_catalog(&mut cat, &zen(), &mut judge, today());
        let sol = cat.iter().find(|e| e.id == "zen/gpt-6.1-sol").expect("the paid chat model joins");
        assert!(!sol.enabled, "paid models are off by default");
        assert_eq!((sol.price_in, sol.price_out), (Some(2.0), Some(10.0)), "its price is kept for costing turns");
        assert_eq!(sol.provider, "zen");
        assert!(r.added.contains(&sol.alias));
        // Not a chat model with tools: left out.
        assert!(!cat.iter().any(|e| e.id.contains("embedding") || e.id.contains("jev-1.13")));
        // The user turns it on. A second sync leaves that alone and adds nothing.
        cat.iter_mut().find(|e| e.id == "zen/gpt-6.1-sol").unwrap().enabled = true;
        let again = sync_catalog(&mut cat, &zen(), &mut judge, today());
        assert!(again.added.is_empty());
        assert!(cat.iter().find(|e| e.id == "zen/gpt-6.1-sol").unwrap().enabled);
        // It leaves the list: off. It comes back: still off, because the user must switch it on.
        let without: Vec<ZenModel> = zen().into_iter().filter(|m| m.id != "gpt-6.1-sol").collect();
        sync_catalog(&mut cat, &without, &mut judge, today());
        let gone = cat.iter().find(|e| e.id == "zen/gpt-6.1-sol").unwrap();
        assert!(gone.unlisted && !gone.enabled);
        let back = sync_catalog(&mut cat, &zen(), &mut judge, today());
        let again_listed = cat.iter().find(|e| e.id == "zen/gpt-6.1-sol").unwrap();
        assert!(!again_listed.unlisted && !again_listed.enabled, "a paid model that returns stays off");
        assert!(!back.back.contains(&again_listed.alias));
    }

    #[test]
    fn a_vanished_judge_goes_back_to_automatic_not_to_a_free_model() {
        let mut cat = default_catalog();
        let mut judge = "zen/gone-model".to_string();
        let r = sync_catalog(&mut cat, &zen(), &mut judge, today());
        assert_eq!(r.judge_replaced, Some(("zen/gone-model".into(), "automatic".into())));
        assert!(judge.is_empty(), "automatic, so no free model takes the job");
    }

    #[test]
    fn aliases_avoid_override_words_and_clashes() {
        assert_eq!(alias_for("iceman-free", &[]), "iceman");
        assert_eq!(alias_for("max-coder-free", &[]), "coder");
        assert_eq!(alias_for("nemotron-3.5-lightning-free", &["nemotron".into()]), "lightning");
        let taken: Vec<String> = vec!["seaglass".into(), "alpha".into(), "seaglass-alpha".into()];
        assert_eq!(alias_for("seaglass-alpha-free", &taken), "seaglass-alpha2");
    }

    #[test]
    fn pinned_levels_are_never_ranked() {
        let mut cat = default_catalog();
        sync_catalog(&mut cat, &zen(), &mut String::new(), today());
        let sol = cat.iter_mut().find(|e| e.id == "zen/gpt-6.1-sol").unwrap();
        sol.pinned = true;
        sol.level = Level::Light;
        let n = apply_ranks(&mut cat, &[("zen/gpt-6.1-sol".into(), Level::Frontier, "x".into())], "judge");
        assert_eq!(n, 0);
        assert_eq!(cat.iter().find(|e| e.id == "zen/gpt-6.1-sol").unwrap().level, Level::Light);
        // Claude entries aren't ranked either: their tier is fixed.
        assert_eq!(apply_ranks(&mut cat, &[("opus".into(), Level::Light, "x".into())], "judge"), 0);
    }

    #[test]
    fn judge_ranks_are_read_from_chatty_replies() {
        let reply = "Sure!\n```json\n{\"ranks\":[{\"id\":\"zen/iceman-free\",\"level\":\"strong\",\"why\":\"new, long context\"},{\"id\":\"x\",\"level\":\"huge\"}]}\n```";
        let r = parse_ranks(reply).unwrap();
        assert_eq!(r, vec![("zen/iceman-free".to_string(), Level::Strong, "new, long context".to_string())]);
        assert!(parse_ranks("no idea").is_err());
        assert!(parse_ranks("{\"ranks\":[]}").is_err());
    }

    #[test]
    fn the_rank_prompt_carries_metadata_and_results() {
        let z = zen();
        let mut cat = default_catalog();
        sync_catalog(&mut cat, &z, &mut String::new(), today());
        let pickle = cat.iter().find(|e| e.id == "zen/gpt-6.1-sol").unwrap();
        let mut stats = BTreeMap::new();
        stats.insert(pickle.id.clone(), ModelStats { ok: 7, failed: 2, refused: 0, unavailable: 0, ..ModelStats::default() });
        let p = rank_prompt(&[(pickle, meta_for(pickle, &z))], &stats);
        assert!(p.contains("\"zen/gpt-6.1-sol\""));
        assert!(p.contains("\"context_tokens\": 1050000"));
        assert!(p.contains("\"turns_done\": 7"));
        assert!(p.contains("Claude Opus is frontier"));
    }

    #[test]
    fn fixed_tiers_apply_unless_pinned() {
        let mut cat = default_catalog();
        for e in cat.iter_mut() {
            e.level = Level::Light;
        }
        cat.iter_mut().find(|e| e.alias == "haiku").unwrap().pinned = true;
        apply_fixed(&mut cat);
        let get = |a: &str| cat.iter().find(|e| e.alias == a).unwrap().level;
        assert_eq!(get("opus"), Level::Frontier);
        assert_eq!(get("sonnet"), Level::Strong);
        assert_eq!(get("haiku"), Level::Light);
    }
}
