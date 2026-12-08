// routee app shell: the sidebar, the active view (chat, design or settings), the command
// palette and approval prompts.
import { api, onEvent as subscribe, type UiEvent } from "./api";
import { clear, h, toast } from "./dom";
import type { SettingsPage } from "./projects";
import { button } from "./ui";
import { MODES, store } from "./state.svelte";
import { applyTheme } from "./theme";
import { DesignView } from "./views/design";
import Themes from "./views/Themes.svelte";
import Tools from "./views/Tools.svelte";
import { phoneEvent, phoneLine } from "./phone-events.svelte";
import Phone from "./views/Phone.svelte";
import { logRoute } from "./routes";
import Accounts from "./views/Accounts.svelte";
import Models from "./views/Models.svelte";
import { SessionView } from "./views/session";
import { sveltePage } from "./svelte-page";
import Advanced from "./views/Advanced.svelte";
import General from "./views/General.svelte";
import { SETTINGS_PAGES, SettingsView } from "./views/settings";
import { Sidebar } from "./views/sidebar";

type ViewId = "chat" | "design" | "settings";

let active: ViewId = "chat";
const app = document.getElementById("app")!;
const mainEl = h("main");
const lastPrompt = new Map<string, string>();
/** The open dialog (approval or palette); global shortcuts wait while one is open. */
let modal: HTMLDialogElement | null = null;

const session = new SessionView(
  (to) => (to === "design" ? show("design") : showSettings(to)),
  (list, current) => sidebar.render(list, current),
);
const models = sveltePage(Models);
const phone = sveltePage(Phone);
const design = new DesignView(session, () => show("chat"));
const settings = new SettingsView({
  general: sveltePage(General),
  appearance: sveltePage(Themes),
  accounts: sveltePage(Accounts),
  models,
  tools: sveltePage(Tools),
  phone,
  advanced: sveltePage(Advanced),
});
const sidebar = new Sidebar({
  open: (id) => { show("chat"); session.open(id); },
  newChat: (cwd) => newChat(cwd),
  design: () => show("design"),
  settings: (page) => showSettings(page),
  hide: () => setHidden(true),
});

function show(id: ViewId, page?: SettingsPage) {
  // A field being typed in saves on blur; taking its view away must not lose it.
  if (mainEl.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
  active = id;
  sidebar.setOpen(false);
  sidebar.setActive(id);
  clear(mainEl);
  if (id === "settings") {
    mainEl.appendChild(settings.el);
    settings.show(page);
  } else if (id === "design") {
    mainEl.appendChild(design.el);
    design.show();
  } else {
    mainEl.appendChild(session.el);
    session.show();
    session.focus();
  }
}

const showSettings = (page?: SettingsPage) => show("settings", page);

function newChat(cwd?: string) {
  show("chat");
  session.newSession(cwd);
}

// A hidden sidebar (and a narrow window) leaves a strip with the button that brings it back.
const SIDE_KEY = "routee.side";
function setHidden(on: boolean) {
  document.body.classList.toggle("side-hidden", on);
  localStorage.setItem(SIDE_KEY, on ? "hidden" : "shown");
}
function toggleSide() {
  if (window.matchMedia("(max-width: 860px)").matches) sidebar.setOpen(!sidebar.isOpen);
  else setHidden(false);
}

function renderChrome() {
  // Thinking already in a transcript is hidden, not removed, so turning it back on shows it again.
  document.body.classList.toggle("hide-thinking", !store.config.show_thinking);
  sidebar.renderNotices();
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
  if (!modal && active === "chat") session.focus();
}

// ---------- command palette ----------

/** True while any dialog is open: the shell's own, or one a view opened (design, themes). */
const dialogOpen = () => !!modal || !!document.querySelector("dialog[open]");

function openPalette() {
  if (dialogOpen()) return;
  type Cmd = { label: string; hint: string; group: string; run: () => void };
  const cmds: Cmd[] = [
    { group: "Go to", label: "Chat", hint: "", run: () => show("chat") },
    { group: "Go to", label: "Design", hint: "", run: () => show("design") },
    { group: "Go to", label: "Settings", hint: "Ctrl ,", run: () => showSettings() },
    ...SETTINGS_PAGES.map((p) => ({ group: "Go to", label: `Settings: ${p.label}`, hint: "", run: () => showSettings(p.id) })),
    { group: "Actions", label: "New chat", hint: "Ctrl N", run: () => newChat() },
    { group: "Actions", label: "New window", hint: "Ctrl Shift N", run: () => api.newWindow().catch((e) => toast(String(e), "err")) },
    { group: "Actions", label: "Stop current turn", hint: "Esc", run: () => session.stop() },
    ...MODES.map((m) => ({ group: "Mode", label: `Mode: ${m.label}`, hint: "Shift Tab", run: () => store.setMode(m.id) })),
    ...store.themes.map((t) => ({ group: "Theme", label: `Theme: ${t.name}`, hint: "", run: async () => { applyTheme(t); await api.setTheme(t.name); store.config.theme = t.name; renderChrome(); } })),
    { group: "Toggle", label: "Toggle router", hint: "", run: () => store.saveConfig((c) => (c.router.enabled = !c.router.enabled)) },
    { group: "Toggle", label: "Toggle token saver", hint: "", run: () => store.saveConfig((c) => (c.optimize.enabled = !c.optimize.enabled)) },
    { group: "Toggle", label: "Toggle thinking", hint: "", run: () => store.saveConfig((c) => (c.show_thinking = !c.show_thinking)) },
  ];
  // Chats arrive a moment later; they let you switch chat from anywhere.
  api.listSessions().then((list) => {
    for (const x of list.slice(0, 200)) cmds.push({ group: "Chats", label: x.title || "Untitled", hint: "", run: () => { show("chat"); session.open(x.id); } });
    if (modal === d) render();
  }).catch(() => {});
  let sel = 0;
  const input = h("input", { class: "pal-input", placeholder: "Search commands and chats", "aria-label": "Command" });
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
      }, h("span", { class: "ellipsis", dir: c.group === "Chats" ? "auto" : undefined }, c.label), h("span", { class: "spacer" }), c.hint ? h("kbd", { class: "kbd" }, c.hint) : null));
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
      design.onEvent(e.cwd);
      return;
    case "phone":
      phoneEvent();
      return;
    case "phone_line":
      phoneLine(e);
      return;
    case "config":
      api.getConfig().then((c) => {
        store.config = c;
        store.notify();
        // Only engine changes (a re-rank) re-render: a save from the Models page itself would
        // otherwise rebuild the form under the cursor.
        if (active === "settings" && settings.page === "models" && e.summary) models.show();
        if (e.summary) toast(`catalog · ${e.summary}`, "ok");
      });
      return;
  }
  if (e.type === "entry" && e.entry.kind === "user") lastPrompt.set(e.session_id, e.entry.text);
  if (e.type === "entry" && e.entry.kind === "route") logRoute(e.entry.decision, lastPrompt.get(e.session_id) ?? "");
  session.onEvent(e);
  if (e.type === "busy" && e.session_id === session.current?.id) design.setBusy(e.busy);
  if (e.type === "busy" && !e.busy) design.onEvent();
  if (e.type === "busy") renderChrome();
}

