// Typed wrappers around the Rust commands and the event stream.
import type { DirEntry } from "./pathpick";
import type { Draft, Question } from "./question";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/** A folder as routee's file picker sees it (src-tauri/src/browse.rs). */
export interface DirListing {
  path: string;
  parent: string | null;
  entries: DirEntry[];
  /** The folder had more than the picker lists. */
  truncated: boolean;
  roots: { name: string; path: string }[];
}

export type Level = "light" | "mid" | "strong" | "frontier";
export type Effort = "low" | "medium" | "high" | "xhigh" | "max";
/** A folder rule (4.12): chats in that folder never route below the floor. */
export type ProjectPolicy = { cwd: string; floor: Level | null };
/** A routing rule for one chat (audit 4.12): stacks with the folder rule; the stricter applies. */
export type RouteRule = { floor: Level | null };
export type Mode = "manual" | "accept-edits" | "plan" | "auto";

export interface Axes {
  scope: number;
  reasoning: number;
  ambiguity: number;
  risk: number;
  context: number;
  verify: number;
}

export interface Decision {
  level: Level;
  effort: Effort;
  model: string;
  alias: string;
  /** "claude", "zen", "codex", or an API provider id (anthropic, openrouter, …). */
  provider: string;
  axes: Axes;
  why: string;
  source: "judge" | "default" | "heuristic" | "override";
  elapsed_ms: number;
  judge_error: string | null;
  judged_by?: string | null;
  questions: string[];
  fallbacks: string[];
  /** The steps behind the pick (older sessions don't have it). */
  trace?: Trace;
  /** The route log row for this pick: what a higher/lower vote is saved against. */
  log_id?: string | null;
}

export interface StatRow {
  key: string;
  decisions: number;
  judged: number;
  judge_errors: number;
  avg_judge_ms: number;
  level_changed: number;
  raised: number;
  lowered: number;
  sticky: number;
  with_outcome: number;
  done: number;
  tool_calls: number;
  tool_errors: number;
  corrected: number;
  /** Votes that the route should have been higher or lower. */
  voted_higher: number;
  voted_lower: number;
  /** Test commands the agent ran, and how many failed. */
  test_commands: number;
  test_failures: number;
}

/** A route preview with what it would cost on a per-token API (null for Claude, Codex or no price). */
export interface RouteEstimate {
  decision: Decision;
  cost_usd: number | null;
}

/** How the judge has been doing: the models it would ask, and each one's calls so far. */
export interface JudgeHealth {
  chain: string[];
  models: { model: string; calls: number; failures: number; avg_ms: number }[];
}

export interface RouterStats {
  by_judge: StatRow[];
  by_prompt: StatRow[];
  by_model: StatRow[];
  by_task: StatRow[];
}

export interface Trace {
  /** What the judge asked for, level effort. */
  judged: string | null;
  /** Set when tempering lowered the ask: what it came down from. */
  eased_from: string | null;
  /** Set when low confidence raised the level: the level it came up from. */
  raised_from: string | null;
  /** Why the pick stayed on, or left, the session's model. */
  sticky: string | null;
  /** What kind of task the judge called it (edit, debug, ui, ...). */
  task?: string | null;
  /** This route is the planning phase of a two-phase turn. */
  planning?: boolean;
  /** Catalog models that weren't candidates, each with the reason (id, reason). */
  excluded: [string, string][];
}

export interface ModelEntry {
  tools?: boolean | null;
  web?: boolean | null;
  bulk_parallel?: boolean | null;
  reasoning?: boolean | null;
  cache_seconds?: number | null;
  id: string;
  alias: string;
  /** "claude", "zen", "codex", or an API provider id (anthropic, openrouter, …). */
  provider: string;
  level: Level;
  enabled: boolean;
  /** You set the level; ranking leaves it alone. */
  pinned: boolean;
  /** "you", "judge", "metadata", "family", "codex", or "" for a starting estimate. */
  level_by: string;
  level_note: string;
  /** Left Zen's list, so routee turned it off. */
  unlisted: boolean;
  claude_listed?: boolean;
  /** The effort levels this model offers (empty: not known, a guess by provider is used). */
  efforts: string[];
  /** US dollars per million input and output tokens, when the provider lists them. */
  price_in?: number | null;
  price_out?: number | null;
}

