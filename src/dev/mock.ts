// Dev-only: runs routee's UI in a plain browser (`npm run dev`, then http://localhost:1420) on
// fixture data, with a "Demo data / Worst case / Empty / One / Huge" switch at the bottom.
// main.ts loads this only when import.meta.env.DEV is set and Tauri isn't there, so it never
// reaches a production build or the real app window.
//
// The data enters where the real data does: Tauri's IPC. Views and styles are untouched.
import { emit } from "@tauri-apps/api/event";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import type { Config, Decision, DesignState, McpServer, PhonePairing, Session } from "../api";
import { build, MODES, summary, type Fixture, type Mode } from "./fixtures";

const EVENT = "routee://event";

export function install() {
  const want = new URLSearchParams(location.search).get("data");
  const mode: Mode = MODES.find((m) => m.id === want)?.id ?? "demo";
  const f = build(mode);

  // What the app keeps in localStorage is part of the data too: the router's matrix and recent
  // decisions read routee.routes, and the session view opens routee.session.
  // logRoute appends, so the newest decision is last.
  localStorage.setItem("routee.routes", JSON.stringify([...f.routes].sort((x, y) => x.ts - y.ts)));
  const first = f.sessions[0];
  if (first) localStorage.setItem("routee.session", first.id);
  else localStorage.removeItem("routee.session");

  mockWindows("main");
  mockIPC((cmd, args) => handle(f, mode, cmd, (args ?? {}) as Record<string, any>), { shouldMockEvents: true });
  // For poking the UI from the console or a test script: __routeeEmit({ type: "busy", ... }).
  (window as any).__routeeEmit = (e: unknown) => emit(EVENT, e);
  document.addEventListener("DOMContentLoaded", () => toggle(mode, f));
  if (document.readyState !== "loading") toggle(mode, f);
}

const clone = <T>(v: T): T => structuredClone(v);

/** Stands in for the system clipboard. */
let clipboard = "";

