// A project is a folder that has chats. Nothing is stored for it: everything here is worked out
// from the chat list. Also what the window needs to tell the user about, and nothing else.
import type { AccountView, Config, SessionSummary, ToolStatus } from "./api";

export type SettingsPage = "general" | "appearance" | "accounts" | "usage" | "models" | "tools" | "phone" | "advanced";

export const SETTINGS_PAGES: { id: SettingsPage; label: string }[] = [
  { id: "general", label: "General" },
  { id: "appearance", label: "Appearance" },
  { id: "accounts", label: "Accounts" },
  { id: "usage", label: "Usage" },
  { id: "models", label: "Models" },
  { id: "tools", label: "Tools" },
  { id: "phone", label: "Phone" },
  { id: "advanced", label: "Advanced" },
];

export interface Project {
  key: string;
  cwd: string;
  name: string;
  chats: SessionSummary[];
}

const SHOWN = 5;

/** One spelling per folder. Windows paths don't care about case; others do. */
export function folderKey(cwd: string): string {
  const p = cwd.replace(/\\/g, "/").replace(/(?<=[^/:])\/+$/, "");
  return /^([a-z]:|\/\/)/i.test(p) ? p.toLowerCase() : p;
}

const parts = (cwd: string) => cwd.split(/[\\/]+/).filter(Boolean);
const folderName = (cwd: string) => parts(cwd).pop() || cwd;

/** Folders newest first, chats without one last. */
export function groupByProject(list: SessionSummary[]): Project[] {
  const map = new Map<string, Project>();
  for (const s of [...list].sort((a, b) => b.updated - a.updated)) {
    const key = s.cwd ? folderKey(s.cwd) : "";
    let p = map.get(key);
    if (!p) map.set(key, (p = { key, cwd: s.cwd, name: s.cwd ? folderName(s.cwd) : "No folder", chats: [] }));
    p.chats.push(s);
  }
  const out = [...map.values()].sort((a, b) => Number(!a.key) - Number(!b.key));
  const count = new Map<string, number>();
  for (const p of out) count.set(p.name, (count.get(p.name) ?? 0) + 1);
  for (const p of out) {
    const parent = parts(p.cwd).slice(-2, -1)[0];
    if (p.key && count.get(p.name)! > 1 && parent) p.name = `${p.name} · ${parent}`;
  }
  return out;
}

export const PINNED = ":pinned";
export const ARCHIVED = ":archived";

/** The sidebar's groups: pinned chats, then a group per folder, then what was put away. */
export function sections(list: SessionSummary[]): Project[] {
  const newest = [...list].sort((a, b) => b.updated - a.updated);
  const group = (key: string, name: string, chats: SessionSummary[]) => (chats.length ? [{ key, cwd: "", name, chats }] : []);
  return [
    ...group(PINNED, "Pinned", newest.filter((c) => c.pinned && !c.archived)),
    ...groupByProject(newest.filter((c) => !c.pinned && !c.archived)),
    ...group(ARCHIVED, "Archived", newest.filter((c) => c.archived)),
  ];
}

/** The first few chats of a project, and the open one wherever it is. */
export function visibleChats(p: Project, current: string | null, all: boolean): SessionSummary[] {
  return all ? p.chats : p.chats.filter((c, i) => i < SHOWN || c.id === current);
}

export function recentFolders(list: SessionSummary[], max = 8): { cwd: string; name: string }[] {
  return groupByProject(list.filter((s) => s.cwd)).slice(0, max).map((p) => ({ cwd: p.cwd, name: p.name }));
}

/** The folders to offer: the latest few until a search, which looks through them all. */
export function foldersFound<T extends { cwd: string }>(all: T[], query: string, few = 8): T[] {
  const q = query.toLowerCase().trim();
  return q ? all.filter((f) => f.cwd.toLowerCase().includes(q)) : all.slice(0, few);
}

/** The status a closed project should show for its chats. */
export function urgent(list: SessionSummary[]): string {
  return ["waiting", "question", "error", "running"].find((s) => list.some((c) => c.status === s)) ?? "";
}

export const showContext = (tokens: number, threshold: number) => tokens > 0 && tokens >= threshold * 0.7;

export interface Notice {
  text: string;
  page: SettingsPage;
  tone: "err" | "warn";
  /** Set on a usage notice, for its meter. */
  pct?: number;
}

/** What needs the user. A healthy setup returns nothing. */
export function statusNotices(config: Config, tools: ToolStatus | null, accounts: AccountView[]): Notice[] {
  const out: Notice[] = [];
  const on = accounts.filter((a) => a.account.enabled);
  if (tools) {
    if (!tools.claude_path && on.length) out.push({ text: "Claude Code not found", page: "tools", tone: "err" });
    if (config.opencode.enabled && !tools.opencode_path) out.push({ text: "opencode not found", page: "tools", tone: "warn" });
    if (config.codex.enabled && !tools.codex_path) out.push({ text: "Codex not found", page: "tools", tone: "warn" });
  }
  for (const a of on) {
    if (!a.signed_in) out.push({ text: `${a.account.name}: sign in needed`, page: "accounts", tone: "warn" });
  }
  const active = on.find((a) => a.active) ?? on[0];
  if (active?.limited_until) out.push({ text: `${active.account.name} is limited`, page: "accounts", tone: "err", pct: 100 });
  else if ((active?.pct ?? 0) >= 80) out.push({ text: `${active.account.name}: ${active.pct}% used`, page: "accounts", tone: "warn", pct: active.pct! });
  if (config.optimize.enabled) out.push({ text: "Token saver on", page: "advanced", tone: "warn" });
  return out;
}
