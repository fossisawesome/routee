// routee app shell: title bar with tabs, the active view, a status bar, the command palette
// and approval prompts.
import { api, onEvent as subscribe, type UiEvent } from "./api";
import { bar, box, clear, h, kfmt, span, toast } from "./dom";
import { MODES, store } from "./state";
import { applyTheme } from "./theme";
import { AccountsView } from "./views/accounts";
import { DesignView } from "./views/design";
import { ExtensionsView } from "./views/extensions";
import { PhoneView } from "./views/phone";
import { logRoute, RouterView } from "./views/router";
import { SessionView } from "./views/session";
import { ThemesView } from "./views/themes";

type ViewId = "session" | "accounts" | "router" | "extensions" | "design" | "themes" | "phone";
const TABS: { id: ViewId; label: string; key: string }[] = [
  { id: "session", label: "session", key: "1" },
  { id: "accounts", label: "accounts", key: "2" },
  { id: "router", label: "router", key: "3" },
  { id: "extensions", label: "mcp & skills", key: "4" },
  { id: "design", label: "design", key: "5" },
  { id: "themes", label: "themes", key: "6" },
  { id: "phone", label: "phone", key: "7" },
];

let active: ViewId = "session";
const app = document.getElementById("app")!;
const titleRight = span("row");
const tabBar = h("nav", { class: "tabs", "aria-label": "views" });
const mainEl = h("main");
const status = h("footer", { class: "statusbar" });
const lastPrompt = new Map<string, string>();

const session = new SessionView((v) => show(v as ViewId));
const views = {
  session,
  accounts: new AccountsView(),
  router: new RouterView(),
  extensions: new ExtensionsView(),
  design: new DesignView(session),
  themes: new ThemesView(),
  phone: new PhoneView(),
};

function show(id: ViewId) {
  active = id;
  clear(mainEl);
  mainEl.appendChild(views[id].el);
  views[id].show();
  renderTabs();
  if (id === "session") session.focus();
}

function renderTabs() {
  clear(tabBar);
  for (const t of TABS) {
    tabBar.appendChild(h("button", {
      class: "tab", "data-view": t.id, "aria-current": active === t.id ? "page" : undefined,
      onclick: () => show(t.id), title: `Ctrl+${t.key}`,
    }, h("kbd", null, t.key), t.label));
  }
}

function renderChrome() {
  // Thinking already in a transcript is hidden, not removed, so turning it back on shows it again.
  document.body.classList.toggle("hide-thinking", !store.config.show_thinking);
  clear(titleRight);
  const a = store.activeAccount;
  if (a) {
    const limited = !!a.limited_until;
    titleRight.append(span("dim", "acct"), span("", `${a.account.name} · ${a.account.plan}`),
      span(limited ? "err" : "ok", bar(limited ? 100 : a.pct ?? 0)),
      span("dim", limited ? "limited" : a.pct !== null ? `${a.pct}% of 5h` : `${kfmt(a.window_tokens)} tokens`));
  }
  clear(status);
  const m = MODES.find((x) => x.id === store.mode)!;
  const cfg = store.config;
  const s = session.current;
  status.append(
    h("span", null, "mode ", h("span", { style: { color: m.colour } }, m.label)),
    s ? h("span", null, "ctx ", span("", kfmt(s.context_tokens ?? 0))) : "",
    h("span", null, "router ", span(cfg.router.enabled ? "acc2" : "dim", cfg.router.enabled ? (cfg.router.judge_enabled ? "judge" : "heuristics") : "off")),
    h("span", null, "mcp ", span("", String(cfg.mcp_servers.filter((x) => x.enabled).length))),
    h("span", null, "opencode ", span(store.tools?.opencode_path ? "ok" : "dim", store.tools?.opencode_path ? "ready" : "missing")),
    cfg.optimize.enabled ? span("warn", "token saver") : "",
    span("spacer"),
    h("span", null, "theme ", span("", cfg.theme)),
  );
}

// ---------- approvals ----------

interface Pending { request_id: string; session_id: string; tool_name: string; input: any }
const queue: Pending[] = [];
let overlay: HTMLElement | null = null;

function describeInput(tool: string, input: any): string {
  if (!input) return "";
  // Codex says why it asks, and may ask to write outside the project (grant_root).
  const why = [input.reason ? `why: ${input.reason}` : "", input.grant_root ? `wants write access to: ${input.grant_root}` : ""].filter(Boolean).join("\n");
  const withWhy = (s: string) => (why ? `${why}\n\n${s}` : s);
  if (tool === "Bash") return withWhy(input.command ?? "");
  if (input.file_path !== undefined) {
    const parts = [input.file_path || "(files not named)"];
    if (input.old_string !== undefined) parts.push(`\n- ${String(input.old_string).split("\n").join("\n- ")}\n+ ${String(input.new_string).split("\n").join("\n+ ")}`);
    else if (input.content !== undefined) parts.push(`\n${String(input.content).slice(0, 2000)}`);
    else if (input.diff) parts.push(`\n${String(input.diff).slice(0, 4000)}`);
    return withWhy(parts.join(""));
  }
  return JSON.stringify(input, null, 2).slice(0, 3000);
}

