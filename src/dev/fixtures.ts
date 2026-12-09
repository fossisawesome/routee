// Dev-only data for the break-ui toggle (src/dev/mock.ts). Never imported by a production build.
//
// "demo" is the kind data the UI was designed against. "worst" is realistic worst-case data:
// long names and paths, unbreakable ids, counts of exactly 1 and 0, timestamps of "now",
// errors, non-Latin text and emoji, spread across the first rows where it shows.
// "empty", "one" and "huge" are the collection extremes.
import type {
  AccountView, ApiProvider, CodexStatus, Config, DesignState, Entry, McpServer, ModelEntry, PhoneIface,
  PhoneStatus, ProviderStatus, Session, SessionSummary, Skill, Theme, ToolStatus,
} from "../api";
import type { RouteLog } from "../routes";

export type Mode = "demo" | "worst" | "empty" | "one" | "huge";
export const MODES: { id: Mode; label: string }[] = [
  { id: "demo", label: "Demo data" },
  { id: "worst", label: "Worst case" },
  { id: "empty", label: "Empty" },
  { id: "one", label: "One" },
  { id: "huge", label: "Huge" },
];

export interface Fixture {
  config: Config;
  themes: Theme[];
  accounts: AccountView[];
  tools: ToolStatus;
  sessions: Session[];
  codex: CodexStatus[];
  providerStatus: ProviderStatus[];
  ocModels: string[];
  skills: Skill[];
  phone: PhoneStatus;
  ifaces: PhoneIface[];
  design: DesignState;
  routes: RouteLog[];
  judgePrompt: string;
}

const now = () => Math.floor(Date.now() / 1000);
const DAY = 86400;

// ---------- shared pieces ----------

const SANS = '-apple-system, "SF Pro Text", "Segoe UI Variable", "Segoe UI", Inter, system-ui, sans-serif';
const MONO = '"JetBrains Mono", "Cascadia Mono", Consolas, ui-monospace, monospace';

function theme(name: string, c: string[], builtin = true): Theme {
  const [bg, panel, border, fg, dim, accent, accent2, ok, warn, err, surface = panel] = c;
  return { name, bg, panel, border, fg, dim, accent, accent2, ok, warn, err, surface, font: SANS, mono: MONO, display: `"Doto", ${MONO}`, builtin };
}

// The built-in themes, as src-tauri/src/themes.rs ships them.
const BUILTIN: Theme[] = [
  theme("ember", ["#0d0f12", "#12151a", "#2a2f38", "#d6dae0", "#8b93a1", "#e5a54b", "#c49bff", "#7ec27e", "#e5a54b", "#e06c6c"]),
  theme("glacier", ["#0b1117", "#101a23", "#22313f", "#d3e1ec", "#8aa0b2", "#5fb3c9", "#9db7ff", "#6fcf97", "#f2c46d", "#ef7a7a"]),
  theme("moss", ["#0f120e", "#151a13", "#2b3327", "#dbe3d3", "#94a089", "#a7c957", "#e9c46a", "#a7c957", "#e9c46a", "#e76f51"]),
  theme("paper", ["#f4f1ea", "#ebe6dc", "#cfc7b8", "#1d1f23", "#5c6470", "#9a5200", "#5b3fb0", "#2f7a35", "#8a5a00", "#b3261e"]),
  theme("mono", ["#000000", "#0a0a0a", "#333333", "#e6e6e6", "#9a9a9a", "#ffffff", "#bdbdbd", "#e6e6e6", "#ffffff", "#ffffff"]),
  theme("nothing", ["#000000", "#0a0a0a", "#222222", "#f2f2f2", "#8c8c8c", "#d71921", "#ffffff", "#4caf50", "#e0a100", "#d71921", "#111111"]),
];

function model(id: string, alias: string, provider: string, level: ModelEntry["level"], extra: Partial<ModelEntry> = {}): ModelEntry {
  return { id, alias, provider, level, free: false, enabled: true, pinned: false, level_by: "judge", level_note: "", unlisted: false, efforts: [], ...extra };
}

const DEMO_CATALOG: ModelEntry[] = [
  model("opus", "opus", "claude", "frontier", { level_by: "family" }),
  model("sonnet", "sonnet", "claude", "strong", { level_by: "family" }),
  model("haiku", "haiku", "claude", "mid", { level_by: "family" }),
  model("opencode/deepseek-free", "deepseek", "opencode", "strong", { free: true, level_note: "strong on code benchmarks" }),
  model("opencode/qwen-free", "qwen", "opencode", "mid", { free: true }),
  model("codex/gpt-5-codex", "codex", "codex", "frontier", { level_by: "codex" }),
  model("anthropic/claude-opus-5-5", "opus-api", "anthropic", "frontier", { level_by: "family" }),
];