document.addEventListener("keydown", (e) => {
  if (dialogOpen()) return;
  const mod = e.ctrlKey || e.metaKey;
  if (mod && e.key.toLowerCase() === "k") { e.preventDefault(); openPalette(); return; }
  if (mod && e.shiftKey && e.key.toLowerCase() === "n") { e.preventDefault(); api.newWindow().catch((er) => toast(String(er), "err")); return; }
  if (mod && e.key.toLowerCase() === "n") { e.preventDefault(); newChat(); return; }
  if (mod && e.key === ",") { e.preventDefault(); showSettings(); return; }
  if (e.key === "Escape") {
    if (sidebar.isOpen) sidebar.setOpen(false);
    else if (active !== "chat") show("chat");
    else session.stop();
  }
  if (e.key === "Tab" && e.shiftKey && active === "chat") { e.preventDefault(); store.cycleMode(); }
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
  // Dev only: ?view=chat|design|settings&page=<settings page>&theme=<name>, for screenshots.
  const devParams = import.meta.env.DEV ? new URLSearchParams(location.search) : null;
  const devTheme = devParams?.get("theme");
  applyTheme(store.themes.find((t) => t.name === (devTheme || store.config.theme)) ?? store.themes[0]);
  const strip = h("div", { class: "side-strip" }, button("", { kind: "plain", icon: "sidebar", title: "Show sidebar", onclick: toggleSide }));
  const scrim = h("div", { class: "side-scrim", onclick: () => sidebar.setOpen(false) });
  app.append(sidebar.el, scrim, strip, mainEl);
  setHidden(localStorage.getItem(SIDE_KEY) === "hidden");
  store.on(renderChrome);
  await session.refreshSessions().catch(() => {});
  renderChrome();
  const devView = devParams?.get("view");
  show(devView === "design" || devView === "settings" ? devView : "chat", (devParams?.get("page") as SettingsPage | null) ?? undefined);
  await subscribe(onEvent);
  // Prompts handed back from a queue while this window was in the background come back on focus.
  window.addEventListener("focus", () => {
    if (active === "chat") session.takeReturned();
  });
  // Files dropped on the window attach to the next prompt of the view that's showing.
  // (Not in the browser dev mock, which has no real window.)
  if ((window as any).__TAURI_INTERNALS__?.metadata?.currentWindow) {
    const { getCurrentWebview } = await import("@tauri-apps/api/webview");
    await getCurrentWebview().onDragDropEvent((ev) => {
      if (ev.payload.type !== "drop" || !ev.payload.paths.length) return;
      if (active === "chat") session.attach(ev.payload.paths);
    }).catch((e) => console.warn("routee: no drag and drop:", e));
  }
}

boot().catch((e) => toast(String(e), "err"));