function handle(f: Fixture, mode: Mode, cmd: string, a: Record<string, any>): unknown {
  const sessions = f.sessions;
  const find = (id: string) => sessions.find((s) => s.id === id);
  const design = f.design;
  const board = (id: string) => design.canvas.artboards.find((b) => b.id === id);
  const touch = () => (design.stamp += 1);

  switch (cmd) {
    // ---------- config and catalog ----------
    case "get_config": return clone(f.config);
    case "save_config": f.config = clone(a.cfg as Config); return null;
    case "check_tools": return clone(f.tools);
    case "provider_status": return clone(f.providerStatus);
    case "test_provider":
      if (mode === "worst") throw "error sending request for url (https://northwind-azure-openai-eastus2-prod.openai.azure.com/openai/deployments/gpt-5-codex-2026-10-01/models): connection refused";
      return mode === "one" ? ["model-1"] : ["gpt-5-codex", "gpt-5", "gpt-5-mini"];
    case "rank_models":
      return mode === "worst"
        ? { sync: { added: ["zen/kimi-k2.5-free", "zen/deepseek-v3.2-exp-reasoner-free"], turned_off: ["zen/qwen3-coder-480b-a35b-instruct-free-preview"], back: [], judge_replaced: null }, ranked_by: "metadata", ranked: 1, changed: 0, problems: ["the judge timed out after 8000 ms, so metadata ranked the rest"] }
        : { sync: { added: [], turned_off: [], back: [], judge_replaced: null }, ranked_by: "judge", ranked: 4, changed: 1, problems: [] };
    case "route_preview": return preview(f, mode);
    case "get_judge_prompt": return f.judgePrompt;
    case "save_judge_prompt": f.judgePrompt = a.text || "default judge prompt"; return null;

    // ---------- sessions ----------
    // The demo shows every session status icon once.
    case "list_sessions": return sessions.map(summary).map((s, i) => (mode === "demo" ? { ...s, status: ["", "running", "waiting", "question", "error"][i] ?? "" } : s));
    case "get_session": {
      const s = find(a.id);
      if (!s) throw `no session ${a.id}`;
      return clone(s);
    }
    case "new_session": {
      const t = Math.floor(Date.now() / 1000);
      const s: Session = { id: `new${t}`, title: "new chat", cwd: a.cwd ?? "", created: t, updated: t, claude_session_id: null, claude_account: null, entries: [], tasks: [], context_tokens: 0 };
      sessions.unshift(s);
      return clone(s);
    }
    case "set_session_cwd": {
      const s = find(a.id);
      if (!s) throw `no session ${a.id}`;
      s.cwd = a.cwd;
      s.updated = Math.floor(Date.now() / 1000);
      return clone(s);
    }
    case "open_link": window.open(a.url, "_blank", "noopener"); return null;
    case "list_dir": {
      const p = a.path || "C:\\Users\\sam";
      const d = (name: string) => ({ name, path: `${p}\\${name}`, dir: true, hidden: name.startsWith(".") });
      const f = (name: string) => ({ name, path: `${p}\\${name}`, dir: false, hidden: false });
      return { path: p, parent: p.includes("\\") ? p.slice(0, p.lastIndexOf("\\")) || null : null, truncated: false,
        entries: [d("projects"), d("Documents"), d(".config"), f("notes.md"), f("todo.txt")],
        roots: [{ name: "Home", path: "C:\\Users\\sam" }, { name: "C:", path: "C:\\" }] };
    }
    case "new_scratch_folder": return `C:/Users/sam/routee-scratch/2026-12-07-${Math.random().toString(16).slice(2, 8)}`;
    case "mark_session": { const s: any = find(a.id); if (s) { s.pinned = a.pinned && !a.archived; s.archived = a.archived; } emit(EVENT, { type: "sessions" }); return null; }
    case "search_chats": return sessions.filter((s) => s.entries.some((e) => (e.kind === "user" || e.kind === "assistant") && e.text.toLowerCase().includes(String(a.query).toLowerCase()))).map((s) => s.id);
    case "rename_session": { const s = find(a.id); if (s) s.title = a.title; return null; }
    case "set_session_route_rule": { const s: any = find(a.id); if (s) s.route_rule = a.rule; return null; }
    case "rewind_session": {
      const s = find(a.id);
      if (!s) return null;
      if (a.conversation) { s.entries.splice(a.entry); s.checkpoints = (s.checkpoints ?? []).filter((c) => c.entry < a.entry); }
      if (a.code) {
        s.checkpoints = [...(s.checkpoints ?? []), { entry: s.entries.length, commit: "undo", ts: 0 }];
        s.entries.push({ kind: "notice", level: "ok", text: a.ts === null ? "put the files back" : "rewound the files" });
      }
      return null;
    }
    case "delete_session": f.sessions = sessions.filter((s) => s.id !== a.id); return null;
    case "is_busy": return false;
    case "send_prompt": return false;
    case "queued_prompts": return [];
    case "unqueue_prompt": return false;
    case "take_returned": return [];
    case "claude_commands": return ["compact", "context", "simplify", "code-review", "init"];
    case "new_window": return null;
    case "stop_turn":
    case "respond_permission":
      return null;
    // The worst case opens on a full popup: four questions, long text, every option.
    case "pending_questions":
      return mode !== "worst" ? [] : [{
        request_id: "q-worst", session_id: f.sessions[0]?.id ?? "", expires: Math.floor(Date.now() / 1000) + 600,
        questions: [1, 2, 3, 4].map((n) => ({
          question: `Should the migration for northwind-azure-openai-eastus2-prod-deployment-${n} run before or after the cache warm-up, given the replica lag we saw last week?`,
          header: `Decision ${n}`.slice(0, 12), multiSelect: n % 2 === 0,
          options: ["Before the warm-up", "After the warm-up", "Split it in two", "Skip it this release"].map((label) => ({
            label, description: "Takes longer but keeps every replica consistent while the deployment rolls out across regions",
          })),
        })),
      }];
    case "answer_question": return null;
    case "side_chat":
      return {
        ...f.sessions[0], id: `side-${a.parent}`, entries: [
          { kind: "user", text: "what is it doing to the checkout test?", ts: 0 },
          { kind: "assistant", text: "Replacing the fixed `sleep` with a wait on the mock, so it no longer races.", ts: 0 },
        ], tasks: [],
      };
    case "side_clear": return null;
    // The browser has no artifact server; a data: page runs in the same sandboxed frame.
    case "artifact_publish":
      return `data:${a.kind === "svg" ? "image/svg+xml" : "text/html"};charset=utf-8,${encodeURIComponent(String(a.content))}`;
    case "artifact_read": return "# Notes\n\nRead from `" + String(a.path) + "`.";
    case "artifact_save": return null;
    case "git_changes":
      if (!a.cwd) return { state: "no_folder", message: "", base: "", files: [], more: 0 };
      // The other project shows the panel's empty states.
      if (String(a.cwd).endsWith("routee")) return { state: "untrusted", message: "", base: "", files: [], more: 0 };
      return {
        state: "ok", message: "", base: "origin/main", more: 0,
        files: [
          { path: "tests/checkout.rs", from: null, kind: "modified", add: 1, del: 1, note: null, hunks: [[{ n: 41, add: false, text: "    sleep(Duration::from_millis(200));" }, { n: 41, add: true, text: "    mock.ready().await;" }]] },
          { path: "packages/checkout-service/src/very/deeply/nested/folder/with/a/long/name/PaymentRetryScheduler.integration.test.ts", from: null, kind: "new", add: 2, del: 0, note: null, hunks: [[{ n: 1, add: true, text: "<img src=x onerror=alert(1)> is shown as text, and this line is long enough that the box has to scroll sideways to show it" }, { n: 2, add: true, text: "" }]] },
          { path: "assets/logo.png", from: null, kind: "modified", add: 0, del: 0, note: "binary", hunks: [] },
          { path: "old.md", from: null, kind: "deleted", add: 0, del: 3, note: null, hunks: [] },
        ],
      };
    case "folder_trust":
      // The worst case opens on an untrusted folder, so the read-only banner shows.
      return mode === "worst" && a.cwd === sessions[0]?.cwd ? { trusted: false, by: null } : { trusted: true, by: "C:/Users/sam/projects" };
    case "trust_folder": return a.cwd;
    case "untrust_folder": return [a.cwd];

    // ---------- accounts ----------
    case "list_accounts": return clone(f.accounts);
    case "codex_status": return clone(f.codex);
    case "codex_login": return "done";
    case "add_account": return { id: "new", name: a.name || "account", config_dir: null, plan: a.plan, enabled: true, token_budget_5h: a.tokenBudget5h, token_budget_week: 0 };
    case "spend_today": return { spent: 43.44, cap: 1000 };
    case "codex_add_account": return clone(f.config);

    // ---------- mcp and skills ----------
    case "parse_mcp": {
      const line = String(a.input ?? "").trim();
      if (!line) return [];
      const [command, ...args] = line.split(/\s+/);
      const http = /^https?:/.test(command);
      return [{ name: http ? "remote" : (args[args.length - 1] ?? command).split("/").pop()!, transport: http ? "http" : "stdio", command: http ? "" : command, args: http ? [] : args, env: {}, url: http ? command : "", headers: {}, enabled: true, scope: "user" } satisfies McpServer];
    }
    case "add_mcp": f.config.mcp_servers.push(...clone(a.servers as McpServer[])); return null;
    case "remove_mcp": f.config.mcp_servers = f.config.mcp_servers.filter((s) => s.name !== a.name); return null;
    case "toggle_mcp": { const s = f.config.mcp_servers.find((x) => x.name === a.name); if (s) s.enabled = !s.enabled; return null; }
    case "test_mcp":
      return mode === "worst"
        ? { ok: false, tools: [], error: "spawn npx ENOENT: the command 'npx' was not found on PATH (C:/Windows/system32;C:/Windows;C:/Program Files/Git/cmd;C:/Users/Łukasz Żółkiewski-Brzęczyszczykiewicz/AppData/Local/Microsoft/WindowsApps)" }
        : { ok: true, tools: mode === "one" ? ["search"] : ["search", "create_issue", "list_prs"], error: null };
    case "import_claude_mcp": return [];
    case "list_skills": return clone(f.skills);
    case "toggle_skill": { const s = f.skills.find((x) => x.name === a.name); if (s) s.enabled = !s.enabled; return null; }
    case "skills_dir": return "C:/Users/sam/.routee/skills";

    // ---------- themes ----------
    case "list_themes": return clone(f.themes);
    case "set_theme": f.config.theme = a.name; return null;
    case "save_theme": f.themes.push(clone(a.theme)); return `C:/Users/sam/.routee/themes/${a.theme.name}.toml`;
    case "open_path": return null;
    case "config_warning": return new URLSearchParams(location.search).has("badconfig") ? "routee couldn't read its settings and started with the defaults. Your file was kept as C:\\x\\config.toml.unreadable-1" : null;

    // ---------- phone ----------
    case "phone_status": return clone(f.phone);
    case "phone_interfaces": return clone(f.ifaces);
    case "phone_save": f.config.phone = clone(a.settings); f.phone.enabled = a.settings.enabled; return null;
    case "phone_pair": f.phone.pairing_open = true; return pairing(f);
    case "phone_cancel_pair": f.phone.pairing_open = false; return null;
    case "phone_revoke": f.phone.devices = f.phone.devices.filter((d) => d.id !== a.id); return true;

    // ---------- design ----------
    case "design_load": return clone(design) as DesignState;
    case "design_stamp": return design.stamp;
    case "design_render": return artboardHtml(board(a.id)?.name || a.id);
    case "design_place": { const b = board(a.id); if (b) Object.assign(b, { x: a.x, y: a.y }, a.w ? { w: a.w, h: a.h } : {}); touch(); return null; }
    case "design_rename": { const b = board(a.id); if (b) b.name = String(a.name).trim(); touch(); return null; }
    case "design_blank": {
      const id = String(a.name).toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "").slice(0, 40) || "board";
      design.canvas.artboards.push({ id, name: a.name, x: 0, y: 1000, w: a.w, h: a.h, note: "" });
      touch();
      return id;
    }
    case "design_duplicate": { const b = board(a.id); if (!b) return a.id; const id = `${b.id}-2`; design.canvas.artboards.push({ ...b, id, x: b.x + b.w + 100 }); touch(); return id; }
    case "design_delete": design.canvas.artboards = design.canvas.artboards.filter((b) => b.id !== a.id); touch(); return null;
    case "design_comment": { const id = `c${design.canvas.comments.length + 1}`; design.canvas.comments.push({ id, artboard: a.artboard, x: a.x, y: a.y, text: a.text, author: "you", resolved: false, reply: "", created: Date.now() / 1000 }); touch(); return id; }
    case "design_resolve": { const c = design.canvas.comments.find((x) => x.id === a.id); if (c) c.resolved = a.resolved; touch(); return null; }
    case "design_get_tokens": return ":root {\n  --radius: 8px;\n  --accent: #e5a54b;\n}\n";
    case "design_set_tokens": return null;
    case "design_brief": return `[routee design]\nRequest:\n${a.request}\n\nWhen done, reply in one line.`;

    // ---------- plugins ----------
    case "plugin:window|is_maximized": return false;
    case "plugin:window|minimize":
    case "plugin:window|toggle_maximize":
    case "plugin:window|close": return null;
    case "plugin:clipboard-manager|read_text": return clipboard;
    case "plugin:clipboard-manager|write_text": clipboard = a.text; return null;
    case "plugin:dialog|message": {
      // The plugin sends custom labels as { OkCancelCustom: [ok, cancel] } and wants one back.
      const [ok, cancel] = a.buttons?.OkCancelCustom ?? ["Yes", "No"];
      return window.confirm(`${a.title ? a.title + "\n\n" : ""}${a.message}`) ? ok : cancel;
    }
    case "plugin:dialog|open": return "C:/Users/sam/projects/new-project";
  }
  console.warn(`[dev mock] no fixture for ${cmd}`, a);
  return null;
}

