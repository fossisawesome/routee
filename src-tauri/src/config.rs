//! Persistent configuration, stored as TOML in `~/.routee/config.toml`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Root folder for everything routee writes: config, sessions, account dirs, skills, themes.
pub fn routee_home() -> PathBuf {
    if let Ok(dir) = std::env::var("ROUTEE_HOME") {
        return PathBuf::from(dir);
    }
    dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join(".routee")
}

pub fn config_path() -> PathBuf {
    routee_home().join("config.toml")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Program name or absolute path of the Claude Code CLI.
    pub claude_path: String,
    pub codex: CodexConfig,
    pub default_cwd: Option<String>,
    pub theme: String,
    pub accounts: Vec<Account>,
    /// The first provider the user signed in with ("claude" or "codex"); picks the automatic judge.
    /// None on configs from before this was recorded.
    pub first_sign_in: Option<String>,
    pub failover: FailoverPolicy,
    pub router: RouterConfig,
    /// Only read from configs made before the opencode CLI was dropped (see `migrate`); never written.
    #[serde(skip_serializing)]
    pub opencode: LegacyOpencode,
    pub mcp_servers: Vec<McpServer>,
    pub skills: SkillsConfig,
    pub compact: CompactConfig,
    pub optimize: OptimizeConfig,
    pub safety: SafetyConfig,
    /// Case-insensitive regexes. A failed turn whose error text matches one counts as a usage limit.
    pub limit_patterns: Vec<String>,
    /// Model APIs that routee's own agent loop talks to directly.
    pub providers: Vec<ApiProvider>,
    pub agent: AgentConfig,
    /// Project folders the user trusts (canonical paths; each covers its subfolders). Only
    /// routee's trust commands change this; see `trust.rs`.
    pub trusted_folders: Vec<String>,
    /// Show the models' thinking in sessions, where the runner gives it out (Claude
    /// Code and Anthropic APIs: summaries; OpenAI-compatible APIs: reasoning text). Thinking is
    /// always recorded; this only decides whether the UI shows it.
    pub show_thinking: bool,
    /// Tell the desktop when a chat finishes or needs an answer while routee is behind.
    pub notifications: bool,
    /// After a chat's first prompt, a small model (Claude's Haiku) writes its name. Off: the
    /// name is the first line of the prompt.
    pub auto_title: bool,
    /// The phone companion app. Only the phone commands change this.
    pub phone: PhoneConfig,
    /// Questions agents ask the user (`ask_user_question`).
    pub questions: QuestionsConfig,
}

/// How long an agent waits for the user to answer a question.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct QuestionsConfig {
    /// Seconds before an unanswered question returns `{"timed_out": true}` to the agent.
    pub timeout_secs: u64,
}

impl Default for QuestionsConfig {
    fn default() -> Self {
        Self { timeout_secs: 600 }
    }
}

impl QuestionsConfig {
    /// The wait, kept between 10 seconds and a day whatever the file says.
    pub fn timeout(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.timeout_secs.clamp(10, 24 * 60 * 60))
    }
}

/// Settings for the phone companion app. Paired devices and their secrets are kept
/// apart from this: metadata in `~/.routee/phone/devices.json`, secrets in the OS keychain.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PhoneConfig {
    /// Off until the user turns it on; nothing listens while off.
    pub enabled: bool,
    pub port: u16,
    /// The private addresses to listen on (a mesh VPN address and/or a trusted LAN address).
    /// Never "all interfaces"; public addresses are refused.
    pub bind_addrs: Vec<String>,
    /// The relay routee connects out to (docs/relay.md), as `wss://host`; empty for none. Set
    /// only by joining with an invite (`phone_relay_join`); the id and secret it gave routee are
    /// in the keychain. While set, phones pair and connect through it.
    pub relay_url: String,
}