function baseConfig(catalog: ModelEntry[]): Config {
  return {
    claude_path: "claude",
    opencode_path: "opencode",
    codex: { enabled: true, path: "codex", accounts: [{ id: "default", name: "Codex", home: null, enabled: true }] },
    default_cwd: "C:/Users/sam/projects/shop-api",
    theme: "nothing",
    accounts: [],
    failover: { auto_switch: true, switch_early_pct: 90, carry_context: true, opencode_fallback: true, order: "priority", cooldown_minutes: 30, retry_limit_attempts: 3, wait_for_reset: false },
    router: {
      enabled: true, judge_enabled: true, judge_model: "opencode/qwen-free", judge_timeout_ms: 8000, skip_short_chars: 24,
      prefer_free: true, learn_from_overrides: true, ask_when_unclear: true, unclear_threshold: 0.7,
      catalog, rank_every_hours: 24, catalog_rev: 3,
    },
    opencode: { enabled: true, free_for_trivial: true, allow_subagent: true, api_key: null, paid_fallback: false, use_variants: true },
    mcp_servers: [
      mcp("github", "npx", ["-y", "@modelcontextprotocol/server-github"]),
      mcp("linear", "", [], "https://mcp.linear.app/mcp"),
    ],
    skills: { disabled: [], autoload: ["review"] },
    compact: { enabled: true, threshold_tokens: 140000 },
    optimize: { enabled: false, compress_prompts: true, terse_replies: false },
    safety: { fallback_on_refusal: true, allow_opencode_downgrade: false, refusal_patterns: [], max_turn_usd: 0, max_day_usd: 0 },
    limit_patterns: [],
    providers: [
      provider("anthropic", "anthropic", "https://api.anthropic.com", "ANTHROPIC_API_KEY"),
      provider("openrouter", "openai", "https://openrouter.ai/api/v1", "OPENROUTER_API_KEY"),
    ],
    agent: { max_steps: 60, bash_timeout_secs: 120, max_tool_output: 30000, context_window: 200000 },
    show_thinking: true,
    notifications: true,
    phone: {
      enabled: true, port: 7480, bind_addrs: ["100.101.102.103"], away_idle_mins: 10, unanswered_mins: 5, retry_mins: 15,
      quiet_start: "22:00", quiet_end: "07:30", stt_model: "auto", tts: "piper", assistant: "auto", relay_url: "",
    },
  };
}

function mcp(name: string, command: string, args: string[], url = ""): McpServer {
  return { name, transport: url ? "http" : "stdio", command, args, env: {}, url, headers: {}, enabled: true, scope: "user" };
}

function provider(id: string, kind: string, base_url: string, key_env: string, name = id): ApiProvider {
  return { id, name, kind, base_url, api_key: null, key_env, enabled: true };
}

function account(id: string, name: string, plan: string, v: Partial<AccountView> = {}): AccountView {
  return {
    account: { id, name, config_dir: null, plan, enabled: true, token_budget_5h: 0 },
    config_dir: `C:/Users/sam/.routee/accounts/${id}`,
    signed_in: true, active: false, limited_until: null, last_error: null,
    window_tokens: 0, window_cost: 0, window_reset: now() + 3 * 3600, week_tokens: 0, pct: null, ...v,
  };
}

function disabled(a: AccountView): AccountView {
  return { ...a, account: { ...a.account, enabled: false } };
}

function codexStatus(id: string, info: Partial<CodexStatus["info"]>, v: Partial<CodexStatus> = {}): CodexStatus {
  return {
    id, installed: true,
    info: { signed_in: true, kind: "chatgpt", email: null, plan: null, used_pct: null, limit_reset: null, app_server: true, ...info },
    limited_until: null, limit_estimated: false, last_error: null, window_tokens: 0, week_tokens: 0, ...v,
  };
}

function skill(name: string, description: string, source = "routee"): Skill {
  return { name, description, path: `~/.routee/skills/${name}/SKILL.md`, source, enabled: true };
}

function summary(s: Session): SessionSummary {
  return { pinned: (s as any).pinned, archived: (s as any).archived, id: s.id, title: s.title, cwd: s.cwd, updated: s.updated, open_tasks: s.tasks.filter((t) => t.status !== "completed").length, status: "" };
}

function session(id: string, title: string, cwd: string, updated: number, entries: Entry[], extra: Partial<Session> = {}): Session {
  return {
    id, title, cwd, created: updated - 3600, updated, claude_session_id: null, claude_account: null,
    entries, tasks: [], context_tokens: 31000, ...extra,
  };
}

function decision(over: Partial<import("../api").Decision> = {}): import("../api").Decision {
  return {
    level: "strong", effort: "high", model: "sonnet", alias: "sonnet", provider: "claude", free: false,
    axes: { scope: 0.4, reasoning: 0.7, ambiguity: 0.2, risk: 0.3, context: 0.5, verify: 0.6 },
    why: "a focused bug hunt across two files", source: "judge", elapsed_ms: 1400, judge_error: null,
    questions: [], fallbacks: ["opus"], ...over,
  };
}

function phone(over: Partial<PhoneStatus> = {}): PhoneStatus {
  return {
    enabled: true, port: 7480, listening: ["100.101.102.103:7480"], errors: [], fingerprint: "9f8e7d6c5b4a4c3d8e2f1a0b9c8d7e6f",
    pairing_open: false, idle_secs: 120, waiting: 0, relay: null,
    assistant: { active: "haiku", auto: "haiku", options: [["haiku", "haiku · claude"], ["sonnet", "sonnet · claude"], ["opencode/big-pickle", "pickle · opencode · free"]] },
    devices: [{ id: "d1", name: "Pixel 9", paired_at: now() - 20 * DAY, last_seen: now() - 300, connected: true, unlocked: false }],
    speech: {
      state: "ready", problem: null, auto_stt: "parakeet", downloading: false, download_error: null,
      models: [
        { id: "parakeet-tdt-0.6b-ultra-int8", label: "Parakeet TDT 0.6B Ultra (int8)", bytes: 670_576_835, installed: true, needed: true, done: null },
        { id: "piper-lessac-medium-int8", label: "Piper Lessac", bytes: 63_500_000, installed: true, needed: true, done: null },
      ],
    },
    call: null,
    ...over,
  };
}

