// The one sidebar: new chat, search, chats grouped by project folder, Design and Settings, and
// whatever needs the user.
import type { SessionSummary } from "../api";
import { ago, clear, h, span } from "../dom";
import { groupByProject, statusNotices, urgent, visibleChats, type Project, type SettingsPage } from "../projects";
import { store } from "../state.svelte";
import { dot, icon, meter, type IconName } from "../ui";
import { markSeen, statusIcon } from "./composer";

const COLLAPSED_KEY = "routee.collapsed";

function savedCollapsed(): Set<string> {
  try {
    return new Set(JSON.parse(localStorage.getItem(COLLAPSED_KEY) ?? "[]"));
  } catch {
    return new Set();
  }
}

export interface SidebarActions {
  open(id: string): void;
  newChat(cwd?: string): void;
  design(): void;
  settings(page?: SettingsPage): void;
  hide(): void;
}

export class Sidebar {
  el: HTMLElement;
  private search = h("input", { class: "field side-search", type: "search", placeholder: "Search", "aria-label": "Search chats" }) as HTMLInputElement;
  private list = h("div", { class: "side-list" });
  private foot = h("div", { class: "side-notices" });
  private designBtn: HTMLElement;
  private settingsBtn: HTMLElement;
  private chats: SessionSummary[] = [];
  private current: string | null = null;
  private collapsed = savedCollapsed();
  /** Projects showing all their chats, not just the first few. */
  private all = new Set<string>();

  constructor(private act: SidebarActions) {
    const row = (name: IconName, label: string, kbd: string, onclick: () => void) =>
      h("button", { class: "side-row", onclick }, icon(name, 16), h("span", { class: "ellipsis" }, label), kbd ? h("kbd", { class: "kbd" }, kbd) : null);
    const hide = h("button", { class: "btn plain icon side-hide", title: "Hide sidebar", "aria-label": "Hide sidebar", onclick: () => act.hide() }, icon("sidebar", 16));
    this.designBtn = row("design", "Design", "", () => act.design());
    this.settingsBtn = row("settings", "Settings", "Ctrl ,", () => act.settings());
    this.el = h("aside", { class: "side", "aria-label": "Chats" },
      h("div", { class: "side-top" }, h("span", { class: "brand display" }, "routee"), h("span", { class: "spacer" }), hide),
      row("plus", "New chat", "Ctrl N", () => act.newChat()),
      this.search,
      this.list,
      this.designBtn,
      this.foot,
      this.settingsBtn);
    this.search.addEventListener("input", () => this.renderList());
    this.el.addEventListener("keydown", (e) => {
      if (e.key !== "Escape" || !this.el.classList.contains("open")) return;
      e.stopPropagation();
      this.setOpen(false);
    });
  }

  get isOpen() {
    return this.el.classList.contains("open");
  }

  /** In a narrow window the sidebar is a sheet over the view. */
  setOpen(open: boolean) {
    this.el.classList.toggle("open", open);
    if (open) this.search.focus();
  }

  setActive(view: "chat" | "design" | "settings") {
    this.el.dataset.view = view;
    this.designBtn.setAttribute("aria-current", view === "design" ? "page" : "false");
    this.settingsBtn.setAttribute("aria-current", view === "settings" ? "page" : "false");
  }

  render(list: SessionSummary[], current: string | null) {
    this.chats = list;
    this.current = current;
    this.renderList();
  }

  renderNotices() {
    clear(this.foot);
    for (const n of statusNotices(store.config, store.tools, store.accounts)) {
      this.foot.appendChild(h("button", { class: `side-notice ${n.tone}`, title: n.text, onclick: () => this.act.settings(n.page) },
        h("span", { class: "row-flex" }, dot(n.tone === "err" ? "err" : "wait"), h("span", { class: "ellipsis" }, n.text)),
        n.pct === undefined ? null : meter(n.pct, { dots: true, tone: n.tone, label: "Usage" })));
    }
  }

  private renderList() {
    // Chat events redraw the list often: a keyboard user keeps their place.
    const focused = (document.activeElement as HTMLElement | null)?.dataset.k;
    clear(this.list);
    const q = this.search.value.toLowerCase().trim();
    for (const p of groupByProject(this.chats)) {
      const matches = q ? p.chats.filter((c) => c.title.toLowerCase().includes(q) || c.cwd.toLowerCase().includes(q)) : p.chats;
      if (matches.length) this.list.appendChild(this.project({ ...p, chats: matches }, !!q));
    }
    if (!this.list.childElementCount) this.list.appendChild(h("div", { class: "dim t-small side-none" }, q ? "No matches" : "No chats yet"));
    if (focused) [...this.list.querySelectorAll<HTMLElement>("[data-k]")].find((el) => el.dataset.k === focused)?.focus();
  }

  private project(p: Project, searching: boolean): HTMLElement {
    const closed = !searching && this.collapsed.has(p.key);
    const status = closed ? urgent(p.chats) : "";
    const worst = status ? p.chats.find((c) => c.status === status) : undefined;
    // A closed project still shows the chat that's open.
    const chats = closed ? p.chats.filter((c) => c.id === this.current) : visibleChats(p, this.current, searching || this.all.has(p.key));
    const hidden = p.chats.length - chats.length;
    return h("div", { class: "proj" },
      h("div", { class: "proj-head" },
        h("button", { class: "proj-toggle", "data-k": `p:${p.key}`, "aria-expanded": closed ? "false" : "true", title: p.cwd || p.name, onclick: () => this.toggle(p.key) },
          icon("chevron", 12), h("span", { class: "ellipsis", dir: "auto" }, p.name), worst ? statusIcon(worst, false) : null),
        p.cwd ? h("button", { class: "proj-add", "data-k": `a:${p.key}`, title: `New chat in ${p.name}`, "aria-label": `New chat in ${p.name}`, onclick: () => this.act.newChat(p.cwd) }, icon("plus", 14)) : null),
      chats.map((c) => this.chat(c)),
      !closed && !searching && (hidden > 0 || this.all.has(p.key))
        ? h("button", { class: "sess-more", "data-k": `m:${p.key}`, onclick: () => { if (!this.all.delete(p.key)) this.all.add(p.key); this.renderList(); } },
          hidden > 0 ? `Show ${hidden} more` : "Show less")
        : null);
  }

  private chat(s: SessionSummary): HTMLElement {
    const cur = s.id === this.current;
    if (cur && s.status !== "running" && s.status !== "waiting") markSeen(s.id);
    // The full title and the folder on hover: the row itself ellipsises.
    return h("button", { class: "sess-item", "data-k": `c:${s.id}`, "aria-current": cur ? "true" : "false", title: `${s.title}\n${s.cwd || "No folder yet"}`, onclick: () => this.act.open(s.id) },
      statusIcon(s, cur), h("span", { class: "t", dir: "auto" }, s.title || "Untitled"), span("when", ago(s.updated).replace(" ago", "")));
  }

  private toggle(key: string) {
    if (!this.collapsed.delete(key)) this.collapsed.add(key);
    localStorage.setItem(COLLAPSED_KEY, JSON.stringify([...this.collapsed]));
    this.renderList();
  }
}
