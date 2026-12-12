// The window's shell: which view shows, approval prompts, the command palette, shortcuts and the
// backend's events.
import { flushSync, mount } from "svelte";
import { api, type UiEvent } from "./api";
import { clear, h } from "./dom";
import { phoneEvent } from "./phone-events.svelte";
import { questions } from "./questions.svelte";
import { SETTINGS_PAGES, type SettingsPage } from "./projects";
import { rebuild } from "./rebuild";
import { logRoute } from "./routes";
import { openSettings, settings } from "./settings-state.svelte";
import { sidebar } from "./sidebar-state.svelte";
import { MODES, store } from "./state.svelte";
import { applyTheme } from "./theme";
import { toast } from "./toasts.svelte";
import type { DesignView } from "./views/design";
import type { SessionView } from "./chat.svelte";
import Settings from "./views/Settings.svelte";

export type ViewId = "chat" | "design" | "settings";
export interface Pending { request_id: string; session_id: string; tool_name: string; input: any }
export interface Command { label: string; hint: string; group: string; run: () => void }

class Shell {
  /** Approvals waiting, oldest first. */
  queue = $state.raw<Pending[]>([]);
  palette = $state(false);
  /** The element views are put into. A view that isn't showing is taken out, not hidden. */
  main: HTMLElement | undefined;
  /** Closes the shell's open dialog. */
  close: (() => void) | null = null;

  /** The approval to show: one that arrives while the palette is open waits for it to close. */
  get approval(): Pending | null {
    return this.palette ? null : (this.queue[0] ?? null);
  }
  get modal() {
    return this.palette || this.queue.length > 0;
  }
}

export const shell = new Shell();

let active: ViewId = "chat";
let session: SessionView;
let design: DesignView;
let settingsEl: HTMLElement;
const lastPrompt = new Map<string, string>();

export const activeView = () => active;

