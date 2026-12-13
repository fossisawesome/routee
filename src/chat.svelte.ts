// The chat view's state and everything it does. views/Chat.svelte draws it.
import { pickFolder } from "./pick";
import { confirm } from "./confirm";
import { flushSync, mount, unmount } from "svelte";
import { api, type Entry, type RouteRule, type Session, type SessionSummary, type Task, type UiEvent } from "./api";
import { type Artifact, type Block, fileArtifact, versionsOf } from "./artifacts";
import { SideChat } from "./side-chat.svelte";
import { markSeen } from "./chat-status";
import { isLatestResult } from "./results";
import RewindDialog from "./components/RewindDialog.svelte";
import type { AttachHandle, FolderHandle, FolderSource, PickerHandle, QueueHandle, SlashHandle, SlashItem } from "./composer-types";
import { Drafts } from "./drafts";
import { withQuote } from "./reply";
import { kfmt } from "./format";
import { layer } from "./modal";
import { recentFolders, showContext, type SettingsPage } from "./projects";
import { RoutePreview } from "./route-preview";
import { MODES, sessionKey, store } from "./state.svelte";
import { toast } from "./toasts.svelte";
import { designRequest } from "./tools";
import { Transcript } from "./transcript.svelte";
import Chat from "./views/Chat.svelte";

/** routee's own session commands, for the "/" menu (anything else goes to Claude Code). */
const ROUTEE_COMMANDS: SlashItem[] = [
  { name: "new", hint: "new chat" },
  { name: "folder", hint: "choose the project folder" },
  { name: "clear", hint: "new chat in the same folder" },
  { name: "stop", hint: "stop the running turn" },
  { name: "mode", hint: "manual · accept-edits · plan · auto" },
  { name: "delete", hint: "delete this chat" },
  { name: "btw", hint: "ask on the side, without touching this chat" },
  { name: "preview", hint: "show a dev server beside the chat" },
  { name: "window", hint: "open another routee window" },
  { name: "accounts", hint: "settings: accounts" },
  { name: "router", hint: "settings: models" },
  { name: "mcp", hint: "settings: tools" },
  { name: "skills", hint: "settings: tools" },
  { name: "theme", hint: "settings: appearance" },
  { name: "design", hint: "go to the design canvas" },
  { name: "help", hint: "what you can type here" },
];

/** Slash commands that go somewhere else. */
const GO = new Map<string, SettingsPage | "design">([
  ["accounts", "accounts"], ["router", "models"], ["mcp", "tools"], ["skills", "tools"], ["theme", "appearance"], ["themes", "appearance"], ["design", "design"],
]);

type Nav = (to: SettingsPage | "design") => void;
type OnList = (list: SessionSummary[], current: string | null) => void;

/** The header as last drawn. It holds still while the chat's name is being typed. */
interface Head {
  session: { id: string; title: string; cwd: string; route_rule: RouteRule | null } | null;
  trust: { by: string | null } | null;
  busy: boolean;
  stopping: boolean;
}

export class SessionView {
  el: HTMLElement;
  log = new Transcript();

  head = $state.raw<Head>({ session: null, trust: null, busy: false, stopping: false });
  /** The chat whose name is being typed. */
  renaming = $state.raw<Session | null>(null);
  tasks = $state.raw<Task[]>([]);
  /** The folder the "isn't trusted" notice is about, and whether its details are open. */
  untrusted = $state<string | null>(null);
  details = $state(false);
  /** The changes panel: open or not (remembered), and a count that asks it to read again. */
  changes = $state(localStorage.getItem("routee.changes") === "open");
  changed = $state(0);
  readonly side = new SideChat();
  artifact = $state.raw<Artifact | null>(null);
  preview = $state(false);
  finding = $state(false);
  findBar?: { focus(): void };
  context = $state("");

  // Filled in by Chat.svelte as it is drawn.
  input = $state<HTMLTextAreaElement>(undefined!);
  /** Whether the prompt box has text: decides if the send button shows stop while a turn runs. */
  typed = $state(false);
  /** What the router would pick for the draft ("Estimate: Opus · high · ~$0.012"); empty when there is none. */
  routeEstimate = $state("");
  private routePreview = new RoutePreview((a) => api.routeEstimate(a.text, a.mode, a.sessionId, a.model, a.effort), (label) => (this.routeEstimate = label));
  scroller!: HTMLElement;
  sentinel!: HTMLElement;
  thread!: HTMLElement;
  titleBox!: HTMLInputElement;
  folder!: FolderHandle;
  picker!: PickerHandle;
  slashMenu!: SlashHandle;
  queueBar!: QueueHandle;
  attachments!: AttachHandle;