function board(id: string, name: string, x: number, w: number, h: number) {
  return { id, name, x, y: 0, w, h, note: "" };
}

function comment(id: string, artboard: string, text: string, extra: Partial<import("../api").DesignComment> = {}) {
  return { id, artboard, x: 120, y: 80, text, author: "you", resolved: false, reply: "", created: now() - 600, ...extra };
}

function route(minsAgo: number, level: RouteLog["level"], effort: RouteLog["effort"], alias: string, free: boolean, prompt: string): RouteLog {
  return { ts: Date.now() - minsAgo * 60_000, level, effort, alias, free, prompt };
}

const JUDGE_PROMPT = "You route prompts for routee. Score six axes from 0 to 1: scope, reasoning, ambiguity, risk, context, verify.\nReply with JSON only: {\"axes\": {...}, \"level\": \"...\", \"effort\": \"...\", \"why\": \"...\", \"questions\": []}";

const TOOLS: ToolStatus = {
  claude_path: "C:/Users/sam/AppData/Roaming/npm/claude.cmd", claude_version: "2.1.104",
  opencode_path: "C:/Users/sam/.opencode/bin/opencode.exe", opencode_version: "1.4.2",
  codex_path: "C:/Users/sam/AppData/Roaming/npm/codex.cmd", codex_version: "0.61.0",
  routee_home: "C:/Users/sam/.routee",
};

// ---------- demo ----------

function demo(): Fixture {
  const t = now();
  const cwd = "C:/Users/sam/projects/shop-api";
  const main = session("s1", "why does the checkout test flake on CI", cwd, t - 120, [
    { kind: "user", text: "why does the checkout test flake on CI", ts: t - 300 },
    { kind: "route", decision: decision(), account: "work" },
    { kind: "tool_use", id: "t1", name: "Grep", input: { pattern: "sleep(", path: "tests/" }, subagent: false },
    { kind: "tool_result", tool_use_id: "t1", content: "tests/checkout.rs:41\ntests/checkout.rs:88\ntests/cart.rs:12", is_error: false },
    { kind: "tool_use", id: "t2", name: "Edit", input: { file_path: "tests/checkout.rs", old_string: "sleep(Duration::from_millis(200));", new_string: "mock.ready().await;" }, subagent: false },
    { kind: "tool_result", tool_use_id: "t2", content: "ok", is_error: false },
    { kind: "assistant", text: "The test **races the payment mock**. I replaced the fixed `sleep` with a wait:\n\n- the mock signals when ready\n- the test awaits it\n\n```rust\nmock.ready().await;\n```\n\nSee the [tokio docs](https://docs.rs/tokio).\n\n```html\n<!doctype html>\n<title>Flake report</title>\n<style>body { font: 15px system-ui; margin: 20px; }</style>\n<h1>Checkout test</h1>\n<p>Runs since the fix:</p>\n<ul>\n  <li>CI: 40 passed</li>\n  <li>Local: 12 passed</li>\n</ul>\n<button id=b>Count</button>\n<output id=o>0</output>\n<script>\n  let n = 0;\n  b.onclick = () => (o.textContent = ++n);\n</script>\n```", provider: "claude" },
    { kind: "turn_done", cost_usd: 0.042, input_tokens: 18200, output_tokens: 940, account: "work" },
  ], {
    checkpoints: [{ entry: 0, commit: "a1", ts: t - 300 }],
    tasks: [
      { content: "Find the flaky wait", status: "completed" },
      { content: "Replace the sleep with a ready signal", status: "in_progress" },
      { content: "Run the suite 20 times", status: "pending" },
    ],
  });
  const sessions = [
    main,
    session("s2", "add pagination to /orders", cwd, t - 3 * 3600, [{ kind: "user", text: "add pagination to /orders", ts: t - 3 * 3600 }]),
    session("s3", "tidy the README", "C:/Users/sam/projects/routee", t - 2 * DAY, []),
    session("c1", "naming ideas for the CLI", "", t - DAY, [
      { kind: "user", text: "naming ideas for a CLI that routes prompts", ts: t - DAY },
      { kind: "assistant", text: "routee, switchboard, relay, dispatch.", provider: "claude" },
    ]),
  ];
  const cfg = baseConfig(DEMO_CATALOG);
  return {
    config: cfg,
    themes: BUILTIN,
    accounts: [
      account("default", "default", "pro", { active: true, pct: 42, window_tokens: 210_000, week_tokens: 1_900_000 }),
      account("work", "work", "max 5x", { pct: 12, window_tokens: 64_000, week_tokens: 820_000 }),
    ],
    tools: TOOLS,
    sessions,
    codex: [codexStatus("default", { email: "sam@example.com", plan: "plus", used_pct: 18 })],
    providerStatus: [
      { id: "anthropic", ready: true, key_source: "env" },
      { id: "openrouter", ready: false, key_source: "none" },
    ],
    ocModels: ["opencode/deepseek-free", "opencode/qwen-free", "opencode/kimi-free"],
    skills: [
      skill("review", "Review the current diff for bugs before committing."),
      skill("release", "Cut a release: bump the version, tag, and write the changelog."),
      skill("docs", "Keep README and docs in step with the code.", "~/.claude/skills"),
    ],
    phone: phone({
      call: {
        id: "call-demo",
        active: true,
        lines: [
          { speaker: "routee", text: "routee here. 1 action is waiting for your approval.", n: 1 },
          { speaker: "routee", text: "Run tests in the project. Say yes or no.", n: 2 },
          { speaker: "you", text: "yes", n: 3 },
          { speaker: "routee", text: "Approved.", n: 4 },
        ],
      },
    }),
    ifaces: [
      { name: "Tailscale", addr: "100.101.102.103", kind: "tailscale" },
      { name: "Wi-Fi", addr: "192.168.1.50", kind: "lan" },
    ],
    design: {
      dir: `${cwd}/.routee/design`, stamp: 1,
      canvas: {
        artboards: [board("settings", "settings", 0, 1440, 900), board("mobile", "mobile", 1540, 390, 844)],
        comments: [comment("c1", "settings", "make the danger zone red", { x: 300, y: 600 })],
      },
    },
    routes: [
      route(5, "strong", "high", "sonnet", false, "why does the checkout test flake on CI"),
      route(40, "mid", "low", "deepseek", true, "rename the cart helper"),
      route(90, "frontier", "xhigh", "opus", false, "design the order sync"),
      route(120, "light", "low", "qwen", true, "fix the typo in the README"),
    ],
    judgePrompt: JUDGE_PROMPT,
  };
}