export function show(id: ViewId, page?: SettingsPage) {
  const main = shell.main!;
  // A field being typed in saves on blur; taking its view away must not lose it.
  if (main.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
  active = id;
  sidebar.open = false;
  sidebar.view = id;
  clear(main);
  if (id === "settings") {
    main.appendChild(settingsEl);
    openSettings(page);
  } else if (id === "design") {
    main.appendChild(design.el);
    design.show();
  } else {
    main.appendChild(session.el);
    session.show();
    session.focus();
  }
}

export const showSettings = (page?: SettingsPage) => show("settings", page);

export function newChat(cwd?: string) {
  show("chat");
  session.newSession(cwd);
}

export function openChat(id: string) {
  show("chat");
  session.open(id);
}

/** Renaming happens in the chat's header, so the chat opens first. */
export async function renameChat(id: string) {
  if (active !== "chat" || session.current?.id !== id) {
    show("chat");
    await session.open(id);
  }
  if (session.current?.id === id) session.rename();
}

export const deleteChat = (id: string) => session.remove(id);

export async function markChat(id: string, pinned: boolean, archived: boolean) {
  await api.markSession(id, pinned, archived);
  await session.refreshSessions();
}

// The title bar's button hides the sidebar, or in a narrow window slides it over the view.
const SIDE_KEY = "routee.side";
export function setHidden(on: boolean) {
  document.body.classList.toggle("side-hidden", on);
  localStorage.setItem(SIDE_KEY, on ? "hidden" : "shown");
}
export const restoreSide = () => setHidden(localStorage.getItem(SIDE_KEY) === "hidden");
export function toggleSide() {
  if (window.matchMedia("(max-width: 860px)").matches) sidebar.open = !sidebar.open;
  else setHidden(!document.body.classList.contains("side-hidden"));
}

export function renderChrome() {
  // Thinking already in a transcript is hidden, not removed, so turning it back on shows it again.
  document.body.classList.toggle("hide-thinking", !store.config.show_thinking);
  sidebar.redraw();
}

// ---------- approvals ----------

export function answer(p: Pending, allow: boolean, always = false) {
  api.respondPermission(p.request_id, allow, always, allow ? undefined : "The user denied this action in routee.");
  closePermission(p.request_id);
}

function closePermission(id: string) {
  // Closing first hands focus back to where it was before the dialog opened.
  if (shell.approval?.request_id === id) shell.close?.();
  shell.queue = shell.queue.filter((q) => q.request_id !== id);
  flushSync();
  if (!shell.modal && active === "chat") session.focus();
}

// ---------- command palette ----------

/** True while any dialog is open: the shell's own, or one a view opened (design, themes). */
const dialogOpen = () => shell.modal || !!document.querySelector("dialog[open]");

function openPalette() {
  if (dialogOpen()) return;
  shell.palette = true;
  flushSync();
}

/** An approval that arrived while the palette was open shows now. */
export function closePalette() {
  shell.close?.();
  shell.palette = false;
  flushSync();
}

export function commands(): Command[] {
  return [
    { group: "Go to", label: "Chat", hint: "", run: () => show("chat") },
    { group: "Go to", label: "Design", hint: "", run: () => show("design") },
    { group: "Go to", label: "Settings", hint: "Ctrl ,", run: () => showSettings() },
    ...SETTINGS_PAGES.map((p) => ({ group: "Go to", label: `Settings: ${p.label}`, hint: "", run: () => showSettings(p.id) })),
    { group: "Actions", label: "New chat", hint: "Ctrl N", run: () => newChat() },
    { group: "Actions", label: "New window", hint: "Ctrl Shift N", run: () => { api.newWindow().catch((e) => toast(String(e), "err")); } },
    { group: "Actions", label: "Stop current turn", hint: "Esc", run: () => session.stop() },
    ...MODES.map((m) => ({ group: "Mode", label: `Mode: ${m.label}`, hint: "Shift Tab", run: () => store.setMode(m.id) })),
    ...store.themes.map((t) => ({ group: "Theme", label: `Theme: ${t.name}`, hint: "", run: async () => { applyTheme(t); await store.write(() => api.setTheme(t.name)); store.config.theme = t.name; renderChrome(); } })),
    { group: "Toggle", label: "Toggle router", hint: "", run: () => { store.saveConfig((c) => (c.router.enabled = !c.router.enabled)); } },
    { group: "Toggle", label: "Toggle token saver", hint: "", run: () => { store.saveConfig((c) => (c.optimize.enabled = !c.optimize.enabled)); } },
    { group: "Toggle", label: "Toggle thinking", hint: "", run: () => { store.saveConfig((c) => (c.show_thinking = !c.show_thinking)); } },
  ];
}

/** Chats, so the palette can switch chat from anywhere. */
export async function chatCommands(): Promise<Command[]> {
  const list = await api.listSessions();
  return list.slice(0, 200).map((x) => ({ group: "Chats", label: x.title || "Untitled", hint: "", run: () => openChat(x.id) }));
}

// ---------- events ----------

export function onEvent(e: UiEvent) {
  switch (e.type) {
    case "permission":
      shell.queue = [...shell.queue, e];
      flushSync();
      session.refreshSoon();
      return;
    case "permission_resolved":
      if (shell.queue.some((q) => q.request_id === e.request_id)) closePermission(e.request_id);
      session.refreshSoon();
      return;
    case "question": {
      const { type: _, ...asked } = e;
      questions.add(asked);
      flushSync();
      session.refreshSoon();
      return;
    }
    case "question_resolved":
      questions.remove(e.request_id);
      flushSync();
      if (!dialogOpen() && active === "chat") session.focus();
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
    case "config":
      api.getConfig().then((c) => {
        store.config = c;
        store.notify();
        // Only engine changes (a re-rank) re-render: a save from the Models page itself would
        // otherwise rebuild the form under the cursor.
        if (active === "settings" && settings.page === "models" && e.summary) rebuild(() => settings.visit++);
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

// ---------- shortcuts ----------

function keydown(e: KeyboardEvent) {
  if (dialogOpen()) return;
  const mod = e.ctrlKey || e.metaKey;
  if (mod && e.key.toLowerCase() === "k") { e.preventDefault(); openPalette(); return; }
  if (mod && e.shiftKey && e.key.toLowerCase() === "n") { e.preventDefault(); api.newWindow().catch((er) => toast(String(er), "err")); return; }
  if (mod && e.key.toLowerCase() === "n") { e.preventDefault(); newChat(); return; }
  if (mod && e.key === ",") { e.preventDefault(); showSettings(); return; }
  if (mod && e.key.toLowerCase() === "f" && active === "chat") { e.preventDefault(); session.find(); return; }
  if (e.key === "Escape") {
    if (sidebar.open) sidebar.open = false;
    else if (active !== "chat") show("chat");
    else session.stop();
  }
  if (e.key === "Tab" && e.shiftKey && active === "chat") { e.preventDefault(); store.cycleMode(); }
}

export function initShell(views: { session: SessionView; design: DesignView }) {
  ({ session, design } = views);
  settingsEl = h("div", { class: "settings" });
  mount(Settings, { target: settingsEl });
  document.addEventListener("keydown", keydown);
}
