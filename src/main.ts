// routee app shell: title bar with tabs, the active view, a status bar, the command palette
// and approval prompts.
import { api, onEvent as subscribe, type UiEvent } from "./api";
import { clear, h, kfmt, toast } from "./dom";
import { button, icon, meter, type IconName } from "./ui";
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
const TABS: { id: ViewId; label: string; key: string; icon: IconName }[] = [
  { id: "session", label: "Sessions", key: "1", icon: "session" },
  { id: "accounts", label: "Accounts", key: "2", icon: "accounts" },
  { id: "router", label: "Router", key: "3", icon: "router" },
  { id: "extensions", label: "MCP & Skills", key: "4", icon: "extensions" },
  { id: "design", label: "Design", key: "5", icon: "design" },
  { id: "themes", label: "Themes", key: "6", icon: "themes" },
  { id: "phone", label: "Phone", key: "7", icon: "phone" },
];

let active: ViewId = "session";
const app = document.getElementById("app")!;
const navList = h("nav", { class: "nav-list", "aria-label": "Views" });
const navFoot = h("div", { class: "nav-foot" });
const nav = h("aside", { class: "nav" });
const mainEl = h("main");
const lastPrompt = new Map<string, string>();
/** The open dialog (approval or palette); global shortcuts wait while one is open. */
let modal: HTMLDialogElement | null = null;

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
  clear(navList);
  for (const t of TABS) {
    navList.appendChild(h("button", {
      class: "nav-item", "data-view": t.id, "aria-current": active === t.id ? "page" : undefined,
      onclick: () => show(t.id), title: `${t.label} · Ctrl+${t.key}`,
    }, icon(t.icon, 18), h("span", { class: "nav-label" }, t.label)));
  }
}

const RAIL_KEY = "routee.nav";
function setRail(on: boolean) {
  nav.classList.toggle("rail", on);
  localStorage.setItem(RAIL_KEY, on ? "rail" : "full");
}

/** The quiet facts at the foot of the sidebar: account usage, then router, MCP and opencode. */
function renderChrome() {
  // Thinking already in a transcript is hidden, not removed, so turning it back on shows it again.
  document.body.classList.toggle("hide-thinking", !store.config.show_thinking);
  clear(navFoot);
  const a = store.activeAccount;
  if (a) {
    const limited = !!a.limited_until;
    const pct = limited ? 100 : a.pct ?? 0;
    navFoot.append(h("div", { class: "nav-acct", title: `${a.account.name} · ${a.account.plan}` },
      h("div", { class: "nav-acct-top" }, h("span", { class: "ellipsis" }, a.account.name), h("span", { class: "dim" }, a.account.plan)),
      meter(pct, { dots: true, tone: limited ? "err" : pct >= 85 ? "warn" : undefined, label: "Usage" }),
      h("div", { class: "dim t-small" }, limited ? "Limited" : a.pct !== null ? `${a.pct}% of 5h window` : `${kfmt(a.window_tokens)} tokens`)));
  }
  const cfg = store.config;
  const facts: [string, string, string][] = [
    ["Router", cfg.router.enabled ? (cfg.router.judge_enabled ? "Judge" : "No judge") : "Off", cfg.router.enabled ? "" : "dim"],
    ["MCP", String(cfg.mcp_servers.filter((x) => x.enabled).length), ""],
    ["opencode", store.tools?.opencode_path ? "Ready" : "Missing", store.tools?.opencode_path ? "" : "dim"],
  ];
  if (cfg.optimize.enabled) facts.push(["Token saver", "On", "warn"]);
  navFoot.append(h("dl", { class: "nav-facts" }, ...facts.map(([k, v, c]) => [h("dt", null, k), h("dd", { class: c }, v)])));
}

// ---------- approvals ----------

interface Pending { request_id: string; session_id: string; tool_name: string; input: any }
const queue: Pending[] = [];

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

let moreEl: HTMLElement | null = null;

function updateMore() {
  if (!moreEl) return;
  const n = queue.length - 1;
  moreEl.textContent = n > 0 ? `${n} more waiting` : "";
}

function openModal(d: HTMLDialogElement) {
  modal = d;
  document.body.appendChild(d);
  d.showModal();
}

