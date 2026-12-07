// The main work view: sessions and tasks in a column on the left; transcript and prompt on the right.
import { ask, open } from "@tauri-apps/plugin-dialog";
import { api, type Entry, type Session, type SessionSummary, type Task, type UiEvent } from "../api";
import { ago, clear, duration, h, kfmt, span, toast } from "../dom";
import { MODES, sessionKey, store } from "../state";
import { button, dot, icon, segmented } from "../ui";
import { chunkStart } from "../paging";
import { Drafts } from "../drafts";
import { renderMarkdown } from "../markdown";
import { finishThinking, liveThinkingEl, thinkingButton, thinkingEl } from "./common";
import { Attachments, markSeen, ModelPicker, QueueBar, SlashMenu, statusIcon, type SlashItem } from "./composer";

/** routee's own session commands, for the "/" menu (anything else goes to Claude Code). */
const ROUTEE_COMMANDS: SlashItem[] = [
  { name: "new", hint: "new session" },
  { name: "folder", hint: "choose the project folder" },
  { name: "clear", hint: "new session in the same folder" },
  { name: "stop", hint: "stop the running turn" },
  { name: "mode", hint: "manual · accept-edits · plan · auto" },
  { name: "delete", hint: "delete this session" },
  { name: "window", hint: "open another routee window" },
  { name: "accounts", hint: "go to accounts" },
  { name: "router", hint: "go to the router" },
  { name: "mcp", hint: "go to mcp & skills" },
  { name: "skills", hint: "go to mcp & skills" },
  { name: "theme", hint: "go to themes" },
  { name: "design", hint: "go to the design canvas" },
  { name: "help", hint: "what you can type here" },
];

const TOOL_KEYS: Record<string, string[]> = {
  Read: ["file_path"],
  Write: ["file_path"],
  Edit: ["file_path"],
  MultiEdit: ["file_path"],
  NotebookEdit: ["notebook_path"],
  Bash: ["command"],
  Grep: ["pattern", "path"],
  Glob: ["pattern"],
  WebFetch: ["url"],
  WebSearch: ["query"],
  Task: ["description"],
  Agent: ["description"],
};

/** The user's request inside a design-tab brief, or null for ordinary prompts. */
function designRequest(text: string): string | null {
  if (!text.startsWith("[routee design]")) return null;
  const m = /\nRequest:\n([\s\S]*)\n\nWhen done,/.exec(text);
  return m ? m[1] : null;
}

function toolLabel(name: string) {
  if (name === "mcp__routee__opencode_task" || name === "opencode_task") return "opencode";
  if (name.startsWith("mcp__routee__design_")) return `design ${name.slice("mcp__routee__design_".length)}`;
  if (name.startsWith("design_")) return `design ${name.slice("design_".length)}`;
  if (name.startsWith("mcp__")) return name.slice(5).replace("__", ":");
  return name;
}

function toolSummary(name: string, input: any): string {
  if (!input || typeof input !== "object") return "";
  if (name === "mcp__routee__opencode_task" || name === "opencode_task") return String(input.prompt ?? "").split("\n")[0].slice(0, 120);
  if (name === "TodoWrite") return `${(input.todos ?? []).length} tasks`;
  if (name.startsWith("mcp__routee__design_") || name.startsWith("design_")) {
    return [input.name, input.id, input.width && `${input.width}×${input.height}`, input.reply].filter(Boolean).join(" · ");
  }
  const keys = TOOL_KEYS[name];
  if (keys) return keys.map((k) => input[k]).filter(Boolean).join(" in ").slice(0, 200);
  const s = JSON.stringify(input);
  return s.length > 140 ? s.slice(0, 140) + "…" : s;
}

function diffLines(input: any): HTMLElement | null {
  const edits: { old_string?: string; new_string?: string }[] =
    input?.edits ?? (input?.old_string !== undefined ? [input] : input?.content !== undefined ? [{ new_string: input.content }] : []);
  if (!edits.length) return null;
  const body = h("div", { class: "tool-body mono" });
  let shown = 0;
  for (const e of edits) {
    for (const l of String(e.old_string ?? "").split("\n").filter((x, i, a) => x || i < a.length - 1)) {
      if (shown++ > 40) break;
      body.appendChild(h("div", { class: "diff-del" }, "- " + l));
    }
    for (const l of String(e.new_string ?? "").split("\n")) {
      if (shown++ > 40) break;
      body.appendChild(h("div", { class: "diff-add" }, "+ " + l));
    }
  }
  if (shown > 40) body.appendChild(h("div", { class: "dim" }, "…"));
  return body;
}

function countDiff(input: any) {
  const edits = input?.edits ?? [input];
  let add = 0, del = 0;
  for (const e of edits) {
    if (e?.old_string !== undefined) del += String(e.old_string).split("\n").length;
    if (e?.new_string !== undefined) add += String(e.new_string).split("\n").length;
    if (e?.content !== undefined) add += String(e.content).split("\n").length;
  }
  return { add, del };
}

function collapsible(text: string, cls = "tool-body mono") {
  const lines = text.replace(/\s+$/, "").split("\n");
  if (!text.trim()) return null;
  const body = h("div", { class: cls });
  if (lines.length <= 3) {
    body.textContent = lines.join("\n");
    return body;
  }
  let openState = false;
  const render = () => {
    clear(body);
    body.appendChild(document.createTextNode(openState ? lines.join("\n") : lines.slice(0, 2).join("\n")));
    body.appendChild(
      h("div", null,
        h("button", { class: "toggle-out", onclick: () => { openState = !openState; render(); } },
          openState ? "Show less" : `Show ${lines.length - 2} more lines`)),
    );
  };
  render();
  return body;
}