export interface RankReport {
  sync: { added: string[]; turned_off: string[]; back: string[]; judge_replaced: [string, string] | null };
  ranked_by: string;
  ranked: number;
  changed: number;
  problems: string[];
}

export interface CodexAccount {
  id: string;
  name: string;
  /** null: Codex's normal ~/.codex; otherwise this account's CODEX_HOME. */
  home: string | null;
  enabled: boolean;
}

export interface CodexStatus {
  id: string;
  installed: boolean;
  info: {
    /** null when it couldn't be asked. */
    signed_in: boolean | null;
    kind: string | null;
    email: string | null;
    plan: string | null;
    used_pct: number | null;
    limit_reset: number | null;
    /** false: an older CLI, run through `codex exec` (no approvals). */
    app_server: boolean;
  };
  limited_until: number | null;
  limit_estimated: boolean;
  last_error: string | null;
  window_tokens: number;
  week_tokens: number;
}

export interface Task {
  content: string;
  status: "pending" | "in_progress" | "completed" | string;
}

export type Entry =
  | { kind: "user"; text: string; ts: number }
  | { kind: "route"; decision: Decision; account: string | null }
  | { kind: "assistant"; text: string; provider: string }
  /** What the model showed of its thinking (a summary for Claude). */
  | { kind: "thinking"; text: string; provider: string }
  | { kind: "tool_use"; id: string; name: string; input: any; subagent: boolean }
  | { kind: "tool_result"; tool_use_id: string; content: string; is_error: boolean }
  | { kind: "subagent"; model: string; prompt: string; output: string; ok: boolean; elapsed_ms: number }
  | { kind: "notice"; level: "dim" | "warn" | "err" | string; text: string }
  | { kind: "clarify"; questions: string[]; prompt: string }
  | { kind: "file"; name: string; path: string; bytes: number }
  | { kind: "turn_done"; cost_usd: number; input_tokens: number; output_tokens: number; account: string | null };

export interface Session {
  id: string;
  title: string;
  cwd: string;
  created: number;
  updated: number;
  claude_session_id: string | null;
  claude_account: string | null;
  entries: Entry[];
  tasks: Task[];
  context_tokens: number;
  /** Snapshots of the folder taken before each prompt, for rewinding. `entry` indexes `entries`. */
  checkpoints?: { entry: number; commit: string; ts: number }[];
  /** This chat's own routing rule (audit 4.12), or null. */
  route_rule?: RouteRule | null;
}

export interface SessionSummary {
  id: string;
  title: string;
  cwd: string;
  updated: number;
  open_tasks: number;
  pinned?: boolean;
  archived?: boolean;
  /** "running", "waiting" (for an approval), "error", "question", or "". */
  status: string;
}

export interface Account {
  id: string;
  name: string;
  config_dir: string | null;
  plan: string;
  enabled: boolean;
  token_budget_5h: number;
  token_budget_week: number;
}

export interface AccountView {
  account: Account;
  config_dir: string;
  signed_in: boolean;
  active: boolean;
  limited_until: number | null;
  last_error: string | null;
  window_tokens: number;
  window_cost: number;
  window_reset: number;
  week_tokens: number;
  pct: number | null;
  week_pct: number | null;
  week_reset: number;
}

export interface McpServer {
  name: string;
  transport: "stdio" | "http";
  command: string;
  args: string[];
  env: Record<string, string>;
  url: string;
  headers: Record<string, string>;
  enabled: boolean;
  scope: string;
}