function closeModal() {
  if (!modal) return;
  const d = modal;
  modal = null;
  moreEl = null;
  d.close();
  d.remove();
  // An approval that arrived while another dialog (the palette) was open shows now.
  if (queue.length) showPermission();
}

function showPermission() {
  if (modal || !queue.length) return;
  const p = queue[0];
  const answer = (allow: boolean, always = false) => {
    api.respondPermission(p.request_id, allow, always, allow ? undefined : "The user denied this action in routee.");
    closePermission(p.request_id);
  };
  const kbd = (k: string) => h("kbd", { class: "kbd" }, k);
  const allowBtn = button(["Allow", kbd("Y")], { kind: "primary", onclick: () => answer(true) });
  moreEl = h("span", { class: "dim t-small" });
  const d = h("dialog", { class: "approve", "aria-label": `Approve ${p.tool_name}` },
    h("div", { class: "dlg-head" },
      h("div", { class: "label", style: { margin: "0" } }, "Approval needed"),
      h("h2", { class: "t-head ellipsis", title: p.tool_name }, p.tool_name)),
    h("pre", { class: "dlg-code mono wrap-any" }, describeInput(p.tool_name, p.input)),
    h("div", { class: "dlg-actions" },
      button(["Deny and stop", kbd("Esc")], { kind: "plain", title: "Deny and stop the whole turn", onclick: () => { answer(false); api.stopTurn(p.session_id); } }),
      moreEl,
      h("span", { class: "spacer" }),
      button(["Deny", kbd("N")], { onclick: () => answer(false) }),
      button(["Always allow", kbd("A")], { title: `Always allow ${p.tool_name}`, onclick: () => answer(true, true) }),
      allowBtn)) as HTMLDialogElement;
  d.addEventListener("cancel", (e) => e.preventDefault());
  d.addEventListener("keydown", (e) => {
    e.stopPropagation();
    // Ctrl+A selects the command text; a held key must not run on into the next approval.
    if (e.ctrlKey || e.metaKey || e.altKey || e.repeat) return;
    const pick = e.key === "y" ? [true, false] : e.key === "a" ? [true, true] : e.key === "n" || e.key === "Escape" ? [false, false] : null;
    if (!pick) return;
    // Answering refocuses the prompt; without this the key would be typed into it.
    e.preventDefault();
    answer(pick[0], pick[1]);
    // Esc means stop, as everywhere else: deny this, and end the turn rather than let it carry on.
    if (e.key === "Escape") api.stopTurn(p.session_id);
  });
  openModal(d);
  updateMore();
  allowBtn.focus();
}

function closePermission(id: string) {
  const i = queue.findIndex((q) => q.request_id === id);
  if (i >= 0) queue.splice(i, 1);
  if (modal?.classList.contains("approve")) closeModal();
  showPermission();
  if (!modal && active === "session") session.focus();
}

// ---------- command palette ----------

/** True while any dialog is open: the shell's own, or one a view opened (design, themes). */
const dialogOpen = () => !!modal || !!document.querySelector("dialog[open]");