  folderSource: FolderSource = {
    current: () => this.session?.cwd ?? "",
    recent: () => recentFolders(this.sessions, Infinity),
    pick: (cwd: string) => this.setFolder(cwd, true, this.session?.id),
    browse: () => this.pickFolder(),
    scratch: () => this.scratch(),
  };

  private nav: Nav;
  private onList: OnList;
  private drafts = new Drafts();
  private swapping = false;
  /** Counts moves to another session, so a slower, older one can't win. */
  private switches = 0;
  private session: Session | null = null;
  private sessions: SessionSummary[] = [];
  private busy = false;
  private stopping = false;
  private refreshTimer: number | undefined;
  private claudeCommands: string[] | null = null;
  private history: string[] = JSON.parse(localStorage.getItem("routee.history") ?? "[]");
  private histPos = -1;
  private trusted: { cwd: string; by: string | null } | null = null;

  constructor(nav: Nav, onList: OnList) {
    this.nav = nav;
    this.onList = onList;
    this.el = document.createElement("div");
    this.el.className = "chat";
    mount(Chat, { target: this.el, props: { view: this } });
    flushSync();
    this.input.addEventListener("keydown", (e) => this.onKey(e));
    this.input.addEventListener("input", () => this.autosize());
    // What was typed with no chat open, last time.
    const left = this.drafts.load("");
    this.input.value = left.text;
    this.typed = left.text.trim() !== "";
    this.attachments.add(left.attachments);
    // A link in a message opens in the browser; followed here it would replace the app.
    const follow = (e: MouseEvent) => {
      const a = (e.target as Element).closest("a[href]");
      // auxclick is also the right and side buttons, which don't follow links.
      if (!a || e.button > 1) return;
      e.preventDefault();
      api.openLink(a.getAttribute("href")!).catch((err) => toast(String(err), "err"));
    };
    this.thread.addEventListener("click", follow);
    this.thread.addEventListener("auxclick", follow);
    // Older entries load as the top of the transcript scrolls into view.
    new IntersectionObserver((es) => {
      if (es.some((x) => x.isIntersecting)) this.showEarlier();
    }, { root: this.scroller, rootMargin: "400px 0px 0px 0px" }).observe(this.sentinel);
    store.on(() => {
      this.picker.render();
      this.renderChrome();
    });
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

  /** Reply to selected transcript text: quotes it in the prompt box. */
  quote(selected: string) {
    this.input.value = withQuote(this.input.value, selected);
    this.autosize();
    this.input.focus();
    this.input.setSelectionRange(this.input.value.length, this.input.value.length);
  }

  async refreshSessions() {
    this.sessions = await api.listSessions();
    this.onList(this.sessions, this.session?.id ?? store.currentSession);
    // The header's name follows a rename (here or in another window) and the first prompt's title.
    const mine = this.sessions.find((s) => s.id === this.session?.id);
    if (mine && mine.title !== this.session!.title) {
      this.session!.title = mine.title;
      this.renderHead();
    }
    // Deleted elsewhere (the phone). Asked again, since a list read just before a new chat was
    // made lacks it too.
    const open = this.session;
    if (open && !mine && (await api.getSession(open.id).then(() => false, () => true)) && this.session === open) {
      this.session = null;
      this.input.value = "";
      this.typed = false;
      this.attachments.take();
      this.drafts.drop(open.id);
      store.setSession(null);
      await this.show();
    }
  }

  /** Refreshes the session list soon, once, however many events ask for it. */
  refreshSoon() {
    clearTimeout(this.refreshTimer);
    this.refreshTimer = window.setTimeout(() => this.refreshSessions(), 150);
  }

  /** What the "/" menu offers: routee's own commands, then Claude Code's (from its last run). */
  async commands(): Promise<SlashItem[]> {
    if (this.claudeCommands === null) this.claudeCommands = await api.claudeCommands().catch(() => null);
    const own = new Set(ROUTEE_COMMANDS.map((c) => c.name));
    const taken = new Set([...own, ...this.picker.overrides().map((c) => c.name)]);
    return [
      ...ROUTEE_COMMANDS,
      ...this.picker.overrides(),
      ...(this.claudeCommands ?? []).filter((c) => !taken.has(c)).map((name) => ({ name, hint: "Claude Code" })),
    ];
  }

  /** Files dropped on the window while this view is showing. */
  attach(paths: string[]) {
    this.attachments.add(paths);
    this.input.focus();
  }

  unqueue(i: number) {
    if (this.session) api.unqueuePrompt(this.session.id, i);
  }

  /** Puts the open session's unsent prompt and files away and brings out the next one's. */
  private swapDraft(to: string) {
    const from = this.session?.id;
    if (from === to) return;
    // Nothing is saved while the box moves from one session to the other.
    this.swapping = true;
    const d = this.drafts.swap(from, to, { text: this.input.value, attachments: this.attachments.take() });
    this.input.value = d.text;
    this.attachments.add(d.attachments);
    this.slashMenu.close();
    this.histPos = -1;
    this.autosize();
    this.swapping = false;
  }

  /** Stores what's in the prompt box, so it outlives the window. */
  saveDraft() {
    if (this.swapping) return;
    this.drafts.keep(this.session?.id ?? "", { text: this.input.value, attachments: this.attachments.list() });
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

  /** Chooses a folder with the system dialog. */
  private async pickFolder(): Promise<boolean> {
    const id = this.session?.id;
    const picked = await pickFolder({
      title: "Choose a project folder",
      start: this.session?.cwd || store.config.default_cwd || undefined,
    });
    if (!picked) return false;
    return this.setFolder(picked, true, id);
  }

  /** Gives the chat a scratch folder. Returns false if that didn't happen. */
  private async scratch(): Promise<boolean> {
    const id = this.session?.id;
    // The engine won't move a running chat, and the new folder would be left behind, trusted.
    if (this.busy) {
      toast("Stop the running turn first", "err");
      return false;
    }
    try {
      // Not remembered as the folder to start browsing from: it's a one-off.
      return await this.setFolder(await api.newScratchFolder(), false, id);
    } catch (e) {
      toast(String(e), "err");
      return false;
    }
  }

  /** Puts a chat in a folder, starting one there if there was none. `id` is the chat that was open
   * when the folder was asked for: making or picking one takes a while. */
  private async setFolder(cwd: string, remember: boolean, id: string | undefined): Promise<boolean> {
    try {
      const s = id ? await api.setSessionCwd(id, cwd) : await api.newSession(cwd);
      if (remember) await store.saveConfig((c) => (c.default_cwd = cwd));
      if (this.session?.id === id) await this.open(s.id);
      else await this.refreshSessions();
    } catch (e) {
      toast(String(e), "err");
      return false;
    }
    this.input.focus();
    return true;
  }

  /** The bar above the transcript: name, folder, trust, and turn state. */
  private renderHead() {
    // A rename in progress keeps its box: turn events redraw this bar all the time.
    if (this.renaming) return;
    const s = this.session;
    const t = this.trusted;
    this.head = {
      session: s ? { id: s.id, title: s.title, cwd: s.cwd, route_rule: s.route_rule ?? null } : null,
      trust: s?.cwd && t?.cwd === s.cwd ? { by: t.by } : null,
      busy: this.busy,
      stopping: this.stopping,
    };
  }

  /** Turns the name in the header into a box. Enter or leaving it saves; Esc doesn't. */
  rename() {
    const s = this.session;
    if (!s || this.renaming) return;
    this.renaming = s;
    flushSync();
    const box = this.titleBox;
    const done = async (save: boolean) => {
      if (!this.renaming) return;
      this.renaming = null;
      const title = box.value.trim();
      this.renderHead();
      flushSync();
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
    box.focus();
    box.select();
  }

  /** Deletes a session (the open one unless told otherwise), after asking. */
  async remove(id = this.session?.id) {
    // The session the dialog names, even if another one is open by the time it's answered.
    const open = id === this.session?.id;
    const session = open ? this.session : this.sessions.find((s) => s.id === id);
    if (!session) return;
    const busy = open ? this.busy : await api.isBusy(session.id).catch(() => false);
    const running = busy ? " Its running turn is stopped." : "";
    if (!(await confirm(`Delete chat "${session.title}"? Its routee transcript is removed.${running}`, { title: "Delete chat", kind: "warning" }))) return;
    try {
      // A turn left running would carry on with nowhere to report to.
      await api.stopTurn(session.id);
      await api.deleteSession(session.id);
    } catch (e) {
      toast(String(e), "err");
      return;
    }
    for (const what of ["mode", "model", "effort"] as const) localStorage.removeItem(sessionKey(what, session.id));
    const here = this.session?.id === session.id;
    if (here) {
      this.session = null;
      this.input.value = "";
      this.typed = false;
      this.attachments.take();
      store.setSession(null);
    }
    this.drafts.drop(session.id);
    if (here || open) return this.show();
    await this.refreshSessions();
    // The row that was right-clicked held focus and is gone.
    this.focus();
  }

  /** Changes, the side chat, artifacts and the preview share one spot. */
  openSide(on = !this.side.open) {
    if (on) {
      this.artifact = null;
      this.preview = false;
    }
    this.side.open = on;
    if (on && this.changes) this.toggleChanges();
  }

  toggleChanges() {
    if (!this.changes) {
      this.side.open = false;
      this.artifact = null;
      this.preview = false;
    }
    this.changes = !this.changes;
    localStorage.setItem("routee.changes", this.changes ? "open" : "closed");
  }

  togglePreview(on = !this.preview) {
    if (on) {
      if (this.changes) this.toggleChanges();
      this.side.open = false;
      this.artifact = null;
    }
    this.preview = on;
  }

  /** Opens the find bar. Earlier pages are loaded first, so the whole chat is searched. */
  find() {
    if (!this.session) return;
    while (this.log.earlier()) {
      // Kept where it was, as when a page loads on scrolling up.
      const before = this.scroller.scrollHeight;
      flushSync();
      this.scroller.scrollTop += this.scroller.scrollHeight - before;
    }
    this.finding = true;
    flushSync();
    this.findBar?.focus();
  }

  openArtifact(a: Artifact) {
    if (this.changes) this.toggleChanges();
    this.side.open = false;
    this.preview = false;
    this.artifact = a;
  }

  openFile(path: string) {
    this.openArtifact(fileArtifact(path));
  }

  openBlock(b: Block) {
    const versions = this.versions(b.kind, b.name);
    this.openArtifact({ kind: b.kind, name: b.name, versions, at: Math.max(0, versions.lastIndexOf(b.code)) });
  }

  private versions(kind: Block["kind"], name: string) {
    return versionsOf((this.session?.entries ?? []).flatMap((e) => (e.kind === "assistant" ? [e.text] : [])), kind, name);
  }

  /** A new version arrived: someone looking at the latest one moves to it. */
  private followArtifact() {
    const a = this.artifact;
    if (!a || a.path !== undefined) return;
    const versions = this.versions(a.kind, a.name);
    if (versions.length > a.versions.length) this.artifact = { ...a, versions, at: a.at === a.versions.length - 1 ? versions.length - 1 : a.at };
  }

  /** Untrusted folders get a one-line notice explaining the read-only limits, with a way to trust them. */
  private async renderTrust() {
    this.changed++;
    this.untrusted = null;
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
    this.details = false;
    this.untrusted = cwd;
  }

  async trust(cwd: string) {
    const ok = await confirm(
      `Trust ${cwd} and every folder inside it?\n\n` +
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

  async untrust(cwd: string, by: string | null) {
    if (by && by !== cwd) {
      const ok = await confirm(`This folder is trusted through ${by}. Revoking removes trust from that folder and everything in it.`, {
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
    this.artifact = null;
    this.log.showEmpty();
    this.untrusted = null;
    this.renderTasks([]);
    this.renderHead();
  }

  private renderChrome() {
    // Only worth saying as auto-compact gets close.
    const ctx = this.session?.context_tokens ?? 0;
    this.context = showContext(ctx, store.config.compact.threshold_tokens) ? `${kfmt(ctx)} context` : "";
    this.folder.render();
    this.renderHead();
  }

  private renderTasks(tasks: Task[]) {
    this.tasks = [...tasks];
  }

  private renderTranscript() {
    if (!this.session) return this.renderEmpty();
    this.artifact = null;
    this.finding = false;
    this.log.load(this.session);
    flushSync();
    this.scroll(true);
  }

  private showEarlier() {
    if (!this.session) return;
    const t = this.scroller;
    const before = t.scrollHeight;
    if (!this.log.earlier()) return;
    flushSync();
    t.scrollTop += t.scrollHeight - before;
  }

  async chooseRewind(entry: number, ts: number) {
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
    const dialog: Record<string, any> = mount(RewindDialog, {
      target: layer(),
      props: {
        hasFiles,
        choose: (conversation: boolean, code: boolean) => this.rewind(id, entry, ts, conversation, code),
        closed: () => unmount(dialog),
      },
    });
    flushSync();
  }

  async undoRewind(entry: number) {
    const id = this.session?.id;
    if (!id) return;
    const ok = await confirm("Put the files back as they were just before that rewind? Edits made since are undone.", { title: "Undo rewind", kind: "warning", okLabel: "Undo rewind", cancelLabel: "Cancel" });
    if (ok) await this.rewind(id, entry, null, false, true);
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

  private appendEntry(e: Entry) {
    this.log.append(e);
    flushSync();
    this.scroll();
  }

  /** Follows the end, unless the user has scrolled up. Measured after the new content is in. */
  private scroll(force = false) {
    const t = this.scroller;
    const near = t.scrollHeight - t.scrollTop - t.clientHeight < 160;
    if (force || near) t.scrollTop = t.scrollHeight;
  }

  onEvent(e: UiEvent) {
    this.side.onEvent(e);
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
        if (e.entry.kind === "tool_result") this.changed++;
        if (e.entry.kind === "assistant") this.followArtifact();
        break;
      case "delta":
        this.log.delta(e.text);
        flushSync();
        this.scroll();
        break;
      case "thinking_delta":
        this.log.thinkingDelta(e.text);
        flushSync();
        this.scroll();
        break;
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
        if (!e.busy) {
          this.stopping = false;
          this.changed++;
          this.log.settle();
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

  /** Fits the box to its text. Called after every change to it, so the draft is saved here. */
  private autosize() {
    this.typed = this.input.value.trim() !== "";
    this.saveDraft();
    this.refreshEstimate();
    this.input.style.height = "auto";
    this.input.style.height = Math.min(240, this.input.scrollHeight) + "px";
  }

  /** Asks for the draft's route preview once typing pauses. Also called when the model or effort changes. */
  refreshEstimate() {
    const text = this.input?.value ?? "";
    this.routePreview.update(text.trim() ? { text, mode: store.mode, sessionId: this.session?.id ?? null, ...this.picker?.value() } : null);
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
    // ⇧tab (cycle mode) is handled by the global key handler in shell.svelte.ts.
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
      this.saveDraft();
      return;
    }
    if (e.key === "ArrowDown" && this.histPos >= 0 && !this.input.value.includes("\n")) {
      e.preventDefault();
      this.histPos -= 1;
      this.input.value = this.histPos >= 0 ? this.history[this.history.length - 1 - this.histPos] : "";
      this.saveDraft();
    }
  }

  /** Whether `entry` is the newest result of the open, idle chat: the one its buttons may act on. */
  isLatestResult(entry: Entry) {
    if (!this.head.session) return false;
    return isLatestResult(this.session?.entries ?? [], entry, this.head.busy);
  }

  /** Sends a prompt from another view (design tab) into the current session. */
  async sendFrom(prompt: string, mode = store.mode) {
    if (!this.session) {
      toast("Open a chat first", "err");
      return false;
    }
    if (this.busy) {
      toast("This chat is busy", "err");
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

  async submit() {
    const text = this.input.value.trim();
    if (!text) return;
    const from = this.session?.id;
    if (await this.slash(text)) {
      // Sent with the button, the command menu is still up.
      this.slashMenu.close();
      // /new and /clear move to another session: the command mustn't stay behind as a draft.
      if (from && from !== this.session?.id) this.drafts.clearText(from);
      else this.input.value = "";
      this.typed = false;
      this.saveDraft();
      return;
    }
    if (!this.session) {
      // A prompt typed before there was a session starts one, the way the new button does.
      await this.newSession();
      if (!this.session) return;
    }
    // No folder chosen: the chat starts from a scratch folder, as a new chat does.
    if (!this.session.cwd && !(await this.scratch())) return;
    if (!this.session) return;
    this.history.push(text);
    this.history = this.history.slice(-200);
    localStorage.setItem("routee.history", JSON.stringify(this.history));
    this.histPos = -1;
    this.input.value = "";
      this.typed = false;
    this.autosize();
    const attachments = this.attachments.take();
    const id = this.session.id;
    try {
      // While a turn runs, the engine queues the prompt and runs it next.
      if (await api.sendPrompt(id, text, store.mode, { ...this.picker.value(), attachments })) toast("Queued · runs when this turn ends", "dim");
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
    const to = GO.get(cmd);
    if (to) {
      this.nav(to);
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
      case "preview":
        if (!this.session) await this.newSession();
        this.togglePreview(true);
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
      case "btw": {
        if (!this.session) await this.newSession();
        const question = text.slice("/btw".length).trim();
        this.openSide(true);
        if (question) this.side.ask(this.session?.id ?? null, question);
        return true;
      }
      case "help":
        this.appendEntry({
          kind: "notice",
          level: "dim",
          text: "/new · /folder · /clear · /stop · /mode <manual|accept-edits|plan|auto> · /delete · /btw <question> · /preview · /window · /accounts · /router · /mcp · /skills · /theme · /design\nPrefix a prompt with a model alias (/opus /deepseek …), a level (/light … /frontier), an effort (/low … /max), /free, or /go to skip the clarify step.\nOther /commands (e.g. /compact) go to Claude Code. Type / to see them all.\nPrompts sent while a turn runs wait in a queue and run in order; esc stops the turn and puts them back.",
        });
        return true;
    }
    return false;
  }
}