/** A message shown as markdown. */
function markdown(cls: string, text: string): HTMLElement {
  const el = h("div", { class: `${cls} md`, dir: "auto" });
  el.innerHTML = renderMarkdown(text);
  return el;
}

const PAGE = 200;
const SIDE_LIMIT = 30;

export class SessionView {
  el: HTMLElement;
  private col = h("aside", { class: "sess-col", "aria-label": "Sessions" });
  private sideSessions = h("div", { class: "sess-list" });
  private sideTasks = h("div", { class: "task-list" });
  private filter = h("input", { class: "field sess-filter", type: "search", placeholder: "Filter", "aria-label": "Filter sessions" }) as HTMLInputElement;
  private showAll = false;
  private transcript = h("div", { class: "transcript" });
  private thread = h("div", { class: "thread", "aria-live": "polite" });
  private topSentinel = h("div", { class: "sentinel" });
  private firstShown = 0;
  private head = h("div", { class: "chat-head" });
  private trustBar = h("div", { class: "trust-bar" });
  private input = h("textarea", {
    class: "prompt-input",
    id: "prompt",
    rows: 1,
    placeholder: "Ask anything · / for commands",
    "aria-label": "Prompt",
    dir: "auto",
  }) as HTMLTextAreaElement;
  private modeSlot = h("span", { class: "mode-slot" });
  private routeHint = span("dim t-small ellipsis");
  private ctxEl = span("dim t-small");
  private picker = new ModelPicker(() => true);
  private slashMenu: SlashMenu;
  private queueBar = new QueueBar((i) => this.session && api.unqueuePrompt(this.session.id, i));
  private attachments = new Attachments();
  private drafts = new Drafts();
  /** Counts moves to another session, so a slower, older one can't win. */
  private switches = 0;
  private renaming = false;
  private session: Session | null = null;
  private sessions: SessionSummary[] = [];
  private busy = false;
  private stopping = false;
  private refreshTimer: number | undefined;
  private claudeCommands: string[] | null = null;
  private live: HTMLElement | null = null;
  private liveText = "";
  private liveThink: HTMLElement | null = null;
  private toolEls = new Map<string, HTMLElement>();
  private history: string[] = JSON.parse(localStorage.getItem("routee.history") ?? "[]");
  private histPos = -1;
  private trusted: { cwd: string; by: string | null } | null = null;
  private moreObserver: IntersectionObserver;