function showPermission() {
  if (overlay || !queue.length) return;
  const p = queue[0];
  const answer = (allow: boolean, always = false) => {
    api.respondPermission(p.request_id, allow, always, allow ? undefined : "The user denied this action in routee.");
    closePermission(p.request_id);
  };
  const allowBtn = h("button", { class: "btn solid", onclick: () => answer(true) }, "allow  y");
  overlay = h("div", { class: "overlay", role: "dialog", "aria-modal": "true", "aria-label": "Approve tool call" },
    box(`approve · ${p.tool_name}`, { class: "modal" },
      h("pre", { class: "mono-pre tool-body", style: { maxHeight: "50vh" } }, describeInput(p.tool_name, p.input)),
      h("div", { class: "row", style: { marginTop: "10px" } },
        allowBtn,
        h("button", { class: "btn primary", onclick: () => answer(true, true) }, `always allow ${p.tool_name}  a`),
        h("button", { class: "btn danger", onclick: () => answer(false) }, "deny  n"),
        h("button", { class: "btn", title: "Deny and stop the whole turn", onclick: () => { answer(false); api.stopTurn(p.session_id); } }, "deny & stop  esc"),
        span("spacer"), queue.length > 1 ? span("dim", `${queue.length - 1} more waiting`) : null)));
  overlay.addEventListener("keydown", (e) => {
    e.stopPropagation();
    const pick = e.key === "y" ? [true, false] : e.key === "a" ? [true, true] : e.key === "n" || e.key === "Escape" ? [false, false] : null;
    if (!pick) return;
    // Answering refocuses the prompt; without this the key would be typed into it.
    e.preventDefault();
    answer(pick[0], pick[1]);
    // Esc means stop, as everywhere else: deny this, and end the turn rather than let it carry on.
    if (e.key === "Escape") api.stopTurn(p.session_id);
  });
  document.body.appendChild(overlay);
  allowBtn.focus();
}

function closePermission(id: string) {
  const i = queue.findIndex((q) => q.request_id === id);
  if (i >= 0) queue.splice(i, 1);
  if (overlay) {
    overlay.remove();
    overlay = null;
  }
  showPermission();
  if (!overlay && active === "session") session.focus();
}

// ---------- command palette ----------

function openPalette() {
  if (overlay) return;
  const cmds: { label: string; hint: string; run: () => void }[] = [
    ...TABS.map((t) => ({ label: `go to ${t.label}`, hint: `^${t.key}`, run: () => show(t.id) })),
    { label: "new session", hint: "^n", run: () => { show("session"); session.newSession(); } },
    { label: "new window", hint: "^⇧n", run: () => api.newWindow().catch((e) => toast(String(e), "err")) },
    ...MODES.map((m) => ({ label: `mode: ${m.label}`, hint: "⇧tab", run: () => store.setMode(m.id) })),
    ...store.themes.map((t) => ({ label: `theme: ${t.name}`, hint: "", run: async () => { applyTheme(t); await api.setTheme(t.name); store.config.theme = t.name; renderChrome(); } })),
    { label: "toggle router", hint: "", run: () => store.saveConfig((c) => (c.router.enabled = !c.router.enabled)) },
    { label: "toggle token saver", hint: "", run: () => store.saveConfig((c) => (c.optimize.enabled = !c.optimize.enabled)) },
    { label: "toggle thinking", hint: "", run: () => store.saveConfig((c) => (c.show_thinking = !c.show_thinking)) },
    { label: "stop current turn", hint: "esc", run: () => session.stop() },
  ];
  let sel = 0;
  const input = h("input", { class: "field", placeholder: "type a command", "aria-label": "Command" });
  const list = h("div", { class: "palette-list", role: "listbox" });
  const filtered = () => cmds.filter((c) => c.label.includes(input.value.toLowerCase().trim()));
  const render = () => {
    clear(list);
    filtered().forEach((c, i) => list.appendChild(h("button", {
      class: "palette-item", role: "option", "aria-selected": i === sel ? "true" : "false",
      onclick: () => { close(); c.run(); },
    }, span("", c.label), span("spacer"), span("dim", c.hint))));
  };
  const close = () => { overlay?.remove(); overlay = null; };
  input.addEventListener("input", () => { sel = 0; render(); });
  input.addEventListener("keydown", (e) => {
    const f = filtered();
    if (e.key === "ArrowDown") { sel = Math.min(f.length - 1, sel + 1); render(); e.preventDefault(); }
    else if (e.key === "ArrowUp") { sel = Math.max(0, sel - 1); render(); e.preventDefault(); }
    else if (e.key === "Enter" && f[sel]) { close(); f[sel].run(); }
    else if (e.key === "Escape") close();
    e.stopPropagation();
  });
  overlay = h("div", { class: "overlay", role: "dialog", "aria-modal": "true", "aria-label": "Command palette", onclick: (e: Event) => e.target === overlay && close() },
    box("palette", { class: "modal" }, input, list));
  document.body.appendChild(overlay);
  render();
  input.focus();
}

