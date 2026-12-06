// The main work view: sessions, tasks and accounts on the left; transcript and prompt on the right.
import { ask, open } from "@tauri-apps/plugin-dialog";
import { api, type Entry, type Session, type SessionSummary, type Task, type UiEvent } from "../api";
import { ago, bar, box, clear, h, kfmt, span, toast } from "../dom";
import { MODES, store } from "../state";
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
  const body = h("div", { class: "tool-body" });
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

function collapsible(text: string, cls = "tool-body") {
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
          openState ? "▴ less" : `▾ ${lines.length - 2} more lines`)),
    );
  };
  render();
  return body;
}

export class SessionView {
  el: HTMLElement;
  private sideSessions = h("div", { style: { display: "flex", flexDirection: "column", maxHeight: "40vh", overflow: "auto" } });
  private sideTasks = h("div", { style: { display: "flex", flexDirection: "column" } });
  private sideAccounts = h("div", { style: { display: "flex", flexDirection: "column" } });
  private transcript = h("div", { class: "transcript", "aria-live": "polite" });
  private folderBar = h("div", { class: "folder-bar" });
  private trustBar = h("div", { class: "trust-bar" });
  private input = h("textarea", {
    class: "prompt-input",
    id: "prompt",
    rows: 1,
    placeholder: "ask · / for commands and overrides (/opus /free /high /go)",
    "aria-label": "Prompt",
  }) as HTMLTextAreaElement;
  private modeBtn = h("button", { class: "mode-btn", type: "button", title: "Shift+Tab cycles the permission mode" });
  private routeHint = span("dim");
  private busyEl = span("spin");
  private picker = new ModelPicker("routee.code", () => true);
  private slashMenu: SlashMenu;
  private queueBar = new QueueBar((i) => this.session && api.unqueuePrompt(this.session.id, i));
  private attachments = new Attachments();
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

  constructor(private nav: (view: string) => void) {
    this.modeBtn.addEventListener("click", () => store.cycleMode());
    this.input.addEventListener("keydown", (e) => this.onKey(e));
    this.input.addEventListener("input", () => this.autosize());
    this.slashMenu = new SlashMenu(this.input, () => this.commands());

    const sidebar = h("aside", { class: "sidebar" },
      box(h("span", null, "sessions ", h("button", { class: "link", onclick: () => this.newSession(), title: "Ctrl+N" }, "+ new")), null, this.sideSessions),
      box("tasks", null, this.sideTasks),
      box("accounts", null, this.sideAccounts),
    );
    const composer = h("div", { class: "composer" },
      this.queueBar.el,
      this.attachments.el,
      box("prompt", { class: "prompt-box" }, this.slashMenu.el, this.input),
      h("div", { class: "row" }, this.modeBtn, this.picker.model, this.picker.effort, thinkingButton(), this.attachments.button, this.routeHint, this.busyEl, span("spacer"),
        span("dim", "enter send (queues while busy) · / commands · ⇧tab mode · ^k palette · esc stop")),
    );
    this.el = h("div", { class: "session" }, sidebar, h("div", { class: "chat" }, this.folderBar, this.trustBar, this.transcript, composer));
    store.on(() => {
      this.picker.render();
      this.picker.render();
    this.renderChrome();
    });
  }