function openPalette() {
  if (dialogOpen()) return;
  type Cmd = { label: string; hint: string; group: string; run: () => void };
  const cmds: Cmd[] = [
    ...TABS.map((t) => ({ group: "Go to", label: t.label, hint: `Ctrl ${t.key}`, run: () => show(t.id) })),
    { group: "Actions", label: "New session", hint: "Ctrl N", run: () => { show("session"); session.newSession(); } },
    { group: "Actions", label: "New window", hint: "Ctrl Shift N", run: () => api.newWindow().catch((e) => toast(String(e), "err")) },
    { group: "Actions", label: "Stop current turn", hint: "Esc", run: () => session.stop() },
    ...MODES.map((m) => ({ group: "Mode", label: `Mode: ${m.label}`, hint: "Shift Tab", run: () => store.setMode(m.id) })),
    ...store.themes.map((t) => ({ group: "Theme", label: `Theme: ${t.name}`, hint: "", run: async () => { applyTheme(t); await api.setTheme(t.name); store.config.theme = t.name; renderChrome(); } })),
    { group: "Settings", label: "Toggle router", hint: "", run: () => store.saveConfig((c) => (c.router.enabled = !c.router.enabled)) },
    { group: "Settings", label: "Toggle token saver", hint: "", run: () => store.saveConfig((c) => (c.optimize.enabled = !c.optimize.enabled)) },
    { group: "Settings", label: "Toggle thinking", hint: "", run: () => store.saveConfig((c) => (c.show_thinking = !c.show_thinking)) },
  ];
  // Sessions arrive a moment later; they let you switch session from anywhere (and in a narrow window).
  api.listSessions().then((list) => {
    for (const x of list.slice(0, 200)) cmds.push({ group: "Sessions", label: x.title || "Untitled", hint: "", run: () => { show("session"); session.open(x.id); } });
    if (modal === d) render();
  }).catch(() => {});
  let sel = 0;
  const input = h("input", { class: "pal-input", placeholder: "Search commands and sessions", "aria-label": "Command" });
  const list = h("div", { class: "pal-list", role: "listbox" });
  const filtered = () => {
    const q = input.value.toLowerCase().trim();
    return cmds.filter((c) => !q || c.label.toLowerCase().includes(q) || c.group.toLowerCase().startsWith(q));
  };
  const render = () => {
    clear(list);
    const f = filtered();
    sel = Math.min(sel, Math.max(0, f.length - 1));
    let last = "";
    f.forEach((c, i) => {
      if (c.group !== last) { list.appendChild(h("div", { class: "pal-group" }, c.group)); last = c.group; }
      list.appendChild(h("button", {
        class: "pal-item", role: "option", "aria-selected": i === sel ? "true" : "false",
        onclick: () => { closeModal(); c.run(); },
      }, h("span", { class: "ellipsis", dir: c.group === "Sessions" ? "auto" : undefined }, c.label), h("span", { class: "spacer" }), c.hint ? h("kbd", { class: "kbd" }, c.hint) : null));
    });
    if (!f.length) list.appendChild(h("div", { class: "pal-none" }, "No matches"));
    list.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  };
  input.addEventListener("input", () => { sel = 0; render(); });
  input.addEventListener("keydown", (e) => {
    const f = filtered();
    if (e.key === "ArrowDown") { sel = Math.min(f.length - 1, sel + 1); render(); e.preventDefault(); }
    else if (e.key === "ArrowUp") { sel = Math.max(0, sel - 1); render(); e.preventDefault(); }
    else if (e.key === "Enter" && f[sel]) { closeModal(); f[sel].run(); }
    else if (e.key === "Escape") { e.preventDefault(); closeModal(); }
    e.stopPropagation();
  });
  const d = h("dialog", { class: "palette", "aria-label": "Command palette" }, input, list) as HTMLDialogElement;
  d.addEventListener("cancel", (e) => { e.preventDefault(); closeModal(); });
  d.addEventListener("click", (e) => { if (e.target === d) closeModal(); });
  openModal(d);
  render();
  input.focus();
}

// ---------- events ----------

function onEvent(e: UiEvent) {
  switch (e.type) {
    case "permission":
      queue.push(e);
      showPermission();
      updateMore();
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
  if (dialogOpen()) return;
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
  // Dev only: ?view=<id>&theme=<name> open a view in a theme, for screenshots.
  const devParams = import.meta.env.DEV ? new URLSearchParams(location.search) : null;
  const devTheme = devParams?.get("theme");
  applyTheme(store.themes.find((t) => t.name === (devTheme || store.config.theme)) ?? store.themes[0]);
  nav.append(
    h("div", { class: "nav-top" },
      h("span", { class: "brand display" }, "routee"),
      h("span", { class: "spacer" }),
      button("", { kind: "plain", icon: "sidebar", title: "Collapse sidebar", onclick: () => setRail(!nav.classList.contains("rail")) })),
    navList, h("div", { class: "spacer" }), navFoot);
  setRail(localStorage.getItem(RAIL_KEY) === "rail");
  app.append(nav, mainEl);
  store.on(renderChrome);
  await api.listSessions().catch(() => []);
  renderChrome();
  const devView = devParams?.get("view") as ViewId | null;
  show(devView && TABS.some((t) => t.id === devView) ? devView : "session");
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