export interface Config {
  claude_path: string;
  codex: { enabled: boolean; path: string; accounts: CodexAccount[] };
  default_cwd: string | null;
  theme: string;
  accounts: Account[];
  failover: {
    auto_switch: boolean;
    switch_early_pct: number;
    carry_context: boolean;
    model_fallback: boolean;
    order: string;
    cooldown_minutes: number;
    retry_limit_attempts: number;
    wait_for_reset: boolean;
  };
  router: {
    enabled: boolean;
    judge_enabled: boolean;
    second_judge: boolean;
    /** Judge models the router may ask; empty allows any. */
    judge_allowed_models: string[];
    judge_model: string;
    judge_fallback: boolean;
    judge_timeout_ms: number;
    claude_judge_timeout_ms: number;
    codex_judge_timeout_ms: number;
    skip_short_chars: number;
    learn_from_overrides: boolean;
    ask_when_unclear: boolean;
    two_phase: boolean;
    mid_turn_escalation: boolean;
    mode: string;
    project_policies: ProjectPolicy[];
    decompose: boolean;
    artificial_analysis_key: string;
    unclear_threshold: number;
    catalog: ModelEntry[];
    rank_every_hours: number;
    catalog_rev: number;
  };
  mcp_servers: McpServer[];
  skills: { disabled: string[]; autoload: string[] };
  compact: { enabled: boolean; threshold_tokens: number };
  optimize: { enabled: boolean; compress_prompts: boolean; terse_replies: boolean };
  safety: { fallback_on_refusal: boolean; allow_zen_downgrade: boolean; refusal_patterns: string[]; max_turn_usd: number; max_day_usd: number };
  limit_patterns: string[];
  providers: ApiProvider[];
  agent: { max_steps: number; bash_timeout_secs: number; max_tool_output: number; context_window: number };
  /** Show the models' thinking in sessions, where the runner gives it out. */
  show_thinking: boolean;
  notifications: boolean;
  /** A small model names a new chat from its first prompt. */
  auto_title: boolean;
  /** The phone link. Changed only through `api.phone.save`. */
  phone: PhoneConfig;
  /** How long an agent waits for an answer to `ask_user_question`. */
  questions: { timeout_secs: number };
}

export interface PhoneConfig {
  enabled: boolean;
  port: number;
  bind_addrs: string[];
  /** The relay (`wss://host`), or "" for none. Changed only by `api.phone.relayJoin/relayLeave`. */
  relay_url: string;
}

export interface PhoneRelay {
  url: string;
  /** "refused" means routee has to join again with a new invite. */
  state: "connecting" | "connected" | "offline" | "refused";
  detail: string | null;
  /** The name the relay has for this routee. */
  name: string | null;
}

export interface PhoneIface {
  name: string;
  addr: string;
  kind: "tailscale" | "zerotier" | "wireguard" | "lan" | "loopback";
}

export interface PhoneDevice {
  id: string;
  name: string;
  paired_at: number;
  last_seen: number | null;
  connected: boolean;
  unlocked: boolean;
}

export interface PhoneStatus {
  enabled: boolean;
  port: number;
  listening: string[];
  errors: string[];
  fingerprint: string | null;
  pairing_open: boolean;
  devices: PhoneDevice[];
  relay: PhoneRelay | null;
}

export interface PhonePairing {
  /** QR modules row by row, `width * width`, true = dark. */
  qr: boolean[];
  width: number;
  addrs: string[];
  port: number;
  /** The relay the phone will use (then `addrs` is empty). */
  relay: string | null;
  fingerprint: string;
  expires: number;
}

export interface ApiProvider {
  id: string;
  name: string;
  /** "openai" (OpenAI-compatible) or "anthropic". */
  kind: string;
  base_url: string;
  api_key: string | null;
  key_env: string;
  enabled: boolean;
}

export interface ProviderStatus {
  id: string;
  ready: boolean;
  key_source: "stored" | "env" | "none" | "not needed";
}

export interface Skill {
  name: string;
  description: string;
  path: string;
  source: string;
  enabled: boolean;
}

export interface Theme {
  name: string;
  bg: string;
  panel: string;
  border: string;
  fg: string;
  dim: string;
  accent: string;
  accent2: string;
  ok: string;
  warn: string;
  err: string;
  surface: string;
  font: string;
  mono: string;
  display: string;
  builtin: boolean;
}

export interface ToolStatus {
  claude_path: string | null;
  claude_version: string | null;
  codex_path: string | null;
  codex_version: string | null;
  routee_home: string;
}

export interface Artboard {
  id: string;
  name: string;
  x: number;
  y: number;
  w: number;
  h: number;
  note: string;
}

export interface DesignComment {
  id: string;
  artboard: string;
  x: number;
  y: number;
  text: string;
  author: string;
  resolved: boolean;
  reply: string;
  created: number;
}

export interface DesignState {
  dir: string;
  stamp: number;
  canvas: { artboards: Artboard[]; comments: DesignComment[] };
}

export interface McpTest {
  ok: boolean;
  tools: string[];
  error: string | null;
}