function preview(f: Fixture, mode: Mode): Decision {
  for (const s of f.sessions) for (const e of s.entries) if (e.kind === "route") return clone(e.decision);
  return {
    level: "mid", effort: "medium", model: "sonnet", alias: "sonnet", provider: "claude", free: false,
    axes: { scope: 0.3, reasoning: 0.4, ambiguity: mode === "empty" ? 0 : 0.2, risk: 0.1, context: 0.3, verify: 0.2 },
    why: "a small change in one file", source: "default", elapsed_ms: 0, judge_error: null, questions: [], fallbacks: [],
  };
}

function pairing(f: Fixture): PhonePairing {
  const width = 33;
  const qr = Array.from({ length: width * width }, (_, i) => ((i * 2654435761) >>> 0) % 7 < 3);
  return {
    qr, width,
    addrs: f.phone.listening.map((l) => l.replace(/:\d+$/, "")),
    port: f.config.phone.port,
    relay: f.config.phone.relay_url || null,
    fingerprint: f.phone.fingerprint ?? "0000000000000000",
    expires: Date.now() / 1000 + 300,
  };
}

function artboardHtml(name: string) {
  const esc = name.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);
  return `<!doctype html><html><body style="margin:0;font:16px system-ui;padding:32px;background:#fff;color:#111"><h1 style="margin:0 0 16px">${esc}</h1><p>Profile · API keys · Danger zone</p><button style="background:#c62828;color:#fff;border:0;padding:10px 16px;border-radius:8px">Delete workspace</button></body></html>`;
}

