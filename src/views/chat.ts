// The chat tab: plain conversations with a model. No project folder, no tools, no approvals.
// Each message is routed like a session prompt unless a model is picked in the picker.
import { ask } from "@tauri-apps/plugin-dialog";
import { api, type Entry, type ModelEntry, type Session, type SessionSummary, type UiEvent } from "../api";
import { ago, box, clear, h, kfmt, span, toast } from "../dom";
import { store } from "../state";
import { liveThinkingEl, thinkingButton, thinkingEl } from "./common";

const CURRENT_KEY = "routee.chat";
const MODEL_KEY = "routee.chat.model";

/** Catalog models that can chat. Codex and the free opencode models need tools, so they can't. */
function chatModels(): ModelEntry[] {
  return store.config.router.catalog.filter((m) => m.enabled && m.provider !== "codex" && !(m.provider === "opencode" && m.free));
}

export class ChatView {
  el: HTMLElement;
  private sideChats = h("div", { style: { display: "flex", flexDirection: "column", overflow: "auto" } });
  private transcript = h("div", { class: "transcript", "aria-live": "polite" });
  private input = h("textarea", {
    class: "prompt-input",
    id: "chat-prompt",
    rows: 1,
    placeholder: "message · !opus !high to override · /help",
    "aria-label": "Chat message",
  }) as HTMLTextAreaElement;
  private picker = h("select", { class: "field", id: "chat-model", "aria-label": "Model", style: { width: "auto", maxWidth: "260px" } }) as HTMLSelectElement;
  private routeHint = span("dim");
  private busyEl = span("spin");
  private chat: Session | null = null;
  private chats: SessionSummary[] = [];
  private busy = false;
  private live: HTMLElement | null = null;
  private liveText = "";
  private liveThink: HTMLElement | null = null;