  constructor(private nav: (view: string) => void) {
    this.input.addEventListener("keydown", (e) => this.onKey(e));
    this.input.addEventListener("input", () => this.autosize());
    this.slashMenu = new SlashMenu(this.input, () => this.commands());
    this.filter.addEventListener("input", () => this.renderSessionList());

    this.col.append(
      h("div", { class: "sess-col-head" },
        h("h2", { class: "t-head" }, "Sessions"), h("span", { class: "spacer" }),
        button("", { icon: "plus", title: "New session · Ctrl+N", onclick: () => this.newSession() })),
      this.filter,
      this.sideSessions,
      h("div", { class: "label", style: { margin: "20px 0 6px 4px" } }, "Tasks"),
      this.sideTasks,
    );
    this.col.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && this.el.classList.contains("sheet-open")) { e.stopPropagation(); this.setSheet(false); }
    });
    const send = button("", { kind: "primary", icon: "send", title: "Send · Enter", onclick: () => this.submit() });
    send.classList.add("send-btn");
    const composer = h("div", { class: "composer" },
      h("div", { class: "composer-inner" },
        this.queueBar.el,
        this.attachments.el,
        h("div", { class: "prompt" }, this.slashMenu.el, this.input, h("div", { class: "prompt-actions" }, this.attachments.button, h("span", { class: "spacer" }), send)),
        h("div", { class: "composer-meta" }, this.modeSlot, this.picker.model, this.picker.effort, thinkingButton(), h("span", { class: "spacer" }), this.routeHint, this.ctxEl)));
    const scrim = h("div", { class: "sheet-scrim", onclick: () => this.setSheet(false) });
    this.transcript.append(this.topSentinel, this.thread);
    // A link in a message opens in the browser; followed here it would replace the app.
    const follow = (e: Event) => {
      const a = (e.target as Element).closest("a[href]");
      if (!a) return;
      e.preventDefault();
      api.openLink(a.getAttribute("href")!).catch((err) => toast(String(err), "err"));
    };
    this.thread.addEventListener("click", follow);
    this.thread.addEventListener("auxclick", follow);
    this.el = h("div", { class: "session" }, this.col, scrim, h("div", { class: "chat" }, this.head, this.trustBar, this.transcript, composer));
    // Older entries load as the top of the transcript scrolls into view.
    this.moreObserver = new IntersectionObserver((es) => {
      if (es.some((x) => x.isIntersecting)) this.showEarlier();
    }, { root: this.transcript, rootMargin: "400px 0px 0px 0px" });
    this.moreObserver.observe(this.topSentinel);
    store.on(() => {
      this.picker.render();
      this.renderChrome();
    });
  }

  /** Below 860px the sessions column is a sheet over the transcript. */
  private setSheet(open: boolean) {
    this.el.classList.toggle("sheet-open", open);
    if (open) (this.filter as HTMLElement).focus();
  }

  async show() {
    const switches = this.switches;
    await this.refreshSessions();
    // Ctrl+N and the palette show the view and go to a session at once: reopening the old one
    // would undo that.
    if (switches !== this.switches) return;
    if (store.currentSession && this.sessions.some((s) => s.id === store.currentSession)) {
      await this.open(store.currentSession);
    } else if (this.sessions[0]) {
      await this.open(this.sessions[0].id);
    } else {
      this.renderEmpty();
    }
    this.renderChrome();
    this.input.focus();
  }

  focus() {
    this.input.focus();
  }

  async refreshSessions() {
    this.sessions = await api.listSessions();
    this.renderSessionList();
    // The header's name follows a rename (here or in another window) and the first prompt's title.
    const mine = this.sessions.find((s) => s.id === this.session?.id);
    if (mine && mine.title !== this.session!.title) {
      this.session!.title = mine.title;
      this.renderHead();
    }
  }

  private renderSessionList() {
    clear(this.sideSessions);
    const q = this.filter.value.toLowerCase().trim();
    const list = q ? this.sessions.filter((s) => s.title.toLowerCase().includes(q) || s.cwd.toLowerCase().includes(q)) : this.sessions;
    if (!list.length) this.sideSessions.appendChild(h("div", { class: "dim t-small side-none" }, q ? "No matches" : "No sessions yet"));
    const shown = this.showAll || q ? list : list.slice(0, SIDE_LIMIT);
    for (const s of shown) {
      const cur = s.id === this.session?.id;
      if (cur && s.status !== "running" && s.status !== "waiting") markSeen(s.id);
      // The full title and the folder on hover: the row itself ellipsises.
      const tip = [s.title, s.cwd || "No folder yet"].join("\n");
      this.sideSessions.appendChild(
        h("button", { class: "sess-item", "aria-current": cur ? "true" : "false", title: tip, onclick: () => { this.setSheet(false); this.open(s.id); } },
          statusIcon(s, cur), h("span", { class: "t", dir: "auto" }, s.title || "Untitled"), span("when", ago(s.updated).replace(" ago", ""))),
      );
    }
    if (shown.length < list.length) {
      this.sideSessions.appendChild(h("button", { class: "sess-more", onclick: () => { this.showAll = true; this.renderSessionList(); } }, `Show all (${list.length})`));
    }
  }

  /** Refreshes the session list soon, once, however many events ask for it. */
  refreshSoon() {
    clearTimeout(this.refreshTimer);
    this.refreshTimer = window.setTimeout(() => this.refreshSessions(), 150);
  }

  /** What the "/" menu offers: routee's own commands, then Claude Code's (from its last run). */
  private async commands(): Promise<SlashItem[]> {
    if (this.claudeCommands === null) this.claudeCommands = await api.claudeCommands().catch(() => null);
    const own = new Set(ROUTEE_COMMANDS.map((c) => c.name));
    const taken = new Set([...own, ...this.picker.overrides({ free: true }).map((c) => c.name)]);
    return [
      ...ROUTEE_COMMANDS,
      ...this.picker.overrides({ free: true }),
      ...(this.claudeCommands ?? []).filter((c) => !taken.has(c)).map((name) => ({ name, hint: "Claude Code" })),
    ];
  }

  /** Files dropped on the window while this view is showing. */
  attach(paths: string[]) {
    this.attachments.add(paths);
    this.input.focus();
  }

  /** Puts the open session's unsent prompt and files away and brings out the next one's. */
  private swapDraft(to: string) {
    const from = this.session?.id;
    if (from === to) return;
    const d = this.drafts.swap(from, to, { text: this.input.value, attachments: this.attachments.take() });
    this.input.value = d.text;
    this.attachments.add(d.attachments);
    this.slashMenu.close();
    this.histPos = -1;
    this.autosize();
  }

  async open(id: string) {
    const switches = ++this.switches;
    let next: Session, busy: boolean, queued: string[];
    try {
      [next, busy, queued] = await Promise.all([api.getSession(id), api.isBusy(id), api.queuedPrompts(id).catch(() => [])]);
    } catch (e) {
      toast(String(e), "err");
      return;
    }
    // Answers can arrive out of order: only the latest pick is shown.
    if (switches !== this.switches) return;
    this.swapDraft(id);
    this.session = next;
    this.busy = busy;
    this.stopping = false;
    store.setSession(id);
    this.queueBar.render(queued);
    this.takeReturned();
    this.renderTranscript();
    this.renderTasks(next.tasks);
    await this.renderTrust();
    await this.refreshSessions();
    this.renderChrome();
  }

  /** A new session starts without a folder; pick one from the session itself. */
  async newSession(cwd?: string) {
    this.switches++;
    try {
      const s = await api.newSession(cwd);
      await this.open(s.id);
    } catch (e) {
      toast(String(e), "err");
      return;
    }
    this.input.focus();
  }

  /** Chooses the session's project folder, or moves it to another one. */
  private async pickFolder(): Promise<boolean> {
    if (!this.session) return false;
    const picked = await open({
      directory: true,
      title: "Choose a project folder",
      defaultPath: this.session.cwd || store.config.default_cwd || undefined,
    });
    if (!picked || Array.isArray(picked)) return false;
    try {
      const s = await api.setSessionCwd(this.session.id, picked);
      await store.saveConfig((c) => (c.default_cwd = picked));
      await this.open(s.id);
    } catch (e) {
      toast(String(e), "err");
      return false;
    }
    this.input.focus();
    return true;
  }

  /** The bar above the transcript: sessions toggle (narrow windows), folder, trust, and turn state. */
  private renderHead() {
    // A rename in progress keeps its box: turn events redraw this bar all the time.
    if (this.renaming) return;
    clear(this.head);
    const s = this.session;
    this.head.appendChild(button("", { kind: "plain", icon: "sidebar", title: "Sessions", onclick: () => this.setSheet(!this.el.classList.contains("sheet-open")) }));
    this.head.lastElementChild!.classList.add("sheet-toggle");
    if (s) {
      this.head.appendChild(h("button", { class: "folder-btn title-btn", title: `${s.title}\nClick to rename`, onclick: () => this.rename() },
        h("span", { class: "ellipsis", dir: "auto" }, s.title || "Untitled")));
      if (!s.cwd) {
        this.head.appendChild(button("Choose folder", { kind: "primary", icon: "folder", onclick: () => this.pickFolder() }));
      } else {
        const name = s.cwd.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || s.cwd;
        this.head.appendChild(h("button", { class: "folder-btn quiet", title: `${s.cwd}\nClick to change`, onclick: () => this.pickFolder() },
          icon("folder", 15), h("span", { class: "ellipsis" }, name)));
        const t = this.trusted;
        if (t && t.cwd === s.cwd) {
          const via = t.by && t.by !== s.cwd ? ` through ${t.by}` : "";
          this.head.appendChild(h("button", { class: "trust-pill", title: `Trusted${via}. Click to revoke.`, onclick: () => this.untrust(s.cwd, t.by) }, dot("ok"), "Trusted"));
        }
      }
    }
    this.head.appendChild(h("span", { class: "spacer" }));
    if (this.busy) {
      this.head.appendChild(h("span", { class: "busy" }, dot(this.stopping ? "wait" : "run"), this.stopping ? "Stopping…" : "Working", this.stopping ? null : h("kbd", { class: "kbd" }, "Esc")));
    }
    if (s) this.head.appendChild(button("", { kind: "plain", icon: "trash", title: "Delete session", onclick: () => this.remove() }));
  }

  /** Turns the name in the header into a box. Enter or leaving it saves; Esc doesn't. */
  private rename() {
    const s = this.session;
    const name = this.head.querySelector(".title-btn");
    if (!s || !name) return;
    this.renaming = true;
    const box = h("input", { class: "field title-input", value: s.title, maxlength: "120", "aria-label": "Session name", dir: "auto" }) as HTMLInputElement;
    const done = async (save: boolean) => {
      if (!this.renaming) return;
      this.renaming = false;
      const title = box.value.trim();
      this.renderHead();
      if (!save || !title || title === s.title) return;
      try {
        await api.renameSession(s.id, title);
        await this.refreshSessions();
      } catch (e) {
        toast(String(e), "err");
      }
    };
    box.addEventListener("keydown", (e) => {
      if (e.key !== "Enter" && e.key !== "Escape") return;
      // Esc here must not reach the shell, where it stops the turn.
      e.preventDefault();
      e.stopPropagation();
      done(e.key === "Enter");
      this.input.focus();
    });
    box.addEventListener("blur", () => done(true));
    name.replaceWith(box);
    box.focus();
    box.select();
  }

  /** Deletes the open session, after asking. */
  private async remove() {
    // The session the dialog names, even if another one is open by the time it's answered.
    const session = this.session;
    if (!session) return;
    const running = this.busy ? " Its running turn is stopped." : "";
    if (!(await ask(`Delete session "${session.title}"? Its routee transcript is removed.${running}`, { title: "Delete session", kind: "warning" }))) return;
    try {
      // A turn left running would carry on with nowhere to report to.
      await api.stopTurn(session.id);
      await api.deleteSession(session.id);
    } catch (e) {
      toast(String(e), "err");
      return;
    }
    for (const what of ["mode", "model", "effort"] as const) localStorage.removeItem(sessionKey(what, session.id));
    if (this.session?.id === session.id) {
      this.session = null;
      this.input.value = "";
      this.attachments.take();
      store.setSession(null);
    }
    await this.show();
  }

  /** Untrusted folders get a one-line notice explaining the read-only limits, with a way to trust them. */
  private async renderTrust() {
    clear(this.trustBar);
    this.trusted = null;
    const cwd = this.session?.cwd;
    if (!cwd) return this.renderHead();
    let t;
    try {
      t = await api.folderTrust(cwd);
    } catch {
      return;
    }
    if (cwd !== this.session?.cwd) return;
    if (t.trusted) {
      this.trusted = { cwd, by: t.by };
      this.renderHead();
      return;
    }
    this.renderHead();
    const details = h("div", { class: "trust-details", hidden: true },
      h("p", null,
        "routee hasn't been told to trust this folder, so every turn runs in plan mode: models can read and plan, ",
        "but nothing edits files or runs commands, and the folder's own hooks, MCP servers, plugins and ",
        "AGENTS.md / CLAUDE.md instructions are not loaded. Codex and the opencode CLI are skipped here."),
      h("p", { class: "dim" }, "Only trust folders whose contents you trust: a repo can carry settings that run code as soon as an agent starts in it."));
    const more = button("Details", { kind: "plain", onclick: () => { details.hidden = !details.hidden; more.textContent = details.hidden ? "Details" : "Hide"; } });
    // Two calls can overlap (a trust event during a switch): never two notices.
    clear(this.trustBar);
    this.trustBar.appendChild(h("div", { class: "trust-note" },
      h("div", { class: "trust-line" }, dot("wait"), h("span", { class: "ellipsis" }, "This folder isn't trusted, so turns run read-only."),
        h("span", { class: "spacer" }), more, button("Trust…", { kind: "primary", onclick: () => this.trust(cwd) })),
      details));
  }

  private async trust(cwd: string) {
    const ok = await ask(
      `Trust ${cwd} and every folder inside it?

` +
        "Agents will be able to edit files and run commands there (as your mode allows), and its hooks, " +
        "MCP servers, plugins and instruction files will load.",
      { title: "Trust folder", kind: "warning", okLabel: "Trust folder", cancelLabel: "Cancel" },
    );
    if (!ok) return;
    try {
      const stored = await api.trustFolder(cwd);
      toast(`Trusted ${stored}`, "ok");
    } catch (e) {
      toast(String(e), "err");
    }
    await this.renderTrust();
  }

  private async untrust(cwd: string, by: string | null) {
    if (by && by !== cwd) {
      const ok = await ask(`This folder is trusted through ${by}. Revoking removes trust from that folder and everything in it.`, {
        title: "Revoke trust",
        kind: "warning",
        okLabel: "Revoke",
        cancelLabel: "Cancel",
      });
      if (!ok) return;
    }
    try {
      await api.untrustFolder(cwd);
      toast("Trust revoked: new turns here run read-only", "ok");
    } catch (e) {
      toast(String(e), "err");
    }
    await this.renderTrust();
  }

  private renderEmpty() {
    clear(this.thread);
    clear(this.trustBar);
    this.firstShown = 0;
    this.renderTasks([]);
    this.renderHead();
    const t = store.tools;
    this.thread.appendChild(
      h("div", { class: "empty session-empty" },
        h("div", { class: "brand display" }, "routee"),
        h("div", { class: "empty-title" }, "Start a session"),
        h("div", null, "Then choose the folder it works in. You can also type a prompt first and pick a folder when you send it."),
        h("div", { style: { marginTop: "12px" } }, button(["New session", h("kbd", { class: "kbd" }, "Ctrl N")], { kind: "primary", onclick: () => this.newSession() })),
        t && !t.claude_path ? h("div", { class: "notice err", style: { marginTop: "16px" } }, "Claude Code CLI not found. Install it, or set its path under Accounts.") : null,
        t && !t.opencode_path ? h("div", { class: "dim t-small", style: { marginTop: "8px" } }, "opencode isn't installed: free models, the judge and subagents are off until it is.") : null,
      ),
    );
  }

  private renderChrome() {
    clear(this.modeSlot);
    this.modeSlot.appendChild(segmented(MODES.map((m) => ({ value: m.id, label: m.label[0].toUpperCase() + m.label.slice(1), title: "Shift+Tab cycles the mode" })), store.mode, (v) => store.setMode(v)));
    const ctx = this.session?.context_tokens ?? 0;
    this.ctxEl.textContent = ctx ? `${kfmt(ctx)} context` : "";
    this.renderHead();
  }

  private renderTasks(tasks: Task[]) {
    clear(this.sideTasks);
    if (!tasks.length) this.sideTasks.appendChild(h("div", { class: "dim t-small side-none" }, "None yet"));
    for (const t of tasks) {
      const state = t.status === "completed" ? "done" : t.status === "in_progress" ? "doing" : "todo";
      this.sideTasks.appendChild(h("div", { class: `task ${state}`, dir: "auto" }, h("span", { class: "task-mark", "aria-label": state === "done" ? "Done" : state === "doing" ? "In progress" : "To do" }), h("span", { class: "wrap-any" }, t.content)));
    }
  }

  private renderTranscript() {
    clear(this.thread);
    this.toolEls.clear();
    this.live = null;
    this.liveText = "";
    this.liveThink = null;
    if (!this.session) return this.renderEmpty();
    const entries = this.session.entries;
    // Long sessions render their last entries; earlier ones load as you scroll up.
    this.firstShown = this.chunkStart(entries.length);
    this.thread.appendChild(this.renderRange(this.firstShown, entries.length));
    const lastRoute = [...entries].reverse().find((e) => e.kind === "route");
    this.routeHint.textContent = lastRoute && lastRoute.kind === "route" ? `${lastRoute.decision.alias} · ${lastRoute.decision.effort}` : "";
    this.scroll(true);
  }

  /** Where a chunk ending at `end` starts: PAGE entries back, never splitting a tool call from its result. */
  private chunkStart(end: number) {
    return chunkStart(this.session?.entries ?? [], end, PAGE);
  }

  private renderRange(from: number, to: number): DocumentFragment {
    const frag = document.createDocumentFragment();
    const s = this.session!;
    const marks = new Set((s.checkpoints ?? []).map((c) => c.entry));
    for (let i = from; i < to; i++) {
      const e = s.entries[i];
      const el = this.entryEl(e);
      if (el && e.kind === "user") this.addRewind(el, i, e.ts);
      if (el) frag.appendChild(el);
      if (e.kind === "notice" && marks.has(i)) frag.appendChild(this.undoEl(i));
    }
    return frag;
  }

  private showEarlier() {
    if (!this.session || this.firstShown <= 0) return;
    const from = this.chunkStart(this.firstShown);
    const t = this.transcript;
    const before = t.scrollHeight;
    this.thread.prepend(this.renderRange(from, this.firstShown));
    this.firstShown = from;
    t.scrollTop += t.scrollHeight - before;
  }

  private addRewind(el: HTMLElement, entry: number, ts: number) {
    const b = button("", { kind: "plain", icon: "rewind", title: "Rewind to before this message", onclick: () => this.chooseRewind(entry, ts) });
    b.classList.add("rewind-btn");
    el.prepend(b);
  }

  private async chooseRewind(entry: number, ts: number) {
    const id = this.session?.id;
    if (!id) return;
    if (this.busy) return toast("Stop the running turn first", "err");
    // The checkpoint is taken after the prompt shows up, so ask for the session as it is now.
    let s: Session;
    try {
      s = await api.getSession(id);
    } catch (e) {
      return toast(String(e), "err");
    }
    const hasFiles = !!s.checkpoints?.some((c) => c.entry === entry) && this.trusted?.cwd === s.cwd;
    const d = h("dialog", { class: "rewind-dialog", "aria-label": "Rewind" }) as HTMLDialogElement;
    const choice = (label: string, hint: string, conversation: boolean, code: boolean) => {
      const b = h("button", { class: "rewind-choice", type: "button" }, h("span", { class: "bold" }, label), h("span", { class: "dim t-small" }, hint)) as HTMLButtonElement;
      b.disabled = code && !hasFiles;
      b.addEventListener("click", () => {
        d.close();
        this.rewind(id, entry, ts, conversation, code);
      });
      return b;
    };
    d.append(
      h("h2", { class: "t-head" }, "Rewind to before this message"),
      choice("Conversation and code", "Removes these messages and puts the files back.", true, true),
      choice("Conversation only", "Removes these messages. Files stay as they are.", true, false),
      choice("Code only", "Puts the files back. The conversation stays.", false, true),
      h("div", { class: "dim t-small" }, hasFiles
        ? "Removed messages can't be brought back; a code rewind can be undone. Secret files (.env, *.pem, *.key) are never touched."
        : "Removed messages can't be brought back. This message has no file checkpoint, so code can't be rewound."),
      button("Cancel", { kind: "plain", onclick: () => d.close() }),
    );
    d.addEventListener("close", () => d.remove());
    document.body.appendChild(d);
    d.showModal();
  }

  /** Under a file rewind's notice: puts the files back as they were just before it. */
  private undoEl(entry: number): HTMLElement {
    const undo = async () => {
      const id = this.session?.id;
      if (!id) return;
      const ok = await ask("Put the files back as they were just before that rewind? Edits made since are undone.", { title: "Undo rewind", kind: "warning", okLabel: "Undo rewind", cancelLabel: "Cancel" });
      if (ok) await this.rewind(id, entry, null, false, true);
    };
    return h("div", { class: "rewind" }, button("Undo file rewind", { kind: "plain", onclick: undo }));
  }

  private async rewind(id: string, entry: number, ts: number | null, conversation: boolean, code: boolean) {
    const target = this.session?.id === id ? this.session.entries[entry] : undefined;
    const prompt = conversation && target?.kind === "user" ? target.text : "";
    try {
      await api.rewindSession(id, entry, ts, conversation, code);
    } catch (e) {
      toast(String(e), "err");
      return;
    }
    // The removed prompt goes back in the box, to edit and send again.
    if (prompt) this.giveBack(id, designRequest(prompt) ?? prompt);
    if (this.session?.id === id) await this.open(id);
    this.input.focus();
  }

  /** Adds an entry that just arrived at the end of the transcript. A finished reply or thinking
   * block replaces its live, still-streaming element here (never in `entryEl`, which also builds
   * older entries when they load in above). */
  private appendEntry(e: Entry, scroll = true) {
    const el = this.entryEl(e);
    if (el && e.kind === "user" && this.session) this.addRewind(el, this.session.entries.length - 1, e.ts);
    if (e.kind === "assistant" && this.live) {
      this.live.remove();
      this.live = null;
      this.liveText = "";
    }
    if (e.kind === "thinking") {
      if (this.liveThink?.dataset.touched === "open") el?.setAttribute("open", "");
      this.liveThink?.remove();
      this.liveThink = null;
    }
    if (el) this.thread.appendChild(el);
    if (e.kind === "route") this.routeHint.textContent = `${e.decision.alias} · ${e.decision.effort}`;
    if (scroll) this.scroll();
  }

  private entryEl(e: Entry): HTMLElement | null {
    switch (e.kind) {
      case "user": {
        // Design-tab prompts carry a long brief; show only what the user asked.
        const req = designRequest(e.text);
        const bubble = markdown("bubble", req ?? e.text);
        if (req !== null) bubble.prepend(h("span", { class: "bubble-tag" }, "Design"));
        return h("div", { class: "msg-user" }, bubble);
      }
      case "route": {
        const d = e.decision;
        const src = d.source === "judge" ? `judge ${(d.judged_by ?? store.config.router.judge_model).split("/").pop()}` : d.source;
        const tip = [`${src} · ${d.level}`, d.why, d.elapsed_ms ? `decided in ${duration(d.elapsed_ms)}` : ""].filter(Boolean).join("\n");
        return h("div", { class: "msg-route", title: tip },
          h("span", null, d.alias), h("span", null, d.effort), d.free ? h("span", null, "free") : null, e.account ? h("span", null, e.account) : null);
      }
      case "assistant":
        return markdown("msg-ai", e.text);
      case "thinking":
        return thinkingEl(e.text);
      case "tool_use": {
        if (e.name === "TodoWrite") return null;
        const isEdit = ["Edit", "MultiEdit", "Write"].includes(e.name);
        const c = isEdit ? countDiff(e.input) : null;
        const summary = toolSummary(e.name, e.input);
        const wrap = h("div", { class: `tool ${e.subagent ? "sub" : ""}` },
          h("div", { class: "tool-head" }, dot("run"), h("span", { class: "tool-name" }, toolLabel(e.name)),
            h("span", { class: "tool-sum mono ellipsis", title: summary }, summary),
            c && (c.add || c.del) ? h("span", { class: "tool-diff mono" }, span("ok", `+${c.add}`), c.del ? span("err", ` −${c.del}`) : null) : null),
          isEdit ? diffLines(e.input) : null);
        this.toolEls.set(e.id, wrap);
        return wrap;
      }
      case "tool_result": {
        const wrap = this.toolEls.get(e.tool_use_id);
        if (wrap) {
          const d = wrap.querySelector(".dot");
          if (d) d.className = e.is_error ? "dot err" : "dot ok";
          const isEdit = !!wrap.querySelector(".diff-add, .diff-del");
          if (!isEdit || e.is_error) {
            const body = collapsible(e.content, e.is_error ? "tool-body mono err" : "tool-body mono");
            if (body) wrap.appendChild(body);
          }
          return null;
        }
        return collapsible(e.content);
      }
      case "subagent": {
        const first = e.prompt.split("\n")[0];
        return h("div", { class: "tool" },
          h("div", { class: "tool-head" }, dot(e.ok ? "ok" : "err"), h("span", { class: "tool-name" }, "Subagent"),
            h("span", { class: "tool-sum mono ellipsis", title: first }, `${e.model} · ${duration(e.elapsed_ms)} · ${first}`)),
          collapsible(e.output));
      }
      case "notice":
        if (e.level === "attach") return h("div", { class: "notice dim t-small" }, `Attached ${e.text.split("\n").join(" · ")}`);
        return h("div", { class: `notice ${e.level}`, dir: "auto" }, e.text);
      case "clarify":
        return h("div", { class: "clarify" },
          h("div", { class: "bold" }, "A few questions first"),
          h("div", { class: "dim" }, "For the best result, answer these, or run it as it is."),
          h("ul", null, e.questions.map((q) => h("li", { dir: "auto" }, q))),
          h("div", { class: "row-flex" },
            button("Answer in prompt", { kind: "primary", onclick: () => this.answer(e.prompt, e.questions) }),
            button("Run as is", { onclick: () => this.runAnyway(e.prompt) })));
      case "turn_done": {
        const parts = [];
        if (e.account) parts.push(e.account);
        if (e.input_tokens || e.output_tokens) parts.push(`${kfmt(e.input_tokens)} in · ${kfmt(e.output_tokens)} out`);
        return parts.length ? h("div", { class: "turn-done" }, parts.join(" · ")) : null;
      }
    }
  }

  private scroll(force = false) {
    const t = this.transcript;
    const near = t.scrollHeight - t.scrollTop - t.clientHeight < 160;
    if (force || near) t.scrollTop = t.scrollHeight;
  }

  onEvent(e: UiEvent) {
    if (e.type === "sessions") {
      this.refreshSoon();
      return;
    }
    // Any session starting or stopping changes its icon in the list.
    if (e.type === "busy") this.refreshSoon();
    if (e.type === "reload") {
      if (e.session_id === this.session?.id) this.open(e.session_id);
      return;
    }
    if (e.type === "trust") {
      this.renderTrust();
      return;
    }
    if (!("session_id" in e) || e.session_id !== this.session?.id) return;
    switch (e.type) {
      case "entry":
        this.session!.entries.push(e.entry);
        this.appendEntry(e.entry);
        break;
      case "delta":
        if (!this.live) {
          this.live = markdown("msg-ai", "");
          this.thread.appendChild(this.live);
        }
        this.liveText += e.text;
        this.live.innerHTML = renderMarkdown(this.liveText);
        this.scroll();
        break;
      case "thinking_delta": {
        if (!this.liveThink) {
          this.liveThink = liveThinkingEl();
          this.thread.appendChild(this.liveThink);
        }
        const body = this.liveThink.querySelector(".thinking-body")!;
        body.textContent = (body.textContent ?? "") + e.text;
        this.scroll();
        break;
      }
      case "tasks":
        this.session!.tasks = e.tasks;
        this.renderTasks(e.tasks);
        break;
      case "queue":
        this.queueBar.render(e.items);
        // The focused window takes them; others leave them for when they're looked at.
        if (e.returned && document.hasFocus()) this.takeReturned();
        break;
      case "busy":
        this.busy = e.busy;
        if (!e.busy) this.stopping = false;
        if (!e.busy && this.live) {
          // Keep streamed text that never got a final block (e.g. a stopped turn).
          this.live = null;
          this.liveText = "";
        }
        if (!e.busy && this.liveThink) {
          // A stopped turn's partial thinking stays, folded like a finished block.
          finishThinking(this.liveThink, this.liveThink.querySelector(".thinking-body")?.textContent ?? "");
          this.liveThink = null;
        }
        if (!e.busy) {
          markSeen(e.session_id);
          this.claudeCommands = null; // a run may have offered new ones
          // The engine updates context size during the turn; pick it up for the status bar.
          const id = e.session_id;
          api.getSession(id).then((s) => {
            if (this.session?.id !== id) return;
            this.session.context_tokens = s.context_tokens;
            store.notify();
          }).catch(() => {});
        }
        this.renderChrome();
        break;
    }
  }

  private autosize() {
    this.input.style.height = "auto";
    this.input.style.height = Math.min(240, this.input.scrollHeight) + "px";
  }

  /** Puts a prompt (and files) back at the front of its session's draft, open or not. */
  private giveBack(id: string, text: string, attachments: string[] = []) {
    if (this.session?.id !== id) return this.drafts.add(id, { text, attachments });
    this.attachments.add(attachments);
    this.input.value = [text, this.input.value.trim()].filter(Boolean).join("\n\n");
    this.autosize();
  }

  /** Prompts taken off the queue unrun (a stop, an error, a question) go back in the prompt box. */
  async takeReturned() {
    const id = this.session?.id;
    if (!id) return;
    const prompts = await api.takeReturned(id).catch(() => []);
    if (!prompts.length) return;
    this.giveBack(id, prompts.join("\n\n"));
    toast(`${prompts.length} queued prompt${prompts.length === 1 ? "" : "s"} put back in the prompt box`, "dim");
  }

  private onKey(e: KeyboardEvent) {
    if (this.slashMenu.key(e)) return;
    // ⇧tab (cycle mode) is handled by the global key handler in main.ts.
    if (e.key === "Tab" && e.shiftKey) return;
    if (e.key === "Escape") {
      // Handled here so it works whatever the global handler thinks is showing.
      e.preventDefault();
      e.stopPropagation();
      this.stop();
      return;
    }
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      this.submit();
      return;
    }
    if (e.key === "ArrowUp" && !this.input.value.includes("\n") && this.input.selectionStart === 0 && this.history.length) {
      e.preventDefault();
      this.histPos = Math.min(this.history.length - 1, this.histPos + 1);
      this.input.value = this.history[this.history.length - 1 - this.histPos];
      return;
    }
    if (e.key === "ArrowDown" && this.histPos >= 0 && !this.input.value.includes("\n")) {
      e.preventDefault();
      this.histPos -= 1;
      this.input.value = this.histPos >= 0 ? this.history[this.history.length - 1 - this.histPos] : "";
    }
  }

  private answer(prompt: string, questions: string[]) {
    // For design-tab prompts, answer against the request rather than the whole brief.
    const req = designRequest(prompt);
    const base = req !== null ? `On the routee design canvas: ${req}` : prompt;
    this.input.value = `${base}\n\n${questions.map((q) => `${q}\n→ `).join("\n")}`;
    this.autosize();
    this.input.focus();
  }

  private async runAnyway(prompt: string) {
    if (!this.session || this.busy) return;
    // Overrides are read from the request inside a design brief, so /go goes there.
    const text = designRequest(prompt) !== null ? prompt.replace("\nRequest:\n", "\nRequest:\n!go ") : `/go ${prompt}`;
    await api.sendPrompt(this.session.id, text, store.mode).catch((err) => toast(String(err), "err"));
  }

  /** Sends a prompt from another view (design tab) into the current session. */
  async sendFrom(prompt: string, mode = store.mode) {
    if (!this.session) {
      toast("Open a session first", "err");
      return false;
    }
    if (this.busy) {
      toast("This session is busy", "err");
      return false;
    }
    await api.sendPrompt(this.session.id, prompt, mode);
    return true;
  }

  get current() {
    return this.session;
  }

  /** Stops the open session's turn. Asks the engine even if this window thinks nothing runs:
   * another window may have started it, and the engine ignores a stop with nothing running. */
  stop() {
    if (!this.session) return;
    if (this.busy) {
      this.stopping = true;
      this.renderChrome();
    }
    api.stopTurn(this.session.id).catch((err) => toast(String(err), "err"));
  }

  private async submit() {
    const text = this.input.value.trim();
    if (!text) return;
    const from = this.session?.id;
    if (await this.slash(text)) {
      // /new and /clear move to another session: the command mustn't stay behind as a draft.
      if (from && from !== this.session?.id) this.drafts.clearText(from);
      else this.input.value = "";
      return;
    }
    if (!this.session) {
      // A prompt typed before there was a session starts one, the way the new button does.
      await this.newSession();
      if (!this.session) return;
    }
    if (!this.session.cwd && !(await this.pickFolder())) return;
    if (!this.session) return;
    this.history.push(text);
    this.history = this.history.slice(-200);
    localStorage.setItem("routee.history", JSON.stringify(this.history));
    this.histPos = -1;
    this.input.value = "";
    this.autosize();
    const attachments = this.attachments.take();
    const id = this.session.id;
    try {
      // While a turn runs, the engine queues the prompt and runs it next.
      if (await api.sendPrompt(id, text, store.mode, { ...this.picker.value, attachments })) toast("Queued · runs when this turn ends", "dim");
    } catch (err) {
      // The prompt wasn't taken: give it back, in front of anything typed since.
      this.giveBack(id, text, attachments);
      toast(String(err), "err");
    }
  }

  /** routee's own slash commands. Anything else passes through to Claude. */
  private async slash(text: string): Promise<boolean> {
    if (!text.startsWith("/")) return false;
    const [cmd] = text.slice(1).split(/\s+/);
    const views: Record<string, string> = { accounts: "accounts", router: "router", mcp: "extensions", skills: "extensions", theme: "themes", themes: "themes", design: "design" };
    if (views[cmd]) {
      this.nav(views[cmd]);
      return true;
    }
    switch (cmd) {
      case "new":
        await this.newSession();
        return true;
      case "folder":
        if (!this.session) await this.newSession();
        await this.pickFolder();
        return true;
      case "clear":
        if (this.session) await this.newSession(this.session.cwd);
        return true;
      case "stop":
        this.stop();
        return true;
      case "window":
        await api.newWindow().catch((err) => toast(String(err), "err"));
        return true;
      case "mode": {
        const want = text.split(/\s+/)[1];
        const m = MODES.find((x) => x.id === want || x.label === want);
        if (m) store.setMode(m.id);
        else store.cycleMode();
        return true;
      }
      case "delete":
        await this.remove();
        return true;
      case "help":
        this.appendEntry({
          kind: "notice",
          level: "dim",
          text: "/new · /folder · /clear · /stop · /mode <manual|accept-edits|plan|auto> · /delete · /window · /accounts · /router · /mcp · /skills · /theme · /design\nPrefix a prompt with a model alias (/opus /deepseek …), a level (/light … /frontier), an effort (/low … /max), /free, or /go to skip the clarify step.\nOther /commands (e.g. /compact) go to Claude Code. Type / to see them all.\nPrompts sent while a turn runs wait in a queue and run in order; esc stops the turn and puts them back.",
        });
        return true;
    }
    return false;
  }
}