// ---------- worst case ----------

const LONG_EMAIL = "bartholomew.fitzgerald@northwind-industries-holdings.example.com";
const LONG_CWD = "C:/Users/Łukasz Żółkiewski-Brzęczyszczykiewicz/Documents/projekty/northwind-industries-holdings-monorepo/packages/checkout-service-v2";
const LONG_HOME = "C:/Users/Łukasz Żółkiewski-Brzęczyszczykiewicz/.routee/codex/accounts/9f8e7d6c-5b4a-4c3d-8e2f-1a0b9c8d7e6f";

function stack(n: number) {
  const lines = ["thread 'checkout::retries_after_timeout' panicked at packages/checkout-service-v2/tests/checkout.rs:212:9:", "assertion `left == right` failed: payment mock never became ready"];
  for (let i = 0; i < n; i++) lines.push(`   ${i}: checkout_service_v2::payments::mock::PaymentMock::wait_until_ready::{{closure}}::h9f8e7d6c5b4a${i.toString(16)}`);
  return lines.join("\n");
}

function worst(): Fixture {
  const t = now();
  const longPrompt = "Aleksandra's checkout-flake investigation: why does tests/checkout.rs::retries_after_timeout fail only on the windows-2025 runner, and only when the payment mock at https://example.com/workspaces/acme/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments&filter=unresolved is slow?\n\nAlso check whether the retry budget (3) is enough.";
  const catalog: ModelEntry[] = [
    model("openrouter/qwen/qwen3-coder-480b-a35b-instruct:free", "qwen3-coder-480b-a35b-instruct", "openrouter", "strong", { free: true, level_note: "Ranked strong: 480B MoE with 35B active, 256k context, tops SWE-bench Verified among open models as of the last sync; slower than deepseek on long diffs." }),
    model("opencode/kimi-k2.5-free", "kimi", "opencode", "mid", { free: true, unlisted: true, enabled: false }),
    model("northwind-azure-openai-eastus2-prod/gpt-5-codex-2026-10-01", "gpt5codex-azure-eastus2", "northwind-azure-openai-eastus2-prod", "frontier", { pinned: true, level_by: "you" }),
    model("opus", "opus", "claude", "frontier", { level_by: "family" }),
    model("j", "j", "claude", "light", { level_by: "" }),
    model("openrouter/anthropic/claude-opus-5-5-20261101-thinking-extended", "o", "openrouter", "frontier", { level_by: "metadata" }),
    model("opencode/deepseek-v3.2-exp-reasoner-free", "deepseek-v3.2-exp-reasoner", "opencode", "strong", { free: true }),
    model("codex/gpt-5-codex", "codex", "codex", "frontier", { level_by: "codex" }),
  ];
  const cfg = baseConfig(catalog);
  cfg.router.judge_model = "opencode/qwen3-coder-480b-a35b-instruct-free-preview";
  cfg.theme = "nothing";
  cfg.default_cwd = LONG_CWD;
  cfg.codex.accounts = [
    { id: "default", name: "Codex", home: null, enabled: true },
    { id: "x1", name: "Aleksandra Wiśniewska-Kowalczyk (personal ChatGPT Pro)", home: LONG_HOME, enabled: true },
    { id: "x2", name: "Jo", home: LONG_HOME, enabled: false },
  ];
  cfg.providers = [
    provider("northwind-azure-openai-eastus2-prod", "openai", "https://northwind-azure-openai-eastus2-prod.openai.azure.com/openai/deployments/gpt-5-codex-2026-10-01/", "NORTHWIND_AZURE_OPENAI_EASTUS2_PROD_API_KEY"),
    provider("g", "openai", "http://127.0.0.1:11434/v1", ""),
    provider("openrouter", "openai", "https://openrouter.ai/api/v1", "OPENROUTER_API_KEY"),
  ];
  cfg.mcp_servers = [
    { ...mcp("github-enterprise-northwind-industries-holdings", "npx", ["-y", "@modelcontextprotocol/server-github", "--enterprise-url", "https://github.northwind-industries-holdings.example.com/api/v3"]), env: { GITHUB_PERSONAL_ACCESS_TOKEN: "x", GITHUB_ENTERPRISE_URL: "y" } },
    mcp("fs", "C:/Program Files/nodejs/node.exe", ["C:/Users/Łukasz Żółkiewski-Brzęczyszczykiewicz/AppData/Roaming/npm/node_modules/@modelcontextprotocol/server-filesystem/dist/index.js"]),
    mcp("linear", "", [], "https://mcp.linear.app/mcp?workspace=northwind-industries-holdings&team=checkout-platform-reliability"),
  ];
  cfg.phone.bind_addrs = ["fd7a:115c:a1e0:ab12:4843:cd96:6258:b240", "10.147.17.201"];
  cfg.phone.relay_url = "wss://relay.northwind-industries-holdings.example.com:8443";

  const tasks = [
    { content: "Reproduce the flake on the windows-2025 runner with RUST_TEST_THREADS=1 and the payment mock throttled to 3G", status: "completed" },
    { content: "Read packages/checkout-service-v2/src/payments/mock/payment_mock_with_retry_budget_and_backoff.rs", status: "in_progress" },
    { content: "x", status: "pending" },
    { content: "Ask Jo whether the retry budget (3) was a product decision or a guess", status: "pending" },
    ...Array.from({ length: 10 }, (_, i) => ({ content: `Re-run suite ${i + 1} of 10`, status: "pending" })),
  ];

  const entries: Entry[] = [
    { kind: "user", text: longPrompt, ts: t - 400 },
    { kind: "route", decision: decision({
      alias: "qwen3-coder-480b-a35b-instruct", free: true, provider: "openrouter", level: "frontier", effort: "max",
      why: "cross-file timing bug with a flaky external dependency, Windows-only, and the user asks for a judgement call on the retry budget, so it needs both breadth and depth",
      elapsed_ms: 8000, judge_error: "timed out after 8000 ms; used strong · medium", fallbacks: ["opus", "openrouter/anthropic/claude-opus-5-5-20261101-thinking-extended", "codex/gpt-5-codex"],
    }), account: "Aleksandra Wiśniewska-Kowalczyk (personal)" },
    { kind: "thinking", text: "The mock is created per test.", provider: "claude" },
    { kind: "tool_use", id: "w1", name: "Bash", input: { command: `cd "${LONG_CWD}" && RUST_TEST_THREADS=1 RUST_BACKTRACE=1 cargo test --package checkout-service-v2 --test checkout -- retries_after_timeout --exact --nocapture 2>&1 | tee target/flake-run-2026-12-04T14-30-00Z.log` }, subagent: false },
    { kind: "tool_result", tool_use_id: "w1", content: stack(180), is_error: true },
    { kind: "tool_use", id: "w2", name: "mcp__github-enterprise-northwind-industries-holdings__create_pull_request_review_comment", input: { owner: "northwind-industries-holdings", repo: "northwind-industries-holdings-monorepo", pull_number: 1284, body: "This sleep races the mock." }, subagent: false },
    { kind: "tool_result", tool_use_id: "w2", content: "{\"id\":9f8e7d6c,\"html_url\":\"https://github.northwind-industries-holdings.example.com/northwind-industries-holdings/northwind-industries-holdings-monorepo/pull/1284#discussion_r1284000000\"}", is_error: false },
    { kind: "tool_use", id: "w3", name: "Edit", input: {
      file_path: `${LONG_CWD}/src/payments/mock/payment_mock_with_retry_budget_and_backoff.rs`,
      old_string: Array.from({ length: 30 }, (_, i) => `    let backoff_${i} = Duration::from_millis(BASE_BACKOFF_MS * 2u64.pow(${i}));`).join("\n"),
      new_string: Array.from({ length: 30 }, (_, i) => `    let backoff_${i} = jittered(BASE_BACKOFF_MS, ${i}, &mut rng);`).join("\n"),
    }, subagent: false },
    { kind: "tool_result", tool_use_id: "w3", content: "ok", is_error: false },
    { kind: "subagent", model: "opencode/deepseek-v3.2-exp-reasoner-free", prompt: "Read every test in packages/checkout-service-v2/tests and list the ones that use a fixed sleep instead of waiting on a signal, with file:line", output: "tests/checkout.rs:41\ntests/checkout.rs:88\ntests/cart.rs:12\ntests/refunds.rs:301", ok: false, elapsed_ms: 412_000 },
    { kind: "notice", level: "warn", text: "Aleksandra Wiśniewska-Kowalczyk (personal) hit its 5-hour limit. Switching to Jo; the session continues there with a summary. Resets in 4h 59m." },
    { kind: "clarify", prompt: "fix it", questions: [
      "Which runner: windows-2025, windows-2025-arm64, or both?",
      "Is the retry budget of 3 fixed by the product spec at https://example.com/workspaces/acme/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments&filter=unresolved",
      "?",
    ] },
    { kind: "assistant", text: "نور الهدى: الاختبار يتسابق مع المحاكي. 👩🏽‍💻 The test races the payment mock; see target/flake-run-2026-12-04T14-30-00Z.log", provider: "openrouter" },
    { kind: "turn_done", cost_usd: 0.0004, input_tokens: 999_999, output_tokens: 1, account: "Aleksandra Wiśniewska-Kowalczyk (personal)" },
  ];

  const titles = [
    "Aleksandra's checkout-flake investigation: why d…",
    "Jo",
    "👩🏽‍💻 fix the 🦊 build",
    "نور الهدى: ترجمة واجهة الإعدادات",
    "x",
    "packages/checkout-service-v2/src/payments/mock/…",
    "Benachrichtigungseinstellungen",
    "Đặng Thị Ngọc Hân · review the refund flow",
  ];
  const sessions: Session[] = [session("w-main", titles[0], LONG_CWD, t, entries, { tasks, context_tokens: 1_284_000 })];
  for (let i = 1; i < 37; i++) {
    const title = titles[i % titles.length];
    sessions.push(session(`w${i}`, title, i % 2 ? LONG_CWD : "D:/x", t - (i === 1 ? 59 : i * 9 * DAY), []));
  }
  // A 200-character folder name, for the sidebar and the picker.
  sessions.push(session("w-long", "x", `D:/work/${"very-long-folder-name-".repeat(9)}ok`, t - 120, []));
  sessions.push(session("wc1", "Paramètres de confidentialité et de sécurité: reformuler l'écran", "", t - 400 * DAY, [
    { kind: "user", text: "Paramètres de confidentialité et de sécurité", ts: t - 400 * DAY },
    { kind: "assistant", text: "Ok.", provider: "anthropic" },
  ]));

  const limitedUntil = t + 4 * 3600 + 59 * 60;
  return {
    config: cfg,
    themes: [...BUILTIN, theme("northwind-holdings-high-contrast-dark-2026_v2", ["#000000", "#050505", "#ffffff", "#ffffff", "#c8c8c8", "#ffd400", "#00e5ff", "#00ff85", "#ffd400", "#ff4d4d"], false)],
    accounts: [
      account("a1", "Aleksandra Wiśniewska-Kowalczyk (personal)", "enterprise", { active: true, limited_until: limitedUntil, last_error: "rate_limit_error: This request would exceed your organization's rate limit of 400,000 input tokens per minute", pct: 100, window_tokens: 1_284_000_000, week_tokens: 9_999_999 }),
      account("default", "default", "pro", { signed_in: false, pct: null, window_tokens: 999, week_tokens: 0 }),
      account("a3", "Jo", "max 20x", { pct: 81, window_tokens: 1000, week_tokens: 1_000_000 }),
      disabled(account("a4", "🦊 work", "team", { pct: 0 })),
    ],
    tools: { ...TOOLS, opencode_path: null, opencode_version: null, claude_version: "2.1.104 (Claude Code) built 2026-11-28 from 9f8e7d6c5b4a", routee_home: "C:/Users/Łukasz Żółkiewski-Brzęczyszczykiewicz/.routee" },
    sessions,
    codex: [
      codexStatus("default", { signed_in: null }, { installed: true }),
      codexStatus("x1", { email: LONG_EMAIL, plan: "ChatGPT Enterprise (northwind-industries-holdings)", used_pct: 100 }, { limited_until: limitedUntil, limit_estimated: true }),
      codexStatus("x2", { signed_in: false, app_server: false }),
    ],
    providerStatus: [
      { id: "northwind-azure-openai-eastus2-prod", ready: true, key_source: "env" },
      { id: "g", ready: true, key_source: "not needed" },
      { id: "openrouter", ready: false, key_source: "none" },
    ],
    ocModels: Array.from({ length: 40 }, (_, i) => `opencode/model-${i}-free`),
    skills: [
      skill("frontend-design-system-audit-and-token-migration", "Audit every component against the design tokens, list each hard-coded colour, radius and spacing value with file:line, then migrate them in batches of ten with a visual diff per batch.", "~/.claude/plugins/marketplaces/northwind-industries-holdings/skills"),
      skill("x", ""),
      skill("ревью", "Проверяет изменения перед коммитом и находит ошибки."),
      ...Array.from({ length: 22 }, (_, i) => skill(`skill-${i + 1}`, "Does one thing well.")),
    ],
    phone: phone({
      listening: ["[fd7a:115c:a1e0:ab12:4843:cd96:6258:b240]:7480", "10.147.17.201:7480"],
      errors: ["couldn't listen on 192.168.1.50:7480: An attempt was made to access a socket in a way forbidden by its access permissions. (os error 10013)"],
      waiting: 1,
      idle_secs: 0,
      assistant: {
        active: null, auto: null,
        options: [["openrouter-eu-west-self-hosted/qwen3-coder-480b-a35b-instruct-turbo-preview-2026-11", "qwen3-coder-480b-a35b-instruct-turbo-preview · openrouter-eu-west-self-hosted"]],
      },
      relay: { url: cfg.phone.relay_url, state: "connected", detail: null, name: "Łukasz's desktop (northwind-industries-holdings, 3rd floor)" },
      devices: [
        { id: "d1", name: "Aleksandra's Samsung Galaxy Z Fold7 (work profile)", paired_at: t - 30 * DAY, last_seen: t, connected: false, unlocked: false },
        { id: "d2", name: "J", paired_at: t - DAY, last_seen: null, connected: false, unlocked: false },
        { id: "d3", name: "Pixel 9 Pro XL", paired_at: t - 3 * DAY, last_seen: t - 60, connected: true, unlocked: true },
      ],
      speech: {
        state: "failed", problem: "onnxruntime: LoadLibraryExW failed for C:/Users/Łukasz Żółkiewski-Brzęczyszczykiewicz/.routee/phone/models/kokoro-int8-en/model.onnx (error 126: The specified module could not be found.)",
        auto_stt: "parakeet", downloading: true, download_error: null,
        models: [
          { id: "parakeet-tdt-0.6b-ultra-int8", label: "Parakeet TDT 0.6B Ultra (int8)", bytes: 670_576_835, installed: false, needed: true, done: 1_284_000 },
          { id: "kokoro-int8-en", label: "Kokoro int8 (en)", bytes: 99_999, installed: true, needed: true, done: null },
          { id: "whisper-base.en", label: "Whisper base.en", bytes: 148_000_000, installed: true, needed: false, done: null },
        ],
      },
    }),
    ifaces: [
      { name: "Tailscale Tunnel #2 (Wintun Userspace Tunnel)", addr: "fd7a:115c:a1e0:ab12:4843:cd96:6258:b240", kind: "tailscale" },
      { name: "ZeroTier One [8056c2e21c000001]", addr: "10.147.17.201", kind: "zerotier" },
      { name: "Wi-Fi", addr: "192.168.1.50", kind: "lan" },
      { name: "vEthernet (WSL (Hyper-V firewall))", addr: "172.29.160.1", kind: "lan" },
      { name: "Loopback Pseudo-Interface 1", addr: "127.0.0.1", kind: "loopback" },
    ],
    design: {
      dir: `${LONG_CWD}/.routee/design`, stamp: 1,
      canvas: {
        artboards: [
          board("settings-profile-api-keys-danger-zone-v", "Settings · Profile, API keys & danger zone (variant B — dense, for the enterprise admin console)", 0, 1440, 900),
          board("m", "", 1540, 390, 844),
          board("x", "x", 2030, 120, 120),
        ],
        comments: [
          comment("c1", "settings-profile-api-keys-danger-zone-v", "See https://example.com/workspaces/acme/projects/q3-launch/docs/9f8e7d6c5b4a?tab=comments&filter=unresolved before changing the danger zone copy", { reply: "Changed the copy to match the doc; the red button now says \"Delete northwind-industries-holdings workspace\"." }),
          comment("c2", "m", "?", { x: 380, y: 830 }),
          comment("c3", "gone", "comment on an artboard that was deleted", { resolved: true }),
          ...Array.from({ length: 9 }, (_, i) => comment(`c${i + 4}`, "settings-profile-api-keys-danger-zone-v", `tighten spacing ${i + 1}`, { x: 100 + i * 20, y: 100 })),
        ],
      },
    },
    routes: [
      route(0, "frontier", "max", "qwen3-coder-480b-a35b-instruct", true, longPrompt.replace(/\s+/g, " ").slice(0, 120)),
      route(1, "light", "low", "j", false, "x"),
      route(2, "strong", "xhigh", "gpt5codex-azure-eastus2", false, "packages/checkout-service-v2/src/payments/mock/payment_mock_with_retry_budget_and_backoff.rs"),
      ...Array.from({ length: 297 }, (_, i) => route(3 + i, (["light", "mid", "strong", "frontier"] as const)[i % 4], (["low", "medium", "high", "xhigh", "max"] as const)[i % 5], "sonnet", false, "routine prompt")),
    ],
    judgePrompt: JUDGE_PROMPT,
  };
}