  constructor() {
    this.input.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && !e.shiftKey) {
        e.preventDefault();
        this.submit();
      }
    });
    this.input.addEventListener("input", () => this.autosize());
    this.picker.addEventListener("change", () => {
      if (this.picker.value) localStorage.setItem(MODEL_KEY, this.picker.value);
      else localStorage.removeItem(MODEL_KEY);
    });

    const sidebar = h("aside", { class: "sidebar" },
      box(h("span", null, "chats ", h("button", { class: "link", onclick: () => this.newChat() }, "+ new")), null, this.sideChats),
      box("about", null,
        h("div", { class: "dim" }, "A plain conversation. Models here have no tools and no project folder: they can't read files, run commands or browse."),
        h("div", { class: "dim", style: { marginTop: "6px" } }, "Runs on Claude accounts and model APIs. Codex and free opencode models can't chat without tools.")),
    );
    const composer = h("div", { class: "composer" },
      box("message", { class: "prompt-box" }, this.input),
      h("div", { class: "row" }, h("label", { for: "chat-model", class: "dim" }, "model"), this.picker, thinkingButton(), this.routeHint, this.busyEl, span("spacer"),
        span("dim", "enter send · shift+enter newline · esc stop")),
    );
    this.el = h("div", { class: "session" }, sidebar, h("div", { class: "chat" }, this.transcript, composer));
    store.on(() => this.renderPicker());
  }

  async show() {
    await this.refreshChats();
    const cur = localStorage.getItem(CURRENT_KEY);
    if (cur && this.chats.some((c) => c.id === cur)) await this.open(cur);
    else if (this.chats[0]) await this.open(this.chats[0].id);
    else this.renderEmpty();
    this.renderPicker();
    this.input.focus();
  }

  focus() {
    this.input.focus();
  }

  get current() {
    return this.chat;
  }

  stop() {
    if (this.chat && this.busy) api.stopTurn(this.chat.id);
  }

  async newChat() {
    try {
      const c = await api.newChat();
      await this.open(c.id);
    } catch (e) {
      toast(String(e), "err");
    }
    this.input.focus();
  }

  private renderPicker() {
    const want = localStorage.getItem(MODEL_KEY) ?? "";
    const models = chatModels();
    clear(this.picker);
    this.picker.appendChild(h("option", { value: "" }, "auto · router picks"));
    for (const m of models) this.picker.appendChild(h("option", { value: m.id }, `${m.alias} · ${m.level}${m.free ? " · free" : ""}`));
    // A model that was turned off since it was picked falls back to the router.
    this.picker.value = models.some((m) => m.id === want) ? want : "";
  }

  private async refreshChats() {
    this.chats = (await api.listSessions()).filter((s) => s.chat);
    clear(this.sideChats);
    if (!this.chats.length) this.sideChats.appendChild(span("dim", "no chats yet"));
    for (const c of this.chats.slice(0, 50)) {
      const cur = c.id === this.chat?.id;
      this.sideChats.appendChild(
        h("button", { class: "sess-item", "aria-current": cur ? "true" : "false", onclick: () => this.open(c.id) },
          span(cur ? "acc" : "dim", cur ? "▸" : " "), span("t", c.title), span("dim", ago(c.updated))),
      );
    }
  }

  private async open(id: string) {
    try {
      this.chat = await api.getSession(id);
    } catch (e) {
      toast(String(e), "err");
      return;
    }
    localStorage.setItem(CURRENT_KEY, id);
    this.busy = await api.isBusy(id);
    this.renderBusy();
    this.renderTranscript();
    await this.refreshChats();
  }

  private renderEmpty() {
    clear(this.transcript);
    this.transcript.appendChild(
      h("div", { class: "empty" },
        h("div", { class: "acc bold" }, "chat"),
        h("div", null, "Ask anything. Type below to start a chat."),
      ),
    );
  }

  private renderTranscript() {
    clear(this.transcript);
    this.live = null;
    this.liveText = "";
    this.liveThink = null;
    if (!this.chat) return this.renderEmpty();
    if (!this.chat.entries.length) return this.renderEmpty();
    for (const e of this.chat.entries) this.appendEntry(e, false);
    this.scroll(true);
  }

  private appendEntry(e: Entry, scroll = true) {
    const el = this.entryEl(e);
    if (el) {
      // The first message replaces the empty-state placeholder.
      this.transcript.querySelector(".empty")?.remove();
      this.transcript.appendChild(el);
    }
    if (scroll) this.scroll();
  }

  private entryEl(e: Entry): HTMLElement | null {
    switch (e.kind) {
      case "user":
        return h("div", { class: "msg-user" }, e.text);
      case "route": {
        const d = e.decision;
        this.routeHint.textContent = `${d.alias} · ${d.effort}`;
        return h("div", { class: "msg-route" },
          "◆ ", d.alias, " ", d.free ? span("ok", "free ") : null,
          span("dim", `· effort ${d.effort}${e.account ? ` · ${e.account}` : ""} · ${d.source === "override" ? "picked" : d.level}`));
      }
      case "assistant":
        if (this.live) {
          this.live.remove();
          this.live = null;
          this.liveText = "";
        }
        return h("div", { class: "msg-ai" }, e.text);
      case "thinking":
        this.liveThink?.remove();
        this.liveThink = null;
        return thinkingEl(e.text);
      case "notice":
        return h("div", { class: `notice ${e.level}` }, e.level === "warn" ? `⚠ ${e.text}` : e.text);
      case "turn_done": {
        const parts = [];
        if (e.input_tokens || e.output_tokens) parts.push(`${kfmt(e.input_tokens)} in · ${kfmt(e.output_tokens)} out`);
        if (e.cost_usd) parts.push(`$${e.cost_usd.toFixed(3)} api-equiv`);
        return parts.length ? h("div", { class: "dim" }, `─ ${parts.join(" · ")}`) : null;
      }
      default:
        // Chats have no tools, tasks or clarify step.
        return null;
    }
  }

  private scroll(force = false) {
    const t = this.transcript;
    const near = t.scrollHeight - t.scrollTop - t.clientHeight < 160;
    if (force || near) t.scrollTop = t.scrollHeight;
  }

  private renderBusy() {
    this.busyEl.textContent = this.busy ? "● thinking · esc to stop" : "";
  }

  onEvent(e: UiEvent) {
    if (e.type === "sessions") {
      this.refreshChats();
      return;
    }
    if (!("session_id" in e) || e.session_id !== this.chat?.id) return;
    switch (e.type) {
      case "entry":
        this.chat!.entries.push(e.entry);
        this.appendEntry(e.entry);
        break;
      case "delta":
        if (!this.live) {
          this.transcript.querySelector(".empty")?.remove();
          this.live = h("div", { class: "msg-ai" });
          this.transcript.appendChild(this.live);
        }
        this.liveText += e.text;
        this.live.textContent = this.liveText;
        this.scroll();
        break;
      case "thinking_delta": {
        if (!this.liveThink) {
          this.transcript.querySelector(".empty")?.remove();
          this.liveThink = liveThinkingEl();
          this.transcript.appendChild(this.liveThink);
        }
        const body = this.liveThink.querySelector(".thinking-body")!;
        body.textContent = (body.textContent ?? "") + e.text;
        this.scroll();
        break;
      }
      case "busy":
        this.busy = e.busy;
        if (!e.busy && this.live) {
          // Keep streamed text that never got a final block (e.g. a stopped turn).
          this.live = null;
          this.liveText = "";
        }
        if (!e.busy && this.liveThink) {
          // A stopped turn's partial thinking stays, folded like a finished block.
          const text = this.liveThink.querySelector(".thinking-body")?.textContent ?? "";
          if (text.trim()) this.liveThink.replaceWith(thinkingEl(text));
          else this.liveThink.remove();
          this.liveThink = null;
        }
        this.renderBusy();
        break;
    }
  }

  private autosize() {
    this.input.style.height = "auto";
    this.input.style.height = Math.min(240, this.input.scrollHeight) + "px";
  }

  private async submit() {
    const text = this.input.value.trim();
    if (!text) return;
    if (await this.slash(text)) {
      this.input.value = "";
      this.autosize();
      return;
    }
    if (this.busy) {
      toast("still answering · esc to stop", "dim");
      return;
    }
    if (!this.chat) {
      await this.newChat();
      if (!this.chat) return;
    }
    this.input.value = "";
    this.autosize();
    try {
      await api.sendPrompt(this.chat.id, text, store.mode, this.picker.value || undefined);
    } catch (err) {
      toast(String(err), "err");
    }
  }

  private async slash(text: string): Promise<boolean> {
    if (!text.startsWith("/")) return false;
    const [cmd] = text.slice(1).split(/\s+/);
    switch (cmd) {
      case "new":
      case "clear":
        await this.newChat();
        return true;
      case "stop":
        this.stop();
        return true;
      case "delete": {
        // The chat the dialog names, even if another one is open by the time it's answered.
        const chat = this.chat;
        if (chat && (await ask(`Delete chat "${chat.title}"? Its transcript is removed.`, { title: "Delete chat", kind: "warning" }))) {
          await api.deleteSession(chat.id);
          if (this.chat?.id === chat.id) {
            this.chat = null;
            localStorage.removeItem(CURRENT_KEY);
          }
          await this.show();
        }
        return true;
      }
      case "help":
        this.appendEntry({
          kind: "notice",
          level: "dim",
          text: "/new · /stop · /delete\nPick a model in the picker, or leave it on auto to let the router choose. Prefix a message with a model alias (!opus …), a level (!light … !frontier) or an effort (!low … !max) to override once.",
        });
        return true;
    }
    return false;
  }
}