export type UiEvent =
  | { type: "entry"; session_id: string; entry: Entry }
  | { type: "delta"; session_id: string; text: string }
  | { type: "thinking_delta"; session_id: string; text: string }
  | { type: "tasks"; session_id: string; tasks: Task[] }
  | { type: "busy"; session_id: string; busy: boolean }
  /** `returned`: how many prompts were taken off the queue unrun; `takeReturned` gets them. */
  | { type: "queue"; session_id: string; items: string[]; returned: number }
  | { type: "permission"; request_id: string; session_id: string; tool_name: string; input: any }
  | { type: "permission_resolved"; request_id: string }
  /** An agent asked the user (`ask_user_question`); shown until `question_resolved`. */
  | ({ type: "question" } & Asked)
  | { type: "question_resolved"; request_id: string }
  | { type: "sessions" }
  | { type: "reload"; session_id: string }
  | { type: "accounts" }
  | { type: "themes" }
  | { type: "design"; cwd: string }
  | { type: "config"; summary: string }
  | { type: "trust" }
  | { type: "phone" };

/** A question an agent is waiting on. `expires`: when it times out (unix seconds). */
export interface Asked { request_id: string; session_id: string; questions: Question[]; expires: number }

export interface FolderTrust {
  trusted: boolean;
  /** The trusted folder that covers this one: itself or a parent. */
  by: string | null;
}