// ---------- empty ----------

function empty(): Fixture {
  const cfg = baseConfig([]);
  cfg.codex.accounts = [];
  cfg.providers = [];
  cfg.mcp_servers = [];
  cfg.skills = { disabled: [], autoload: [] };
  cfg.phone = { ...cfg.phone, enabled: false, bind_addrs: [] };
  cfg.default_cwd = null;
  return {
    config: cfg,
    themes: BUILTIN,
    // The backend always has its default account.
    accounts: [account("default", "default", "pro", { signed_in: false })],
    tools: { ...TOOLS, claude_path: null, claude_version: null, opencode_path: null, opencode_version: null, codex_path: null, codex_version: null },
    sessions: [],
    codex: [],
    providerStatus: [],
    ocModels: [],
    skills: [],
    phone: phone({ enabled: false, listening: [], devices: [], fingerprint: null, idle_secs: null }),
    ifaces: [],
    design: { dir: "", stamp: 1, canvas: { artboards: [], comments: [] } },
    routes: [],
    judgePrompt: "",
  };
}

// ---------- one of everything ----------

function one(): Fixture {
  const d = demo();
  const t = now();
  d.config.router.catalog = [DEMO_CATALOG[0]];
  d.config.mcp_servers = [d.config.mcp_servers[0]];
  d.config.providers = [d.config.providers[0]];
  d.config.skills.autoload = [];
  d.accounts = [account("default", "default", "pro", { active: true, pct: 1, window_tokens: 1, week_tokens: 1 })];
  d.sessions = [session("s1", "one", "C:/Users/sam/projects/shop-api", t - 60, [
    { kind: "user", text: "one", ts: t - 60 },
    { kind: "route", decision: decision({ elapsed_ms: 1000, fallbacks: [] }), account: null },
    { kind: "thinking", text: "one line", provider: "claude" },
    { kind: "tool_use", id: "o1", name: "Grep", input: { pattern: "x" }, subagent: false },
    { kind: "tool_result", tool_use_id: "o1", content: "a\nb\nc\nd", is_error: false },
    { kind: "assistant", text: "1", provider: "claude" },
    { kind: "turn_done", cost_usd: 0.001, input_tokens: 1, output_tokens: 1, account: null },
  ], { tasks: [{ content: "one task", status: "pending" }], context_tokens: 1 })];
  d.skills = [d.skills[0]];
  d.codex = [d.codex[0]];
  d.phone = phone({ waiting: 1, idle_secs: 60, devices: [{ id: "d1", name: "Pixel 9", paired_at: t - DAY, last_seen: t - 60, connected: false, unlocked: false }] });
  d.ifaces = [d.ifaces[0]];
  d.design.canvas = { artboards: [board("one", "one", 0, 600, 400)], comments: [comment("c1", "one", "one comment")] };
  d.routes = [route(1, "mid", "medium", "sonnet", false, "one")];
  return d;
}