// ---------- events ----------

function onEvent(e: UiEvent) {
  switch (e.type) {
    case "permission":
      queue.push(e);
      showPermission();
      session.refreshSoon();
      return;
    case "permission_resolved":
      if (queue.some((q) => q.request_id === e.request_id)) closePermission(e.request_id);
      session.refreshSoon();
      return;
    case "accounts":
      store.refreshAccounts();
      return;
    case "themes":
      store.refreshThemes().then(() => applyTheme(store.themes.find((t) => t.name === store.config.theme)));
      return;
    case "design":
      views.design.onEvent(e.cwd);
      return;
    case "phone":
      views.phone.onEvent();
      return;
    case "phone_line":
      views.phone.onLine(e);
      return;
    case "config":
      api.getConfig().then((c) => {
        store.config = c;
        store.notify();
        // Only engine changes (a re-rank) re-render: a save from the router tab itself would
        // otherwise rebuild the form under the cursor.
        if (active === "router" && e.summary) views.router.render();
        if (e.summary) toast(`catalog · ${e.summary}`, "ok");
      });
      return;
  }
  if (e.type === "entry" && e.entry.kind === "user") lastPrompt.set(e.session_id, e.entry.text);
  if (e.type === "entry" && e.entry.kind === "route") logRoute(e.entry.decision, lastPrompt.get(e.session_id) ?? "");
  session.onEvent(e);
  if (e.type === "busy" && e.session_id === session.current?.id) views.design.setBusy(e.busy);
  if (e.type === "busy" && !e.busy) views.design.onEvent();
  if (e.type === "busy") renderChrome();
}

document.addEventListener("keydown", (e) => {
  if (overlay) return;
  const mod = e.ctrlKey || e.metaKey;
  if (mod && e.key.toLowerCase() === "k") { e.preventDefault(); openPalette(); return; }
  if (mod && e.shiftKey && e.key.toLowerCase() === "n") { e.preventDefault(); api.newWindow().catch((er) => toast(String(er), "err")); return; }
  if (mod && e.key.toLowerCase() === "n") { e.preventDefault(); show("session"); session.newSession(); return; }
  const tab = TABS.find((t) => t.key === e.key);
  if (mod && tab) { e.preventDefault(); show(tab.id); return; }
  if (e.key === "Escape") {
    if (active !== "session") show("session");
    else session.stop();
  }
  if (e.key === "Tab" && e.shiftKey && active === "session") { e.preventDefault(); store.cycleMode(); }
});

async function boot() {
  // `npm run dev` in a plain browser: fixture data and a worst-case switch (src/dev/mock.ts).
  // Never in a production build, never in the app window.
  if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window)) (await import("./dev/mock")).install();
  try {
    await store.init();
  } catch (e) {
    app.textContent = `routee failed to start: ${e}`;
    return;
  }
  applyTheme(store.themes.find((t) => t.name === store.config.theme) ?? store.themes[0]);
  app.append(
    h("header", { class: "titlebar" }, span("brand", "routee"), tabBar, span("spacer"), titleRight),
    mainEl,
    status,
  );
  store.on(renderChrome);
  await api.listSessions().catch(() => []);
  renderChrome();
  show("session");
  await subscribe(onEvent);
  // Prompts handed back from a queue while this window was in the background come back on focus.
  window.addEventListener("focus", () => {
    if (active === "session") session.takeReturned();
  });
  // Files dropped on the window attach to the next prompt of the view that's showing.
  // (Not in the browser dev mock, which has no real window.)
  if ((window as any).__TAURI_INTERNALS__?.metadata?.currentWindow) {
    const { getCurrentWebview } = await import("@tauri-apps/api/webview");
    await getCurrentWebview().onDragDropEvent((ev) => {
      if (ev.payload.type !== "drop" || !ev.payload.paths.length) return;
      if (active === "session") session.attach(ev.payload.paths);
    }).catch((e) => console.warn("routee: no drag and drop:", e));
  }
}

boot().catch((e) => toast(String(e), "err"));