  async show() {
    await this.refreshSessions();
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
    clear(this.sideSessions);
    if (!this.sessions.length) this.sideSessions.appendChild(span("dim", "no sessions yet"));
    for (const s of this.sessions.slice(0, 30)) {
      const cur = s.id === this.session?.id;
      if (cur && s.status !== "running" && s.status !== "waiting") markSeen(s.id);
      this.sideSessions.appendChild(
        h("button", { class: "sess-item", "aria-current": cur ? "true" : "false", onclick: () => this.open(s.id), title: s.cwd || "no folder yet" },
          span(cur ? "acc" : "dim", cur ? "▸" : " "), statusIcon(s, cur), span("t", s.title), span("dim", ago(s.updated))),
      );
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

  async open(id: string) {
    try {
      this.session = await api.getSession(id);
    } catch (e) {
      toast(String(e), "err");
      return;
    }
    store.setSession(id);
    this.busy = await api.isBusy(id);
    this.stopping = false;
    this.queueBar.render(await api.queuedPrompts(id).catch(() => []));
    this.takeReturned();
    await this.renderTrust();
    this.renderTranscript();
    this.renderTasks(this.session.tasks);
    await this.refreshSessions();
    this.renderChrome();
  }

  /** A new session starts without a folder; pick one from the session itself. */
  async newSession(cwd?: string) {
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

  /** The folder row above the transcript: shows the folder and lets the user choose or change it. */
  private renderFolder() {
    clear(this.folderBar);
    const s = this.session;
    if (!s) return;
    const cwd = s.cwd;
    if (!cwd) {
      this.folderBar.appendChild(
        h("div", { class: "row" },
          span("dim", "folder"),
          span("warn", "not chosen"),
          h("button", { class: "btn primary", onclick: () => this.pickFolder() }, "choose folder"),
          span("dim", "or send a prompt and pick one")),
      );
      return;
    }
    const name = cwd.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || cwd;
    this.folderBar.appendChild(
      h("div", { class: "row", title: cwd },
        span("dim", "folder"),
        h("button", { class: "link", onclick: () => this.pickFolder() }, name),
        span("dim path", cwd),
        h("button", { class: "link", onclick: () => this.pickFolder() }, "change")),
    );
  }

  /** Untrusted folders get a banner explaining the read-only limits, with a way to trust them. */
  private async renderTrust() {
    clear(this.trustBar);
    const cwd = this.session?.cwd;
    if (!cwd) return;
    let t;
    try {
      t = await api.folderTrust(cwd);
    } catch {
      return;
    }
    if (cwd !== this.session?.cwd) return;
    if (t.trusted) {
      const via = t.by && t.by !== cwd ? ` (via ${t.by})` : "";
      this.trustBar.appendChild(
        h("div", { class: "row dim" }, span("ok", "✓ trusted folder"), via,
          h("button", { class: "link", onclick: () => this.untrust(cwd, t!.by) }, "revoke")),
      );
      return;
    }
    this.trustBar.appendChild(
      box("untrusted folder · read-only", { class: "focus" },
        h("div", null,
          "routee hasn't been told to trust this folder, so every turn runs in plan mode: models can read and plan, ",
          "but nothing edits files or runs commands, and the folder's own hooks, MCP servers, plugins and ",
          "AGENTS.md / CLAUDE.md instructions are not loaded. Codex and the opencode CLI are skipped here."),
        h("div", { class: "dim" }, "Only trust folders whose contents you trust: a repo can carry settings that run code as soon as an agent starts in it."),
        h("div", { class: "row" },
          h("button", { class: "btn primary", onclick: () => this.trust(cwd) }, "trust this folder…"))),
    );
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
      toast(`trusted ${stored}`, "ok");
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
      toast("trust revoked: new turns here run read-only", "ok");
    } catch (e) {
      toast(String(e), "err");
    }
    await this.renderTrust();
  }

  private renderEmpty() {
    clear(this.transcript);
    clear(this.folderBar);
    clear(this.trustBar);
    this.renderTasks([]);
    const t = store.tools;
    this.transcript.appendChild(
      h("div", { class: "empty" },
        h("div", { class: "acc bold" }, "routee"),
        h("div", null, "Start a session, then choose the project folder it works in. You can also type a prompt and pick a folder first."),
        h("div", null, h("button", { class: "btn primary", onclick: () => this.newSession() }, "new session  ^n")),
        t && !t.claude_path ? h("div", { class: "err" }, "Claude Code CLI not found. Install it, or set its path under accounts.") : null,
        t && !t.opencode_path ? h("div", { class: "dim" }, "opencode not found: free models, the judge and subagents are off until it is installed.") : null,
      ),
    );
  }

  private renderChrome() {
    const m = MODES.find((x) => x.id === store.mode)!;
    this.modeBtn.textContent = `${m.icon} ${m.label}`;
    this.modeBtn.style.color = m.colour;
    this.busyEl.textContent = !this.busy ? "" : this.stopping ? "● stopping…" : "● working · esc to stop";
    this.renderFolder();
    clear(this.sideAccounts);
    for (const a of store.accounts) {
      const limited = !!a.limited_until;
      const pct = a.pct ?? 0;
      this.sideAccounts.appendChild(
        h("div", null,
          span(limited ? "err" : a.active ? "acc" : "", (a.active ? "▸ " : "  ") + a.account.name), " ",
          span(limited ? "err" : pct > 80 ? "warn" : "ok", bar(limited ? 100 : pct)), " ",
          span("dim", limited ? "limit" : a.pct !== null ? `${pct}%` : kfmt(a.window_tokens))),
      );
    }
    const oc = store.tools?.opencode_path;
    this.sideAccounts.appendChild(h("div", null, span("", "  opencode "), span("dim", oc ? "free · ready" : "not installed")));
  }

  private renderTasks(tasks: Task[]) {
    clear(this.sideTasks);
    if (!tasks.length) this.sideTasks.appendChild(span("dim", "none yet"));
    for (const t of tasks) {
      const [mark, cls] = t.status === "completed" ? ["[x]", "ok"] : t.status === "in_progress" ? ["[~]", "acc"] : ["[ ]", ""];
      this.sideTasks.appendChild(h("div", { class: cls }, `${mark} ${t.content}`));
    }
  }

  private renderTranscript() {
    clear(this.transcript);
    this.toolEls.clear();
    this.live = null;
    this.liveText = "";
    this.liveThink = null;
    if (!this.session) return this.renderEmpty();
    if (this.session.cwd) this.transcript.appendChild(h("div", { class: "dim" }, this.session.cwd));
    const marks = new Set((this.session.checkpoints ?? []).map((c) => c.entry));
    this.session.entries.forEach((e, i) => {
      this.appendEntry(e, false);
      if (e.kind === "user" && marks.has(i)) this.transcript.appendChild(this.rewindEl(i));
    });
    this.scroll(true);
  }

  /** A link under a prompt that puts the project's files back as they were before it. */
  private rewindEl(entry: number): HTMLElement {
    return h("div", { class: "dim" },
      h("button", { class: "btn", title: "put the files back as they were before this prompt", onclick: () => this.rewind(entry) }, "↶ rewind files to before this"));
  }

  private async rewind(entry: number) {
    if (!this.session) return;
    const ok = await ask(
      "Put the project's files back as they were before this prompt? " +
        "Edits made since are undone and files added since are removed. The conversation stays as it is, " +
        "and a checkpoint of the files as they are now is saved first, so you can undo the rewind. " +
        "Secret files (.env, *.pem, *.key) are never touched.",
      { title: "Rewind files", kind: "warning", okLabel: "Rewind", cancelLabel: "Cancel" },
    );
    if (!ok) return;
    try {
      toast(await api.rewindSession(this.session.id, entry), "ok");
      this.session = await api.getSession(this.session.id);
      this.renderTranscript();
    } catch (e) {
      toast(String(e), "err");
    }
  }

  private appendEntry(e: Entry, scroll = true) {
    const el = this.entryEl(e);
    if (el) this.transcript.appendChild(el);
    if (scroll) this.scroll();
  }

  private entryEl(e: Entry): HTMLElement | null {
    switch (e.kind) {
      case "user": {
        // Design-tab prompts carry a long brief; show only what the user asked.
        const req = designRequest(e.text);
        return req !== null
          ? h("div", { class: "msg-user" }, span("acc2", "design · "), req)
          : h("div", { class: "msg-user" }, e.text);
      }
      case "route": {
        const d = e.decision;
        const src = d.source === "judge" ? `judge ${store.config.router.judge_model.split("/").pop()}` : d.source;
        this.routeHint.textContent = `${d.alias} · ${d.effort}`;
        return h("div", { class: "msg-route" },
          "◆ router  ", span("dim", `${src} · ${d.level} →`), ` ${d.alias} `, d.free ? span("ok", "free ") : null,
          span("dim", "· effort"), ` ${d.effort} `,
          e.account ? [span("dim", "· acct"), ` ${e.account} `] : null,
          span("dim", `· ${d.why}${d.elapsed_ms ? ` · ${(d.elapsed_ms / 1000).toFixed(1)}s` : ""}`));
      }
      case "assistant":
        if (this.live) {
          this.live.remove();
          this.live = null;
          this.liveText = "";
        }
        return h("div", { class: "msg-ai" }, e.text);
      case "thinking": {
        const done = thinkingEl(e.text);
        if (this.liveThink?.dataset.touched === "open") done.setAttribute("open", "");
        this.liveThink?.remove();
        this.liveThink = null;
        return done;
      }
      case "tool_use": {
        if (e.name === "TodoWrite") return null;
        const isEdit = ["Edit", "MultiEdit", "Write"].includes(e.name);
        const c = isEdit ? countDiff(e.input) : null;
        const dot = span("dot run", "●");
        const wrap = h("div", { class: "tool" },
          h("div", { class: "tool-head" }, dot, span(e.subagent ? "dim" : "", toolLabel(e.name)),
            span("dim", toolSummary(e.name, e.input)),
            c && (c.add || c.del) ? [span("ok", `+${c.add}`), c.del ? span("err", `−${c.del}`) : null] : null),
          isEdit ? diffLines(e.input) : null);
        this.toolEls.set(e.id, wrap);
        return wrap;
      }
      case "tool_result": {
        const wrap = this.toolEls.get(e.tool_use_id);
        if (wrap) {
          const dot = wrap.querySelector(".dot");
          if (dot) dot.className = e.is_error ? "dot bad" : "dot";
          const isEdit = !!wrap.querySelector(".diff-add, .diff-del");
          if (!isEdit || e.is_error) {
            const body = collapsible(e.content, e.is_error ? "tool-body err" : "tool-body");
            if (body) wrap.appendChild(body);
          }
          return null;
        }
        return collapsible(e.content);
      }
      case "subagent":
        return h("div", { class: "tool" },
          h("div", { class: "tool-head" }, span("acc2", "◇"), "subagent", span("dim", e.model),
            span(e.ok ? "ok" : "err", e.ok ? "done" : "failed"), span("dim", `${(e.elapsed_ms / 1000).toFixed(0)}s · "${e.prompt.split("\n")[0].slice(0, 80)}"`)),
          collapsible(e.output));
      case "notice":
        if (e.level === "attach") return h("div", { class: "notice attach" }, `+ attached ${e.text.split("\n").join(" · ")}`);
        return h("div", { class: `notice ${e.level}` }, e.level === "warn" ? `⚠ ${e.text}` : e.text);
      case "clarify":
        return box("needs more context", { class: "focus" },
          h("div", { class: "dim" }, "For the best result, answer these first (or run as is):"),
          e.questions.map((q) => h("div", null, "? ", q)),
          h("div", { class: "row", style: { marginTop: "6px" } },
            h("button", { class: "btn primary", onclick: () => this.answer(e.prompt, e.questions) }, "answer in prompt"),
            h("button", { class: "btn", onclick: () => this.runAnyway(e.prompt) }, "run as is")));
      case "turn_done": {
        const parts = [];
        if (e.account) parts.push(e.account);
        if (e.input_tokens || e.output_tokens) parts.push(`${kfmt(e.input_tokens)} in · ${kfmt(e.output_tokens)} out`);
        return parts.length ? h("div", { class: "dim" }, `─ ${parts.join(" · ")}`) : null;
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
          this.live = h("div", { class: "msg-ai" });
          this.transcript.appendChild(this.live);
        }
        this.liveText += e.text;
        this.live.textContent = this.liveText;
        this.scroll();
        break;
      case "thinking_delta": {
        if (!this.liveThink) {
          this.liveThink = liveThinkingEl();
          this.transcript.appendChild(this.liveThink);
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

  /** Prompts taken off the queue unrun (a stop, an error, a question) go back in the prompt box. */
  async takeReturned() {
    if (!this.session) return;
    const prompts = await api.takeReturned(this.session.id).catch(() => []);
    if (!prompts.length) return;
    const now = this.input.value.trim();
    this.input.value = [...prompts, ...(now ? [now] : [])].join("\n\n");
    this.autosize();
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
      toast("open a session first", "err");
      return false;
    }
    if (this.busy) {
      toast("session is busy", "err");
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
    if (await this.slash(text)) {
      this.input.value = "";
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
    try {
      // While a turn runs, the engine queues the prompt and runs it next.
      if (await api.sendPrompt(this.session.id, text, store.mode, { ...this.picker.value, attachments })) toast("queued · runs when this turn ends", "dim");
    } catch (err) {
      this.attachments.add(attachments);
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
      case "delete": {
        // The session the dialog names, even if another one is open by the time it's answered.
        const session = this.session;
        if (session && (await ask(`Delete session "${session.title}"? Its routee transcript is removed.`, { title: "Delete session", kind: "warning" }))) {
          await api.deleteSession(session.id);
          if (this.session?.id === session.id) {
            this.session = null;
            store.setSession(null);
          }
          await this.show();
        }
        return true;
      }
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