// ---------- huge ----------

function huge(): Fixture {
  const d = demo();
  const t = now();
  const levels = ["light", "mid", "strong", "frontier"] as const;
  d.config.router.catalog = Array.from({ length: 400 }, (_, i) =>
    model(`openrouter/vendor-${i % 37}/model-${i}-instruct`, `m${i}`, "openrouter", levels[i % 4], { free: i % 3 === 0 }));
  d.config.mcp_servers = Array.from({ length: 60 }, (_, i) => mcp(`server-${i}`, "npx", ["-y", `@example/mcp-server-${i}`]));
  d.accounts = Array.from({ length: 40 }, (_, i) => account(`a${i}`, `account-${i + 1}`, "max 5x", { active: i === 0, pct: (i * 7) % 101, window_tokens: i * 12_345, week_tokens: i * 123_456 }));
  const big: Entry[] = [];
  for (let i = 0; i < 500; i++) {
    big.push({ kind: "user", text: `step ${i}: keep going`, ts: t - (500 - i) * 60 });
    big.push({ kind: "tool_use", id: `h${i}`, name: "Read", input: { file_path: `src/module_${i}.rs` }, subagent: false });
    big.push({ kind: "tool_result", tool_use_id: `h${i}`, content: Array.from({ length: 12 }, (_, j) => `line ${j}`).join("\n"), is_error: false });
    big.push({ kind: "assistant", text: `Read module ${i}. Nothing suspicious.`, provider: "claude" });
  }
  d.sessions = [session("h-main", "a very long session", "C:/Users/sam/projects/shop-api", t, big, {
    tasks: Array.from({ length: 200 }, (_, i) => ({ content: `task ${i + 1}`, status: i < 50 ? "completed" : "pending" })),
    context_tokens: 198_000,
  })];
  for (let i = 1; i < 500; i++) d.sessions.push(session(`h${i}`, `chat ${i}`, `C:/Users/sam/projects/${i % 50 ? "shop-api" : `service-${i}`}`, t - i * 3600, []));
  d.skills = Array.from({ length: 120 }, (_, i) => skill(`skill-${i + 1}`, "Does one thing well."));
  d.phone = phone({ devices: Array.from({ length: 30 }, (_, i) => ({ id: `d${i}`, name: `Phone ${i + 1}`, paired_at: t - i * DAY, last_seen: t - i * 3600, connected: i < 3, unlocked: false })) });
  d.design.canvas = {
    artboards: Array.from({ length: 60 }, (_, i) => board(`b${i}`, `board ${i + 1}`, (i % 10) * 1540, 1440, 900)).map((b, i) => ({ ...b, y: Math.floor(i / 10) * 1000 })),
    comments: Array.from({ length: 300 }, (_, i) => comment(`c${i + 1}`, `b${i % 60}`, `comment ${i + 1}`)),
  };
  d.routes = Array.from({ length: 300 }, (_, i) => route(i, levels[i % 4], (["low", "medium", "high", "xhigh", "max"] as const)[i % 5], "sonnet", false, `prompt ${i}`));
  return d;
}

export function build(mode: Mode): Fixture {
  switch (mode) {
    case "worst": return worst();
    case "empty": return empty();
    case "one": return one();
    case "huge": return huge();
    default: return demo();
  }
}

export { summary };