export const api = {
  getConfig: () => invoke<Config>("get_config"),
  saveConfig: (cfg: Config) => invoke<void>("save_config", { cfg }),
  checkTools: () => invoke<ToolStatus>("check_tools"),
  providerStatus: () => invoke<ProviderStatus[]>("provider_status"),
  /** Ids of the enabled models that can run now (signed in, installed, key set). */
  usableModels: () => invoke<string[]>("usable_models"),
  testProvider: (id: string) => invoke<string[]>("test_provider", { id }),
  rankModels: () => invoke<RankReport>("rank_models"),
  codexStatus: () => invoke<CodexStatus[]>("codex_status"),
  /** Resolves when the browser sign-in finishes: "done", or "terminal" for an older CLI. */
  codexLogin: (id: string) => invoke<string>("codex_login", { id }),
  codexLogout: (id: string) => invoke<void>("codex_logout", { id }),
  codexAddAccount: (name: string) => invoke<Config>("codex_add_account", { name }),

  listSessions: () => invoke<SessionSummary[]>("list_sessions"),
  getSession: (id: string) => invoke<Session>("get_session", { id }),
  newSession: (cwd?: string) => invoke<Session>("new_session", { cwd: cwd ?? null }),
  /** Attaches a project folder to a session, or moves it to another one. */
  setSessionCwd: (id: string, cwd: string) => invoke<Session>("set_session_cwd", { id, cwd }),
  /** Makes a new empty folder to work in, trusted, and returns its path. */
  newScratchFolder: () => invoke<string>("new_scratch_folder"),
  /** What is in a folder, for routee's own file picker (src-tauri/src/browse.rs). No path is the home folder. */
  listDir: (path?: string) => invoke<DirListing>("list_dir", { path: path ?? null }),
  deleteSession: (id: string) => invoke<void>("delete_session", { id }),
  /** Opens a link in the user's browser (https only). */
  markSession: (id: string, pinned: boolean, archived: boolean) => invoke<void>("mark_session", { id, pinned, archived }),
  searchChats: (query: string) => invoke<string[]>("search_chats", { query }),
  configWarning: () => invoke<string | null>("config_warning"),
  openLink: (url: string) => invoke<void>("open_link", { url }),
  renameSession: (id: string, title: string) => invoke<void>("rename_session", { id, title }),
  setSessionRouteRule: (id: string, rule: RouteRule | null) => invoke<void>("set_session_route_rule", { id, rule }),
  /** Back to before the prompt at `entry`. `ts` is that prompt's time, null when undoing a rewind. */
  rewindSession: (id: string, entry: number, ts: number | null, conversation: boolean, code: boolean) =>
    invoke<void>("rewind_session", { id, entry, ts, conversation, code }),
  isBusy: (id: string) => invoke<boolean>("is_busy", { id }),
  /** Runs the prompt, or queues it behind a running turn (resolves true when queued).
   * `model` and `effort` pin the pickers; leave them out to let the router pick. */
  sendPrompt: (sessionId: string, prompt: string, mode: Mode, opts: { model?: string; effort?: Effort; attachments?: string[] } = {}) =>
    invoke<boolean>("send_prompt", { sessionId, prompt, mode, model: opts.model ?? null, effort: opts.effort ?? null, attachments: opts.attachments ?? [] }),
  queuedPrompts: (sessionId: string) => invoke<string[]>("queued_prompts", { sessionId }),
  unqueuePrompt: (sessionId: string, index: number) => invoke<boolean>("unqueue_prompt", { sessionId, index }),
  /** Prompts handed back from the queue (after a stop, an error or a question); taking clears them. */
  takeReturned: (sessionId: string) => invoke<string[]>("take_returned", { sessionId }),
  /** The slash commands Claude Code offered on its last run. */
  claudeCommands: () => invoke<string[]>("claude_commands"),
  /** Opens another window on the same running routee. */
  newWindow: () => invoke<void>("new_window"),
  stopTurn: (sessionId: string) => invoke<void>("stop_turn", { sessionId }),
  respondPermission: (requestId: string, allow: boolean, always: boolean, message?: string) =>
    invoke<void>("respond_permission", { requestId, allow, always, message }),
  /** Questions agents are waiting on, oldest first (for a window that opens while one waits). */
  pendingQuestions: () => invoke<Asked[]>("pending_questions"),
  /** One reply per question, in order; null dismisses. Rejects (and the question stays) when
   * a question has no answer. */
  answerQuestion: (requestId: string, replies: Draft[] | null) => invoke<void>("answer_question", { requestId, replies }),

  routePreview: (prompt: string, mode: Mode, sessionId: string | null) => invoke<Decision>("route_preview", { prompt, mode, sessionId }),
  /** The route a prompt would get, with its estimated API cost. Nothing is sent or logged. */
  routeEstimate: (prompt: string, mode: Mode, sessionId: string | null, model?: string, effort?: Effort) =>
    invoke<RouteEstimate>("route_estimate", { prompt, mode, sessionId, model: model ?? null, effort: effort ?? null }),
  /** Says the route in this chat turn should have been higher or lower. */
  routeFeedback: (sessionId: string, routeId: string, direction: "higher" | "lower") =>
    invoke<void>("route_feedback", { sessionId, routeId, direction }),
  judgeHealth: () => invoke<JudgeHealth>("judge_health"),
  /** Saves the route log where the person picks; null when they cancel. `model` "" exports all. */
  exportRouteLog: (model = "") => invoke<string | null>("export_route_log", { model }),
  routerStats: () => invoke<RouterStats>("router_stats"),
  refreshBenchmarks: () => invoke<number>("refresh_benchmarks"),
  getJudgePrompt: () => invoke<string>("get_judge_prompt"),
  savePastedImage: (bytes: Uint8Array, ext: string) => invoke<string>("save_pasted_image", bytes, { headers: { ext } }),
  readImageFile: async (path: string) => new Uint8Array(await invoke<ArrayBuffer>("read_image_file", { path })),
  saveJudgePrompt: (text: string) => invoke<string | null>("save_judge_prompt", { text }),

  listAccounts: () => invoke<AccountView[]>("list_accounts"),
  outputLog: () => invoke<Record<string, Record<string, number>>>("output_log"),
  spendToday: () => invoke<{ spent: number; cap: number }>("spend_today"),
  addAccount: (name: string, plan: string, tokenBudget5h: number) =>
    invoke<Account>("add_account", { name, plan, tokenBudget5h }),
  updateAccount: (account: Account) => invoke<void>("update_account", { account }),
  removeAccount: (id: string) => invoke<void>("remove_account", { id }),
  moveAccount: (id: string, delta: number) => invoke<void>("move_account", { id, delta }),
  switchAccount: (id: string) => invoke<void>("switch_account", { id }),
  loginAccount: (id: string) => invoke<void>("login_account", { id }),

  parseMcp: (input: string) => invoke<McpServer[]>("parse_mcp", { input }),
  addMcp: (servers: McpServer[]) => invoke<void>("add_mcp", { servers }),
  removeMcp: (name: string) => invoke<void>("remove_mcp", { name }),
  toggleMcp: (name: string) => invoke<void>("toggle_mcp", { name }),
  testMcp: (server: McpServer) => invoke<McpTest>("test_mcp", { server }),
  importClaudeMcp: () => invoke<McpServer[]>("import_claude_mcp"),

  listSkills: () => invoke<Skill[]>("list_skills"),
  toggleSkill: (name: string) => invoke<void>("toggle_skill", { name }),
  skillsDir: () => invoke<string>("skills_dir"),

  listThemes: () => invoke<Theme[]>("list_themes"),
  setTheme: (name: string) => invoke<void>("set_theme", { name }),
  saveTheme: (theme: Theme) => invoke<string>("save_theme", { theme }),
  openPath: (path: string) => invoke<void>("open_path", { path }),
  sideChat: (parent: string) => invoke<Session>("side_chat", { parent }),
  sideClear: (parent: string) => invoke<void>("side_clear", { parent }),
  gitChanges: (cwd: string) => invoke<GitView>("git_changes", { cwd }),
  artifactPublish: (session: string, kind: string, content: string) => invoke<string>("artifact_publish", { session, kind, content }),
  artifactRead: (session: string, path: string) => invoke<string>("artifact_read", { session, path }),
  artifactSave: (name: string, content: string) => invoke<void>("artifact_save", { name, content }),
  fileSave: (path: string) => invoke<void>("file_save", { path }),
  folderTrust: (cwd: string) => invoke<FolderTrust>("folder_trust", { cwd }),
  trustFolder: (cwd: string) => invoke<string>("trust_folder", { cwd }),
  untrustFolder: (cwd: string) => invoke<string[]>("untrust_folder", { cwd }),
  phone: {
    status: () => invoke<PhoneStatus>("phone_status"),
    interfaces: () => invoke<PhoneIface[]>("phone_interfaces"),
    save: (settings: PhoneConfig) => invoke<void>("phone_save", { settings }),
    pair: () => invoke<PhonePairing>("phone_pair"),
    cancelPair: () => invoke<void>("phone_cancel_pair"),
    revoke: (id: string) => invoke<boolean>("phone_revoke", { id }),
    relayJoin: (url: string, invite: string) => invoke<void>("phone_relay_join", { url, invite }),
    relayLeave: () => invoke<void>("phone_relay_leave"),
  },
  design: {
    load: (cwd: string) => invoke<DesignState>("design_load", { cwd }),
    stamp: (cwd: string) => invoke<number>("design_stamp", { cwd }),
    render: (cwd: string, id: string) => invoke<string>("design_render", { cwd, id }),
    place: (cwd: string, id: string, x: number, y: number, w?: number, h?: number) =>
      invoke<void>("design_place", { cwd, id, x, y, w: w ?? null, h: h ?? null }),
    rename: (cwd: string, id: string, name: string) => invoke<void>("design_rename", { cwd, id, name }),
    blank: (cwd: string, name: string, w: number, h: number) => invoke<string>("design_blank", { cwd, name, w, h }),
    duplicate: (cwd: string, id: string) => invoke<string>("design_duplicate", { cwd, id }),
    remove: (cwd: string, id: string) => invoke<void>("design_delete", { cwd, id }),
    comment: (cwd: string, artboard: string, x: number, y: number, text: string) =>
      invoke<string>("design_comment", { cwd, artboard, x, y, text }),
    resolve: (cwd: string, id: string, resolved: boolean) => invoke<void>("design_resolve", { cwd, id, resolved }),
    getTokens: (cwd: string) => invoke<string>("design_get_tokens", { cwd }),
    setTokens: (cwd: string, css: string) => invoke<void>("design_set_tokens", { cwd, css }),
    brief: (cwd: string, selected: string | null, request: string) =>
      invoke<string>("design_brief", { cwd, selected, request }),
  },
};

export function onEvent(cb: (e: UiEvent) => void): Promise<UnlistenFn> {
  return listen<UiEvent>("routee://event", (msg) => cb(msg.payload));
}

/** What a folder has that its remote doesn't (src-tauri/src/gitview.rs). */
export interface GitView {
  state: "ok" | "no_folder" | "untrusted" | "no_git" | "not_repo" | "error";
  message: string;
  base: string;
  files: GitFile[];
  more: number;
}
export interface GitFile {
  path: string;
  from: string | null;
  kind: "modified" | "new" | "deleted" | "renamed";
  add: number;
  del: number;
  note: "binary" | "large" | "link" | "unread" | null;
  hunks: { n: number; add: boolean; text: string }[][];
}