impl Default for PhoneConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            port: 47600,
            bind_addrs: vec![],
            relay_url: String::new(),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            first_sign_in: None,
            claude_path: "claude".into(),
            codex: CodexConfig::default(),
            default_cwd: None,
            theme: "wisteria".into(),
            accounts: vec![Account::default_account()],
            failover: FailoverPolicy::default(),
            router: RouterConfig::default(),
            opencode: LegacyOpencode::default(),
            mcp_servers: vec![],
            skills: SkillsConfig::default(),
            compact: CompactConfig::default(),
            optimize: OptimizeConfig::default(),
            safety: SafetyConfig::default(),
            limit_patterns: default_limit_patterns(),
            providers: default_providers(),
            agent: AgentConfig::default(),
            trusted_folders: vec![],
            show_thinking: false,
            notifications: true,
            auto_title: true,
            phone: PhoneConfig::default(),
            questions: QuestionsConfig::default(),
        }
    }
}

/// A model API for routee's own agent loop. `kind` is "openai" (any OpenAI-compatible
/// chat-completions endpoint) or "anthropic" (the Messages API, with an API key).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ApiProvider {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub base_url: String,
    /// Stored key. Leave empty to read `key_env` instead.
    pub api_key: Option<String>,
    /// Environment variable holding the key. Empty means the endpoint needs no key (local servers).
    pub key_env: String,
    pub enabled: bool,
}

impl Default for ApiProvider {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            kind: "openai".into(),
            base_url: String::new(),
            api_key: None,
            key_env: String::new(),
            enabled: true,
        }
    }
}

impl ApiProvider {
    pub fn key(&self) -> Option<String> {
        self.api_key
            .clone()
            .filter(|k| !k.trim().is_empty())
            .or_else(|| (!self.key_env.is_empty()).then(|| std::env::var(&self.key_env).ok()).flatten())
            .filter(|k| !k.trim().is_empty())
    }

    /// Enabled, and either has a key or needs none.
    pub fn ready(&self) -> bool {
        let needs_key = !self.key_env.is_empty() || self.api_key.is_some();
        self.enabled && !self.base_url.is_empty() && (!needs_key || self.key().is_some())
    }
}

fn provider(id: &str, name: &str, kind: &str, base_url: &str, key_env: &str, enabled: bool) -> ApiProvider {
    ApiProvider {
        id: id.into(),
        name: name.into(),
        kind: kind.into(),
        base_url: base_url.into(),
        api_key: None,
        key_env: key_env.into(),
        enabled,
    }
}

/// OpenCode Zen's OpenAI-compatible endpoint (https://opencode.ai/docs/zen). Its models are the
/// catalog's `zen/…` entries.
pub const ZEN_BASE_URL: &str = "https://opencode.ai/zen/v1";

pub fn default_providers() -> Vec<ApiProvider> {
    vec![
        provider("zen", "Zen", "openai", ZEN_BASE_URL, "OPENCODE_API_KEY", true),
    ]
}

/// routee's own agent loop.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentConfig {
    /// Most model calls in one turn before routee stops and asks to continue.
    pub max_steps: u32,
    pub bash_timeout_secs: u64,
    /// Largest tool output passed back to the model, in characters.
    pub max_tool_output: usize,
    /// Context window assumed when deciding to compact, in tokens.
    pub context_window: u64,
}

impl Default for AgentConfig {
    fn default() -> Self {
        Self { max_steps: 60, bash_timeout_secs: 120, max_tool_output: 30_000, context_window: 200_000 }
    }
}

pub fn default_limit_patterns() -> Vec<String> {
    vec![
        r"usage limit".into(),
        r"hit your (session|weekly|opus|daily)? ?limit".into(),
        r"limit reached".into(),
        r"rate[_ ]limit".into(),
        r"\b429\b".into(),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub id: String,
    pub name: String,
    /// `None` means the user's normal `~/.claude` folder; otherwise a separate CLAUDE_CONFIG_DIR.
    pub config_dir: Option<String>,
    pub plan: String,
    pub enabled: bool,
    /// Rough token budget for one 5h window. Used only for the estimated usage bar and early switch.
    pub token_budget_5h: u64,
    /// Rough token budget for one week (0 = none). Only feeds the weekly usage ring.
    pub token_budget_week: u64,
}

impl Default for Account {
    fn default() -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            name: "account".into(),
            config_dir: None,
            plan: "pro".into(),
            enabled: true,
            token_budget_5h: 0,
            token_budget_week: 0,
        }
    }
}