// ---------- the switch ----------

function toggle(mode: Mode, f: Fixture) {
  if (document.getElementById("dev-data-toggle")) return;
  const bar = document.createElement("div");
  bar.id = "dev-data-toggle";
  bar.setAttribute("role", "toolbar");
  bar.setAttribute("aria-label", "Dev data");
  Object.assign(bar.style, {
    position: "fixed", left: "50%", bottom: "40px", transform: "translateX(-50%)", zIndex: "2147483647",
    display: "flex", gap: "2px", padding: "3px", background: "#e4e4e7", borderRadius: "999px",
    font: "12px/1 -apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif", boxShadow: "0 1px 3px rgba(0,0,0,.25)",
  } satisfies Partial<CSSStyleDeclaration>);
  const btn = (label: string, active: boolean, onclick: () => void) => {
    const b = document.createElement("button");
    b.textContent = label;
    b.setAttribute("aria-pressed", String(active));
    Object.assign(b.style, {
      border: "0", borderRadius: "999px", padding: "6px 11px", cursor: "pointer", font: "inherit",
      background: active ? "#fff" : "transparent", color: active ? "#111" : "#52525b",
      boxShadow: active ? "0 1px 2px rgba(0,0,0,.2)" : "none",
    } satisfies Partial<CSSStyleDeclaration>);
    b.addEventListener("click", onclick);
    return b;
  };
  for (const m of MODES) {
    bar.appendChild(btn(m.label, m.id === mode, () => {
      if (m.id === mode) return;
      const url = new URL(location.href);
      url.searchParams.set("data", m.id);
      // The data enters at boot, so a switch reloads.
      location.href = url.toString();
    }));
  }
  const sep = document.createElement("span");
  Object.assign(sep.style, { width: "1px", margin: "4px 3px", background: "#a1a1aa" });
  bar.appendChild(sep);
  bar.appendChild(btn("approval", false, () => approvals(f, mode)));
  bar.appendChild(btn("3 toasts", false, () => toasts(mode)));
  document.body.appendChild(bar);
}