impl Account {
    pub fn default_account() -> Self {
        Self {
            id: "default".into(),
            name: "default".into(),
            config_dir: None,
            plan: "pro".into(),
            enabled: true,
            token_budget_5h: 0,
            token_budget_week: 0,
        }
    }

    /// The folder Claude Code uses for this account.
    pub fn resolved_config_dir(&self) -> PathBuf {
        match &self.config_dir {
            Some(d) => PathBuf::from(d),
            None => dirs::home_dir().unwrap_or_default().join(".claude"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FailoverPolicy {
    pub auto_switch: bool,
    /// Switch before the next turn once the estimated window usage passes this percentage (0 = off).
    pub switch_early_pct: u8,
    pub carry_context: bool,
    /// When accounts are out, let the turn move on to other models (Zen included, Claude and Codex
    /// included). Read from the old `opencode_fallback` key too.
    #[serde(alias = "opencode_fallback")]
    pub model_fallback: bool,
    /// "priority" (config order), "round-robin" or "least-used".
    pub order: String,
    /// How long a limited account is skipped when no reset time could be parsed.
    pub cooldown_minutes: u32,
    /// A rate_limit api_retry at or past this attempt number counts as a hard limit.
    pub retry_limit_attempts: u32,
    /// When every account is limited and no other model can take the turn (or fallback is off),
    /// keep the turn open and carry on once a limit resets. Only while routee stays open.
    pub wait_for_reset: bool,
}

impl Default for FailoverPolicy {
    fn default() -> Self {
        Self {
            auto_switch: true,
            switch_early_pct: 95,
            carry_context: true,
            model_fallback: true,
            order: "priority".into(),
            cooldown_minutes: 60,
            retry_limit_attempts: 3,
            wait_for_reset: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RouterConfig {
    pub enabled: bool,
    pub judge_enabled: bool,
    pub second_judge: bool,
    /// Model id (`provider/model`) of the judge that ranks prompts. Empty: automatic, see
    /// `router::auto_judge` (Haiku or GPT Luna, by the first sign-in). Free models are never used.
    pub judge_model: String,
    pub judge_fallback: bool,
    pub judge_allowed_models: Vec<String>,
    pub judge_timeout_ms: u64,
    pub claude_judge_timeout_ms: u64,
    pub codex_judge_timeout_ms: u64,
    /// Short acknowledgements inherit the previous pick. Zero disables local skips.
    pub skip_short_chars: usize,
    pub learn_from_overrides: bool,
    /// Stop and show the judge's questions when a prompt is too vague for a good result.
    pub ask_when_unclear: bool,
    /// A strong model writes a read-only plan before a lower-level model makes the edits. Off by default.
    pub two_phase: bool,
    /// Let a running model hand off to a stronger model. Off by default.
    pub mid_turn_escalation: bool,
    /// Mode preset (audit 4.11): balanced, save_limits (effort capped at high) or best_quality (never below strong).
    pub mode: String,
    /// Per-folder floors and free-only rules (audit 4.12).
    pub project_policies: Vec<crate::router::ProjectPolicy>,
    /// Numbered steps in one request run as separate turns, each routed on its own (audit 4.9).
    pub decompose: bool,
    /// Artificial Analysis key for the benchmark table (audit 8.1). Blank: the ARTIFICIAL_ANALYSIS_API_KEY variable, or none.
    pub artificial_analysis_key: String,
    /// Ambiguity score (0..1) at or above which questions are shown.
    pub unclear_threshold: f32,
    /// Every routable model, Claude, Codex and the APIs alike.
    pub catalog: Vec<crate::router::ModelEntry>,
    /// Re-rank automatic levels (and look for new free Zen models) this often. 0 = only by hand.
    pub rank_every_hours: u32,
    /// Catalog migrations already applied to this config. Missing in old files, so it reads as 0.
    #[serde(default)]
    pub catalog_rev: u32,
}

/// The newest catalog migration (see `migrate`).
pub const CATALOG_REV: u32 = 5;

/// OpenAI's Codex CLI, driven through `codex app-server` (or `codex exec` on older versions),
/// signed in by the user through Codex's own ChatGPT sign-in.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CodexConfig {
    pub enabled: bool,
    /// Program name or absolute path of the Codex CLI.
    pub path: String,
    /// ChatGPT accounts, tried in this order. Each has its own CODEX_HOME.
    pub accounts: Vec<CodexAccount>,
}

impl Default for CodexConfig {
    fn default() -> Self {
        Self { enabled: true, path: "codex".into(), accounts: vec![CodexAccount::default_account()] }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CodexAccount {
    pub id: String,
    pub name: String,
    /// `None` means Codex's normal `~/.codex`; otherwise this folder is its CODEX_HOME.
    pub home: Option<String>,
    pub enabled: bool,
}

impl Default for CodexAccount {
    fn default() -> Self {
        Self { id: uuid::Uuid::new_v4().to_string(), name: "Codex".into(), home: None, enabled: true }
    }
}

impl CodexAccount {
    pub const DEFAULT_ID: &'static str = "default";

    pub fn default_account() -> Self {
        Self { id: Self::DEFAULT_ID.into(), ..Default::default() }
    }

    /// A new account with its own folder under ~/.routee/codex.
    pub fn new_extra(name: &str) -> Self {
        let id = uuid::Uuid::new_v4().to_string();
        let home = routee_home().join("codex").join(&id).display().to_string();
        Self { id, name: name.into(), home: Some(home), enabled: true }
    }
}

impl Default for RouterConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            judge_enabled: true,
            second_judge: false,
            judge_model: String::new(),
            judge_fallback: false,
            judge_allowed_models: vec![],
            judge_timeout_ms: 8000,
            claude_judge_timeout_ms: 30000,
            codex_judge_timeout_ms: 30000,
            skip_short_chars: 40,
            learn_from_overrides: true,
            ask_when_unclear: true,
            two_phase: false,
            mid_turn_escalation: false,
            mode: "balanced".into(),
            project_policies: vec![],
            decompose: false,
            artificial_analysis_key: String::new(),
            unclear_threshold: 0.7,
            catalog: crate::router::default_catalog(),
            rank_every_hours: 24,
            catalog_rev: CATALOG_REV,
        }
    }
}

/// What older configs kept under `[opencode]`, when routee drove the opencode CLI. Only the key
/// matters now: `migrate` moves it to the Zen provider.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LegacyOpencode {
    pub api_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct McpServer {
    pub name: String,
    /// "stdio" or "http".
    pub transport: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub enabled: bool,
    /// "global" or "project".
    pub scope: String,
}

impl Default for McpServer {
    fn default() -> Self {
        Self {
            name: String::new(),
            transport: "stdio".into(),
            command: String::new(),
            args: vec![],
            env: BTreeMap::new(),
            url: String::new(),
            headers: BTreeMap::new(),
            enabled: true,
            scope: "global".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct SkillsConfig {
    /// Skill names the user has switched off.
    pub disabled: Vec<String>,
    /// Skills activated automatically on the first turn of every session.
    pub autoload: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CompactConfig {
    /// Compact the Claude session before a turn once its context passes the threshold.
    /// Claude Code also compacts on its own near the limit; this does it earlier.
    pub enabled: bool,
    pub threshold_tokens: u64,
}

impl Default for CompactConfig {
    fn default() -> Self {
        Self { enabled: true, threshold_tokens: 140_000 }
    }
}

/// Experimental token saving.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct OptimizeConfig {
    pub enabled: bool,
    /// Strip filler words from prompts before sending (code is left alone).
    pub compress_prompts: bool,
    /// Ask models for terse, caveman-style replies.
    pub terse_replies: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SafetyConfig {
    /// When a model's safety filter refuses a turn, retry on the next model that fits.
    pub fallback_on_refusal: bool,
    /// Let that retry go to a Zen model. Read from the old `allow_opencode_downgrade` key too.
    #[serde(alias = "allow_opencode_downgrade")]
    pub allow_zen_downgrade: bool,
    /// Case-insensitive regexes that mark a turn as refused.
    pub refusal_patterns: Vec<String>,
    /// Most one Claude turn may spend, in US dollars (0 = no limit). Passed to Claude Code as
    /// `--max-budget-usd`, so it stops the turn itself.
    pub max_turn_usd: f64,
    /// Most routee may spend in a day across every account, in US dollars (0 = no limit). A new
    /// turn is refused once the day's reported cost reaches it. Only providers that report a
    /// cost count (Claude does; routee's API loop reports none yet).
    pub max_day_usd: f64,
}

impl Default for SafetyConfig {
    fn default() -> Self {
        Self {
            max_turn_usd: 0.0,
            max_day_usd: 0.0,
            fallback_on_refusal: true,
            allow_zen_downgrade: true,
            refusal_patterns: vec![
                r"stop_reason\W+refusal".into(),
                r"violat\w* (our |the )?usage polic".into(),
                r"flagged (by|as) (potentially )?(unsafe|harmful)".into(),
                r"declined (to respond|by) .*safety".into(),
            ],
        }
    }
}

/// Brings an older config's catalog up to date. Returns whether anything changed.
pub fn migrate(cfg: &mut Config) -> bool {
    let start = cfg.router.catalog_rev;
    if cfg.router.catalog_rev < 1 {
        // Rev 1: Codex joins the catalog.
        if !cfg.router.catalog.iter().any(|m| m.provider == "codex") {
            if let Some(codex) = crate::router::default_catalog().into_iter().find(|m| m.provider == "codex") {
                cfg.router.catalog.insert(0, codex);
            }
        }
        cfg.router.catalog_rev = 1;
    }
    if cfg.router.catalog_rev < 2 {
        // Rev 2: Codex gets an account list. Its one account keeps the normal ~/.codex.
        if cfg.codex.accounts.is_empty() {
            cfg.codex.accounts.push(CodexAccount::default_account());
        }
        cfg.router.catalog_rev = 2;
    }
    if cfg.router.catalog_rev < 3 {
        // Rev 3: the opencode CLI is gone. Zen is only an API provider now, and its models are
        // `zen/…` entries. Its key, if one was saved under [opencode], moves to the Zen provider.
        for m in cfg.router.catalog.iter_mut().filter(|m| m.provider == "opencode") {
            m.provider = "zen".into();
            if let Some(rest) = m.id.strip_prefix("opencode/") {
                m.id = format!("zen/{rest}");
            }
        }
        let mut seen = std::collections::HashSet::new();
        cfg.router.catalog.retain(|m| seen.insert(m.id.clone()));
        if let Some(rest) = cfg.router.judge_model.strip_prefix("opencode/") {
            cfg.router.judge_model = format!("zen/{rest}");
        }
        if let Some(key) = cfg.opencode.api_key.take() {
            if let Some(zen) = cfg.providers.iter_mut().find(|p| p.id == "zen") {
                zen.api_key.get_or_insert(key);
            }
        }
        cfg.router.catalog_rev = 3;
    }
    if cfg.router.catalog_rev < 4 {
        // Rev 4: routee doesn't use free models. Free Zen entries leave the catalog (Zen's paid
        // models join through the sync, switched off), and a free judge goes back to automatic.
        cfg.router.catalog.retain(|m| !(m.provider == "zen" && crate::router::is_free_zen_id(&m.id)));
        if crate::router::is_auto_judge(&cfg.router.judge_model) {
            cfg.router.judge_model.clear();
        }
        cfg.router.catalog_rev = 4;
    }
    if cfg.router.catalog_rev < 5 {
        // Rev 5: routee no longer lists Codex's own default as a model. An old `codex/default`
        // entry would be ranked as an unbenchmarked OpenAI model and fall to the light tier.
        cfg.router.catalog.retain(|m| m.id != "codex/default");
        cfg.router.catalog_rev = 5;
    }
    cfg.router.catalog_rev != start
}

/// Writes beside `path`, then swaps it in: a full disk or a crash leaves the old file whole.
pub fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    // A linked file is written where it points, so the link stays a link.
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut name = path.clone().into_os_string();
    name.push(format!(".{}-{}.tmp", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let tmp = PathBuf::from(name);
    let done = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, &path)
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

pub fn load() -> Config {
    let mut cfg = load_from(&config_path());
    crate::ranking::apply_openai_ranks(&mut cfg.router.catalog);
    cfg
}

/// What to tell the person when the config couldn't be read this run.
static UNREADABLE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn warning() -> Option<String> {
    UNREADABLE.get().cloned()
}

/// A config that can't be read is copied aside before defaults can be saved over it.
fn keep_unreadable(path: &Path, why: &dyn std::fmt::Display) -> Config {
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".unreadable-{at}"));
    let copy = PathBuf::from(name);
    let _ = UNREADABLE.set(match std::fs::copy(path, &copy) {
        Ok(_) => format!("routee couldn't read its settings and started with the defaults. Your file was kept as {}", copy.display()),
        Err(e) => format!("routee couldn't read its settings at {} and couldn't copy them aside ({e}).", path.display()),
    });
    eprintln!("routee: can't read the config, using defaults: {why}");
    Config::default()
}

fn load_from(path: &Path) -> Config {
    match std::fs::read_to_string(path) {
        Ok(text) => match toml::from_str::<Config>(&text) {
            Ok(mut cfg) => {
                if migrate(&mut cfg) {
                    let _ = save_to(path, &cfg);
                }
                cfg
            }
            Err(e) => keep_unreadable(path, &e),
        },
        // Only a first run writes the defaults out.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let cfg = Config::default();
            let _ = save_to(path, &cfg);
            cfg
        }
        Err(e) => keep_unreadable(path, &e),
    }
}

/// The longest name, alias or model id routee keeps. Longer ones are clipped when saved, so a
/// pasted paragraph can't stretch every list it shows up in.
pub const MAX_NAME: usize = 120;

/// The first `max` characters of `s` (never splits a character).
pub fn clip(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => s[..i].to_string(),
        None => s.to_string(),
    }
}

/// Clips every user-supplied name in the config to `MAX_NAME`.
pub fn clip_names(cfg: &mut Config) {
    let c = |s: &mut String| *s = clip(s, MAX_NAME);
    cfg.accounts.iter_mut().for_each(|a| c(&mut a.name));
    cfg.codex.accounts.iter_mut().for_each(|a| c(&mut a.name));
    cfg.providers.iter_mut().for_each(|p| c(&mut p.name));
    for m in cfg.router.catalog.iter_mut() {
        c(&mut m.alias);
        c(&mut m.id);
    }
}

pub fn save(cfg: &Config) -> anyhow::Result<()> {
    save_to(&config_path(), cfg)
}

fn save_to(path: &Path, cfg: &Config) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let text = toml::to_string_pretty(cfg)?;
    write_whole(path, text.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unreadable_config_is_kept_not_written_over() {
        let dir = std::env::temp_dir().join(format!("routee-config-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        // Not UTF-8, as a half-written file can be.
        let broken: &[u8] = &[0xff, 0xfe, b'x'];
        std::fs::write(&path, broken).unwrap();
        load_from(&path);
        assert_eq!(std::fs::read(&path).unwrap(), broken);
        let copies: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.to_string_lossy().contains(".unreadable-"))
            .collect();
        assert_eq!(copies.len(), 1);
        assert_eq!(std::fs::read(&copies[0]).unwrap(), broken);
        // Still said after the defaults are saved over the unreadable file.
        save_to(&path, &Config::default()).unwrap();
        assert!(warning().unwrap().contains(".unreadable-"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn write_whole_replaces_and_leaves_nothing_behind() {
        let dir = std::env::temp_dir().join(format!("routee-whole-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.json");
        write_whole(&path, b"first").unwrap();
        write_whole(&path, b"second").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_save_swaps_the_file_in_rather_than_writing_over_it() {
        let dir = std::env::temp_dir().join(format!("routee-swap-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let (path, old) = (dir.join("a.json"), dir.join("old.json"));
        write_whole(&path, b"first").unwrap();
        // A second name for the file as it was. Writing over it, which a crash could leave half
        // done, would show here.
        std::fs::hard_link(&path, &old).unwrap();
        write_whole(&path, b"second").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second");
        assert_eq!(std::fs::read(&old).unwrap(), b"first");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn long_names_are_clipped_to_max_name() {
        let long = "x".repeat(500);
        let mut cfg = Config::default();
        cfg.accounts[0].name = long.clone();
        cfg.codex.accounts.push(CodexAccount { name: long.clone(), ..Default::default() });
        cfg.providers.push(ApiProvider { name: long.clone(), ..Default::default() });
        cfg.router.catalog[0].alias = long.clone();
        cfg.router.catalog[0].id = format!("api/{long}");
        clip_names(&mut cfg);
        assert_eq!(cfg.accounts[0].name.len(), MAX_NAME);
        assert_eq!(cfg.codex.accounts.last().unwrap().name.len(), MAX_NAME);
        assert_eq!(cfg.providers.last().unwrap().name.len(), MAX_NAME);
        assert_eq!(cfg.router.catalog[0].alias.len(), MAX_NAME);
        assert_eq!(cfg.router.catalog[0].id.len(), MAX_NAME);
    }

    #[test]
    fn clipping_respects_character_boundaries() {
        assert_eq!(clip("ab", 120), "ab");
        let s = "é".repeat(130);
        assert_eq!(clip(&s, 120).chars().count(), 120);
    }

    #[test]
    fn default_config_round_trips_through_toml() {
        let cfg = Config::default();
        let text = toml::to_string_pretty(&cfg).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.accounts.len(), 1);
        assert!(back.router.catalog.iter().any(|m| m.id == "opus"));
        assert!(!back.router.two_phase, "off by default");
        assert!(!back.router.mid_turn_escalation, "off by default");
    }

    #[test]
    fn a_config_that_still_has_the_free_settings_loads_and_drops_free_models() {
        let toml = r#"
[router]
prefer_free = true
judge_model = "zen/deepseek-v4.1-flash-free"
catalog_rev = 3
[[router.catalog]]
id = "zen/big-pickle"
alias = "pickle"
provider = "zen"
level = "strong"
free = true
enabled = true
[[router.catalog]]
id = "zen/gpt-6.1-sol"
alias = "sol"
provider = "zen"
level = "frontier"
enabled = false
[[router.catalog]]
id = "sonnet"
alias = "sonnet"
provider = "claude"
level = "strong"
enabled = true
"#;
        let mut cfg: Config = toml::from_str(toml).expect("old free keys are ignored, not an error");
        assert!(migrate(&mut cfg));
        let ids: Vec<&str> = cfg.router.catalog.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["zen/gpt-6.1-sol", "sonnet"], "free Zen entries go; paid ones stay");
        assert_eq!(cfg.router.judge_model, "", "a free judge goes back to automatic");
        assert_eq!(cfg.router.catalog_rev, CATALOG_REV);
        assert!(!migrate(&mut cfg), "runs once");
    }

    #[test]
    fn a_rev_4_config_loses_its_codex_default_entry_instead_of_demoting_it() {
        let mut cfg = Config::default();
        cfg.router.catalog_rev = 4;
        cfg.router.catalog.insert(0, crate::router::ModelEntry {
            id: "codex/default".into(), alias: "default".into(), provider: "codex".into(),
            level: crate::router::Level::Frontier, ..Default::default()
        });
        assert!(migrate(&mut cfg));
        assert!(cfg.router.catalog.iter().all(|m| m.id != "codex/default"));
        crate::ranking::apply_openai_ranks(&mut cfg.router.catalog);
        assert!(cfg.router.catalog.iter().all(|m| m.id != "codex/default"), "so ranking never sees it");
        assert!(!migrate(&mut cfg), "runs once");
    }

    #[test]
    fn older_router_configs_default_two_phase_to_off() {
        let cfg: RouterConfig = toml::from_str("enabled = true\njudge_enabled = true").unwrap();
        assert!(!cfg.two_phase);
        assert!(!cfg.mid_turn_escalation);
    }

    #[test]
    fn questions_wait_ten_minutes_unless_configured() {
        assert_eq!(Config::default().questions.timeout(), std::time::Duration::from_secs(600));
        let back: Config = toml::from_str("[questions]
timeout_secs = 120").unwrap();
        assert_eq!(back.questions.timeout(), std::time::Duration::from_secs(120));
        let silly: Config = toml::from_str("[questions]
timeout_secs = 0").unwrap();
        assert_eq!(silly.questions.timeout(), std::time::Duration::from_secs(10));
    }

    #[test]
    fn missing_keys_fall_back_to_defaults() {
        assert_eq!(Config::default().theme, "wisteria");
        let back: Config = toml::from_str("theme = \"moss\"").unwrap();
        assert_eq!(back.theme, "moss");
        assert!(back.failover.auto_switch);
    }

    #[test]
    fn a_config_from_before_ranking_loads_and_gains_codex() {
        let old = r#"
[router]
enabled = true
judge_model = "opencode/deepseek-v4.1-flash-free"

[[router.catalog]]
id = "opencode/big-pickle"
alias = "pickle"
provider = "opencode"
level = "strong"
free = true
enabled = true
"#;
        let mut cfg: Config = toml::from_str(old).unwrap();
        assert_eq!(cfg.router.catalog_rev, 0);
        let pickle = &cfg.router.catalog[0];
        assert!(!pickle.pinned, "old entries are left to ranking");
        assert_eq!(pickle.level_by, "");
        assert!(migrate(&mut cfg));
        assert!(cfg.router.catalog.iter().all(|m| m.id != "codex/default"), "no codex/default entry is added");
        assert!(cfg.router.catalog.is_empty(), "the old free Zen entry is dropped: routee doesn't use free models");
        assert_eq!(cfg.router.judge_model, "", "a free judge goes back to automatic");
        assert!(!migrate(&mut cfg), "runs once");
        assert_eq!(cfg.router.rank_every_hours, 24);
    }

    #[test]
    fn new_configs_ship_only_the_zen_provider() {
        let ids: Vec<String> = default_providers().into_iter().map(|p| p.id).collect();
        assert_eq!(ids, vec!["zen".to_string()], "the other APIs are added by the user, not seeded");
    }

    #[test]
    fn a_saved_opencode_key_moves_to_the_zen_provider() {
        let old = "[opencode]
api_key = \"sk-old\"

[router]
catalog_rev = 2
";
        let mut cfg: Config = toml::from_str(old).unwrap();
        assert!(migrate(&mut cfg));
        let zen = cfg.providers.iter().find(|p| p.id == "zen").unwrap();
        assert_eq!(zen.key().as_deref(), Some("sk-old"));
        let text = toml::to_string_pretty(&cfg).unwrap();
        assert!(!text.contains("[opencode]"), "the old section is not written back");
    }

    #[test]
    fn old_fallback_switches_keep_their_setting() {
        let back: Config = toml::from_str("[failover]
opencode_fallback = false

[safety]
allow_opencode_downgrade = false
").unwrap();
        assert!(!back.failover.model_fallback);
        assert!(!back.safety.allow_zen_downgrade);
    }

    #[test]
    fn codex_settings_from_before_accounts_get_the_one_default_account() {
        let old = "[codex]\nenabled = true\npath = \"codex\"\n\n[router]\ncatalog_rev = 1\n";
        let mut cfg: Config = toml::from_str(old).unwrap();
        assert_eq!(cfg.codex.accounts.len(), 1);
        assert_eq!(cfg.codex.accounts[0].id, CodexAccount::DEFAULT_ID);
        assert_eq!(cfg.codex.accounts[0].home, None, "the first account keeps the normal ~/.codex");
        // An emptied list is refilled once, by the migration.
        cfg.codex.accounts.clear();
        assert!(migrate(&mut cfg));
        assert_eq!(cfg.codex.accounts.len(), 1);
        assert!(cfg.failover.wait_for_reset);
        let extra = CodexAccount::new_extra("work");
        assert!(extra.home.as_deref().is_some_and(|h| h.contains("codex")));
    }
}