/** Two approval requests at once: the modal shows the first and "1 more waiting". */
function approvals(f: Fixture, mode: Mode) {
  const sid = f.sessions[0]?.id ?? "none";
  const worst = mode === "worst";
  const first = worst
    ? { command: `Remove-Item -Recurse -Force "C:/Users/Łukasz Żółkiewski-Brzęczyszczykiewicz/Documents/projekty/northwind-industries-holdings-monorepo/packages/checkout-service-v2/target/debug/incremental/checkout_service_v2-1q2w3e4r5t6y7u8i9o0p/s-h9f8e7d6c5b4a-1284abcd-working"`, reason: "The incremental build cache is corrupted after the toolchain update; removing it forces a clean build of checkout-service-v2 so the flaky test can be re-run from a known state.", grant_root: "C:/Users/Łukasz Żółkiewski-Brzęczyszczykiewicz/Documents/projekty/northwind-industries-holdings-monorepo" }
    : { command: "cargo test --test checkout" };
  emit(EVENT, { type: "permission", request_id: `r${Date.now()}`, session_id: sid, tool_name: worst ? "mcp__github-enterprise-northwind-industries-holdings__merge_pull_request" : "Bash", input: first });
  emit(EVENT, { type: "permission", request_id: `r${Date.now()}b`, session_id: sid, tool_name: "Edit", input: { file_path: "tests/checkout.rs", old_string: "sleep(200)", new_string: "mock.ready().await" } });
}

/** Three toasts in the same second, as a re-rank and two saves can produce. */
function toasts(mode: Mode) {
  const long = mode === "worst";
  const summaries = long
    ? ["added zen/kimi-k2.5-free, zen/deepseek-v3.2-exp-reasoner-free · turned off zen/qwen3-coder-480b-a35b-instruct-free-preview · 1 ranked by metadata, 0 changed", "1 ranked by the judge, 1 changed", "nothing to rank"]
    : ["4 ranked by the judge, 1 changed", "nothing to rank", "2 ranked by the judge, 0 changed"];
  for (const summary of summaries) emit(EVENT, { type: "config", summary });
}

