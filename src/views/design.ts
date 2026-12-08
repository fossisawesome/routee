// routee design: a pannable canvas of HTML artboards that you and the agents work on together.
// Artboards live as files in <project>/.routee/design, so Claude (through the design_* MCP tools)
// and opencode (by editing files) can both change them. The canvas reloads when files change.
//
// Mouse: drag the background to pan, ctrl+wheel to zoom, drag an artboard's label to move it,
// drag its corner to resize. Keys: c comment mode, f fit, esc leave comment mode.
import { api, type Artboard, type DesignComment, type DesignState } from "../api";
import { clear, h } from "../dom";
import { layer, openModal } from "../modal";
import { toast } from "../toasts.svelte";
import { store } from "../state.svelte";
import { button, card, dot, empty, group, icon, row, selectEl, textInput } from "../ui";
import type { SessionView } from "../chat.svelte";

const PRESETS: { label: string; w: number; h: number }[] = [
  { label: "Desktop", w: 1440, h: 900 },
  { label: "Laptop", w: 1280, h: 800 },
  { label: "Tablet", w: 820, h: 1180 },
  { label: "Mobile", w: 390, h: 844 },
  { label: "Component", w: 600, h: 400 },
];

interface BoardEls { root: HTMLElement; frame: HTMLIFrameElement; name: HTMLElement; size: HTMLElement; pins: HTMLElement; html: string }

export class DesignView {
  el = h("div", { class: "design-view" });
  private state: DesignState | null = null;
  private cwd = "";
  private selected: string | null = null;
  private commentMode = false;
  private showResolved = false;
  private busy = false;
  private z = 0.5;
  private px = 40;
  private py = 60;
  private fitted = false;
  private boards = new Map<string, BoardEls>();
  private poll: number | null = null;
  /** A pending animation frame that writes the canvas transform; null when none is queued. */
  private frame: number | null = null;

  private rail = h("aside", { class: "design-rail" });
  private toolbar = h("div", { class: "design-toolbar" });
  private zoomText = document.createTextNode("50%");
  private viewport = h("div", { class: "design-viewport", tabindex: "0", "aria-label": "Design canvas" });
  private world = h("div", { class: "design-world" });
  private glide = 0;
  private ask = h("textarea", {
    class: "prompt-input", rows: 2, id: "design-ask", "aria-label": "Ask an agent about this design",
    placeholder: "Ask an agent: “a settings screen with profile, API keys and a danger zone”",
  }) as HTMLTextAreaElement;
  private composer: HTMLElement;

  constructor(private session: SessionView, private toChat: () => void) {
    this.viewport.appendChild(this.world);
    this.composer = h("div", { class: "prompt design-composer" },
      this.ask,
      h("div", { class: "design-actions" },
        button("Apply comments", { kind: "plain", onclick: () => this.send("Address every open comment on the canvas, then resolve each one with a one-line reply.") }),
        button("Two variants", { kind: "plain", onclick: () => this.variants() }),
        button("Tidy to tokens", { kind: "plain", onclick: () => this.send("Make the artboards consistent with each other and with tokens.css. Move repeated colours, radii and spacing into tokens.css.") }),
        h("span", { class: "spacer" }),
        button(null, { kind: "primary", icon: "send", title: "Send (Enter)", onclick: () => this.send(this.ask.value) })));
    this.ask.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); this.send(this.ask.value); }
      if (e.key === "Escape") { e.stopPropagation(); this.ask.blur(); }
    });
    this.wireCanvas();
    document.addEventListener("keydown", (e) => this.onKey(e));
  }

  // ---------- lifecycle ----------

  async show() {
    await this.refresh();
    if (this.poll === null) {
      this.poll = window.setInterval(() => this.tick(), 1500);
    }
  }

  private async tick() {
    if (!this.el.isConnected) {
      if (this.poll !== null) clearInterval(this.poll);
      this.poll = null;
      return;
    }
    if (!this.cwd || !this.state) return;
    const stamp = await api.design.stamp(this.cwd).catch(() => 0);
    if (stamp !== this.state.stamp) await this.refresh();
  }

  /** Called by the app shell for design events and when a turn ends. */
  onEvent(cwd?: string) {
    if (!this.el.isConnected) return;
    if (cwd === undefined || cwd === this.cwd) this.refresh();
  }

  setBusy(b: boolean) {
    this.busy = b;
    if (this.el.isConnected && this.state) this.renderTools();
  }

  async refresh() {
    const cwd = this.session.current?.cwd ?? "";
    if (cwd !== this.cwd) {
      this.cwd = cwd;
      this.boards.forEach((b) => b.root.remove());
      this.boards.clear();
      this.selected = null;
      this.fitted = false;
    }
    if (!cwd) {
      this.state = null;
      this.renderEmpty();
      return;
    }
    try {
      this.state = await api.design.load(cwd);
    } catch (e) {
      toast(`Design: ${e}`, "err");
      return;
    }
    if (this.selected && !this.state.canvas.artboards.some((a) => a.id === this.selected)) this.selected = null;
    if (!this.el.contains(this.viewport)) this.layout();
    await this.renderBoards();
    this.renderRail();
    this.renderTools();
    if (!this.fitted && this.state.canvas.artboards.length) {
      this.fit();
      this.fitted = true;
    }
  }

  private renderEmpty() {
    clear(this.el);
    this.el.append(h("div", { class: "design-empty" },
      empty("Open a chat to design in its folder", "Artboards are saved to <project>/.routee/design, and agents edit them with routee's design tools."),
      button("Go to chat", { kind: "primary", onclick: () => this.toChat() })));
  }

  private layout() {
    clear(this.el);
    const scrim = h("div", { class: "sheet-scrim", onclick: () => this.el.classList.remove("rail-open") });
    this.el.append(this.rail, scrim, h("div", { class: "design-main" }, this.toolbar, this.viewport, this.composer));
  }

  // ---------- rendering ----------

  private async renderBoards() {
    const s = this.state!;
    const all = s.canvas.artboards.map(async (a) => {
      let b = this.boards.get(a.id);
      if (!b) {
        b = this.makeBoard(a);
        this.boards.set(a.id, b);
        this.world.appendChild(b.root);
      }
      Object.assign(b.root.style, { left: `${a.x}px`, top: `${a.y}px`, width: `${a.w}px`, height: `${a.h}px`, transform: "" });
      b.root.classList.toggle("sel", a.id === this.selected);
      b.name.textContent = a.name || a.id;
      b.name.title = a.name || a.id;
      b.size.textContent = `${a.w}×${a.h}`;
      b.frame.title = `Artboard ${a.name || a.id}`;
      this.renderPins(a, b);
      const html = await api.design.render(this.cwd, a.id).catch((e) => `<pre>${String(e).replace(/[<&]/g, (c) => (c === "<" ? "&lt;" : "&amp;"))}</pre>`);
      if (html !== b.html) {
        b.html = html;
        b.frame.srcdoc = html;
      }
    });
    for (const [id, b] of this.boards) {
      if (!s.canvas.artboards.some((a) => a.id === id)) { b.root.remove(); this.boards.delete(id); }
    }
    this.applyTransform();
    await Promise.all(all);
  }

  private makeBoard(a: Artboard): BoardEls {
    const frame = h("iframe", { title: `Artboard ${a.name}`, sandbox: "", tabindex: "-1" }) as HTMLIFrameElement;
    const name = h("span", { class: "ab-name" });
    const size = h("span", { class: "ab-size" });
    const label = h("div", { class: "ab-label" }, name, size);
    const pins = h("div", { class: "ab-pins" });
    const cover = h("div", { class: "ab-cover" });
    const grip = h("div", { class: "ab-grip", title: "Drag to resize", "aria-hidden": "true" });
    const root = h("div", { class: "artboard", "data-id": a.id }, label, frame, cover, pins, grip);

    cover.addEventListener("pointerdown", (e) => {
      if (e.button !== 0) return;
      e.stopPropagation();
      // Keep the focusable viewport from taking focus from the comment box we open.
      e.preventDefault();
      if (this.commentMode) {
        const r = root.getBoundingClientRect();
        this.newComment(a.id, (e.clientX - r.left) / this.z, (e.clientY - r.top) / this.z, e.clientX, e.clientY);
      } else {
        this.select(a.id);
      }
    });
    // Moving writes only a transform while the pointer is down; left/top are set once on release.
    let moveBy = { x: 0, y: 0 };
    this.dragger(label, (dx, dy) => {
      moveBy = { x: dx / this.z, y: dy / this.z };
      root.style.transform = `translate(${moveBy.x}px, ${moveBy.y}px)`;
    }, async () => {
      const cur = this.board(a.id);
      if (!cur) return;
      const x = Math.round(cur.x + moveBy.x), y = Math.round(cur.y + moveBy.y);
      Object.assign(root.style, { left: `${x}px`, top: `${y}px`, transform: "" });
      cur.x = x;
      cur.y = y;
      await api.design.place(this.cwd, a.id, x, y).catch((e) => toast(String(e), "err"));
      await this.refresh();
    }, () => { this.select(a.id); moveBy = { x: 0, y: 0 }; return { x: 0, y: 0 }; });
    this.dragger(grip, (dx, dy, start) => {
      root.style.width = `${Math.max(120, start.x + dx / this.z)}px`;
      root.style.height = `${Math.max(120, start.y + dy / this.z)}px`;
    }, async () => {
      const cur = this.board(a.id);
      if (!cur) return;
      const w = Math.round(parseFloat(root.style.width)), hh = Math.round(parseFloat(root.style.height));
      cur.w = w;
      cur.h = hh;
      await api.design.place(this.cwd, a.id, cur.x, cur.y, w, hh).catch((e) => toast(String(e), "err"));
      await this.refresh();
    }, () => { const c = this.board(a.id); return { x: c?.w ?? 0, y: c?.h ?? 0 }; });
    return { root, frame, name, size, pins, html: "" };
  }

  private renderPins(a: Artboard, b: BoardEls) {
    clear(b.pins);
    const list = this.state!.canvas.comments.filter((m) => m.artboard === a.id && (this.showResolved || !m.resolved));
    for (const m of list) {
      b.pins.appendChild(h("button", {
        class: `pin ${m.resolved ? "done" : ""}`, style: { left: `${m.x}px`, top: `${m.y}px` },
        title: m.reply ? `${m.text}\n↳ ${m.reply}` : m.text, "aria-label": `Comment ${m.id}: ${m.text}`,
        onpointerdown: (e: Event) => e.stopPropagation(),
        onclick: () => this.select(a.id),
      }, m.id.replace(/^c/, "")));
    }
  }

  private renderRail() {
    const s = this.state!;
    clear(this.rail);
    const name = textInput({ id: "ab-name", placeholder: "Name, e.g. settings", ariaLabel: "New artboard name" });
    let preset = "0";
    const size = selectEl({
      options: PRESETS.map((p, i) => ({ value: String(i), label: `${p.label} · ${p.w}×${p.h}` })), value: preset,
      ariaLabel: "Artboard size", onchange: (v) => (preset = v),
    });
    const add = async () => {
      const p = PRESETS[Number(preset)];
      const n = name.value.trim() || p.label.toLowerCase();
      const id = await api.design.blank(this.cwd, n, p.w, p.h).catch((e) => { toast(String(e), "err"); return null; });
      if (id) { this.selected = id; await this.refresh(); this.focusBoard(id); }
    };
    name.addEventListener("keydown", (e) => { if (e.key === "Enter") add(); if (e.key === "Escape") e.stopPropagation(); });

    const comments = s.canvas.comments.filter((m) => this.showResolved || !m.resolved);
    const open = s.canvas.comments.filter((m) => !m.resolved).length;
    const resolved = s.canvas.comments.length - open;
    this.rail.append(
      card("New artboard",
        h("div", { class: "design-add" }, name, h("div", { class: "design-add-row" }, size, button("Add", { onclick: add }))),
        h("div", { class: "dim t-small" }, "Or ask an agent to design one.")),
      card(`Artboards · ${s.canvas.artboards.length}`,
        s.canvas.artboards.length
          ? group(...s.canvas.artboards.map((a) => row({
              label: a.name || a.id, detail: `${a.w}×${a.h}`, title: a.name || a.id, current: a.id === this.selected,
              onclick: () => { this.select(a.id); this.focusBoard(a.id); this.el.classList.remove("rail-open"); },
            })))
          : h("div", { class: "dim" }, "None yet.")),
      card(`Comments · ${open} open`,
        comments.length
          ? h("div", { class: "comments" }, ...comments.map((m) => this.commentRow(m)))
          : h("div", { class: "dim" }, this.commentMode ? "Click an artboard to pin a comment." : "Press C, then click an artboard."),
        resolved ? button(this.showResolved ? "Hide resolved" : `Show resolved (${resolved})`, { kind: "plain", onclick: () => { this.showResolved = !this.showResolved; this.refresh(); } }) : null),
      card("Project",
        h("div", { class: "src-path", title: s.dir }, s.dir),
        h("div", { class: "design-add-row" },
          button("Tokens", { onclick: () => this.editTokens() }),
          button("Open folder", { icon: "folder", onclick: () => api.openPath(s.dir) }))),
    );
  }

  private commentRow(m: DesignComment) {
    const board = this.board(m.artboard);
    return h("div", { class: `comment ${m.resolved ? "done" : ""}` },
      h("button", {
        class: "comment-check", type: "button", role: "checkbox", "aria-checked": m.resolved ? "true" : "false",
        "aria-label": m.resolved ? "Reopen" : "Resolve", title: m.resolved ? "Reopen" : "Resolve",
        onclick: async () => { await api.design.resolve(this.cwd, m.id, !m.resolved).catch((e) => toast(String(e), "err")); await this.refresh(); },
      }),
      h("button", { class: "comment-body", type: "button", onclick: () => { this.select(m.artboard); this.focusBoard(m.artboard); } },
        h("span", { class: "comment-text", dir: "auto" }, h("span", { class: "comment-num" }, m.id.replace(/^c/, "")), m.text),
        h("span", { class: "comment-meta clamp" }, board ? board.name || board.id : m.artboard, m.reply ? ` · ↳ ${m.reply}` : "")));
  }

  private renderTools() {
    clear(this.toolbar);
    const sel = this.selected ? this.board(this.selected) : null;
    this.zoomText.textContent = `${Math.round(this.z * 100)}%`;
    this.toolbar.append(
      h("button", { class: "btn plain icon rail-toggle", type: "button", title: "Artboards and comments", "aria-label": "Artboards and comments", onclick: () => this.el.classList.toggle("rail-open") }, icon("sidebar")),
      h("div", { class: "zoom" },
        button("−", { kind: "plain", title: "Zoom out", onclick: () => this.zoomBy(1 / 1.25) }),
        h("span", { class: "zoom-text" }, this.zoomText),
        button("+", { kind: "plain", title: "Zoom in", onclick: () => this.zoomBy(1.25) })),
      button("Fit", { kind: "plain", title: "F", onclick: () => this.fit() }),
      h("button", {
        class: "btn plain comment-toggle", type: "button", title: "C", "aria-pressed": this.commentMode ? "true" : "false",
        onclick: () => this.setCommentMode(!this.commentMode),
      }, this.commentMode ? "Commenting" : "Comment"),
      h("span", { class: "spacer" }),
      this.busy ? h("span", { class: "busy" }, dot("run"), "Agent working") : "",
      sel
        ? h("div", { class: "sel-bar" },
            h("span", { class: "sel-name", title: sel.name || sel.id }, sel.name || sel.id),
            h("div", { class: "sel-actions" },
              button("Rename", { kind: "plain", onclick: () => this.rename(sel) }),
              button("Duplicate", { kind: "plain", onclick: async () => { const id = await api.design.duplicate(this.cwd, sel.id); this.selected = id; await this.refresh(); } }),
              button("Delete", { kind: "plain", onclick: () => this.remove(sel) })))
        : h("span", { class: "dim t-small sel-hint" }, "Click an artboard to select it"),
    );
  }

  // ---------- canvas interaction ----------

  private wireCanvas() {
    // Pan by dragging the background.
    let pan: { x: number; y: number; px: number; py: number } | null = null;
    this.viewport.addEventListener("pointerdown", (e) => {
      this.world.classList.remove("gliding");
      if (e.button !== 0 && e.button !== 1) return;
      pan = { x: e.clientX, y: e.clientY, px: this.px, py: this.py };
      this.viewport.setPointerCapture(e.pointerId);
      this.viewport.classList.add("panning");
      if (e.button === 0 && !this.commentMode) this.select(null);
    });
    this.viewport.addEventListener("pointermove", (e) => {
      if (!pan) return;
      this.px = pan.px + (e.clientX - pan.x);
      this.py = pan.py + (e.clientY - pan.y);
      this.applyTransform();
    });
    const end = () => { pan = null; this.viewport.classList.remove("panning"); };
    this.viewport.addEventListener("pointerup", end);
    this.viewport.addEventListener("pointercancel", end);
    this.viewport.addEventListener("lostpointercapture", end);
    // Ctrl+wheel zooms around the cursor; plain wheel pans.
    this.viewport.addEventListener("wheel", (e) => {
      e.preventDefault();
      this.world.classList.remove("gliding");
      if (e.ctrlKey || e.metaKey) {
        const r = this.viewport.getBoundingClientRect();
        this.zoomAt(Math.exp(-e.deltaY * 0.0015), e.clientX - r.left, e.clientY - r.top);
      } else {
        this.px -= e.shiftKey ? e.deltaY : e.deltaX;
        this.py -= e.shiftKey ? 0 : e.deltaY;
        this.applyTransform();
      }
    }, { passive: false });
  }

  /** Pointer drag helper: `begin` returns the starting value, `move` gets the screen delta.
   * Release, cancel and a lost capture all end the drag the same way, once. */
  private dragger(el: HTMLElement, move: (dx: number, dy: number, start: { x: number; y: number }) => void, done: () => void, begin: () => { x: number; y: number }) {
    el.addEventListener("pointerdown", (e) => {
      if (e.button !== 0) return;
      e.stopPropagation();
      e.preventDefault();
      const start = begin();
      const ox = e.clientX, oy = e.clientY;
      let moved = false;
      el.setPointerCapture(e.pointerId);
      const onMove = (ev: PointerEvent) => {
        if (Math.abs(ev.clientX - ox) + Math.abs(ev.clientY - oy) > 2) moved = true;
        if (moved) move(ev.clientX - ox, ev.clientY - oy, start);
      };
      const onEnd = () => {
        el.removeEventListener("pointermove", onMove);
        el.removeEventListener("pointerup", onEnd);
        el.removeEventListener("pointercancel", onEnd);
        el.removeEventListener("lostpointercapture", onEnd);
        if (moved) done();
      };
      el.addEventListener("pointermove", onMove);
      el.addEventListener("pointerup", onEnd);
      el.addEventListener("pointercancel", onEnd);
      el.addEventListener("lostpointercapture", onEnd);
    });
  }

  /** Queues one write of the pan and zoom for the next frame, however many events arrive before it. */
  private applyTransform() {
    if (this.frame !== null) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = null;
      this.writeTransform();
    });
  }

  private writeTransform() {
    this.world.style.transform = `translate(${this.px}px, ${this.py}px) scale(${this.z})`;
    if (this.world.style.getPropertyValue("--z") !== String(this.z)) this.world.style.setProperty("--z", String(this.z));
    this.viewport.style.backgroundPosition = `${this.px}px ${this.py}px`;
    this.viewport.style.backgroundSize = `${24 * this.z}px ${24 * this.z}px`;
    this.zoomText.textContent = `${Math.round(this.z * 100)}%`;
  }

  private zoomAt(factor: number, cx: number, cy: number) {
    const z = Math.min(2, Math.max(0.05, this.z * factor));
    this.px = cx - ((cx - this.px) * z) / this.z;
    this.py = cy - ((cy - this.py) * z) / this.z;
    this.z = z;
    this.applyTransform();
  }

  private zoomBy(f: number) {
    const r = this.viewport.getBoundingClientRect();
    this.zoomAt(f, r.width / 2, r.height / 2);
  }

  private bounds(list: Artboard[]) {
    const x0 = Math.min(...list.map((a) => a.x)), y0 = Math.min(...list.map((a) => a.y));
    const x1 = Math.max(...list.map((a) => a.x + a.w)), y1 = Math.max(...list.map((a) => a.y + a.h));
    return { x0, y0, w: x1 - x0, h: y1 - y0 };
  }

  private showBounds(b: { x0: number; y0: number; w: number; h: number }) {
    const r = this.viewport.getBoundingClientRect();
    if (!r.width || !r.height) return;
    const pad = 60;
    this.z = Math.min(1, Math.max(0.05, Math.min((r.width - pad * 2) / b.w, (r.height - pad * 2) / b.h)));
    this.px = (r.width - b.w * this.z) / 2 - b.x0 * this.z;
    this.py = (r.height - b.h * this.z) / 2 - b.y0 * this.z;
    this.applyTransform();
  }

  private fit() {
    const list = this.state?.canvas.artboards ?? [];
    if (list.length) this.showBounds(this.bounds(list));
  }

  private focusBoard(id: string) {
    const a = this.board(id);
    if (!a) return;
    // Glide there, so you keep your place on the canvas. Touching the canvas ends it.
    this.world.classList.add("gliding");
    this.showBounds(this.bounds([a]));
    clearTimeout(this.glide);
    this.glide = window.setTimeout(() => this.world.classList.remove("gliding"), 260);
  }

  private board(id: string) {
    return this.state?.canvas.artboards.find((a) => a.id === id) ?? null;
  }

  private select(id: string | null) {
    if (this.selected === id) return;
    this.selected = id;
    this.boards.forEach((b, bid) => b.root.classList.toggle("sel", bid === id));
    if (this.state) { this.renderRail(); this.renderTools(); }
  }

  private setCommentMode(on: boolean) {
    this.commentMode = on;
    this.viewport.classList.toggle("commenting", on);
    if (this.state) { this.renderTools(); this.renderRail(); }
  }

  private onKey(e: KeyboardEvent) {
    if (!this.el.isConnected || !this.state || e.ctrlKey || e.metaKey || e.altKey) return;
    const t = e.target as HTMLElement | null;
    if (t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.tagName === "SELECT" || t.isContentEditable)) return;
    if (document.querySelector("dialog[open]")) return;
    if (e.key === "c") { this.setCommentMode(!this.commentMode); e.preventDefault(); }
    else if (e.key === "f") { this.fit(); e.preventDefault(); }
    else if (e.key === "Escape" && this.el.classList.contains("rail-open")) { this.el.classList.remove("rail-open"); e.stopImmediatePropagation(); }
    else if (e.key === "Escape" && this.commentMode) { this.setCommentMode(false); e.stopImmediatePropagation(); }
  }

  // ---------- comments, tokens, edits ----------

  private newComment(artboard: string, x: number, y: number, cx: number, cy: number) {
    document.querySelector(".comment-pop")?.remove();
    const input = textInput({ placeholder: "Comment for the agent", ariaLabel: "Comment" });
    // Keep the box on screen when the click was near the right or bottom edge.
    const left = Math.min(cx + 8, window.innerWidth - 316), top = Math.min(cy + 8, window.innerHeight - 120);
    const pop = h("div", { class: "comment-pop popover", style: { left: `${Math.max(8, left)}px`, top: `${Math.max(8, top)}px` } },
      input,
      h("div", { class: "design-add-row end" },
        button("Cancel", { kind: "plain", onclick: () => pop.remove() }),
        button("Pin", { kind: "primary", onclick: () => save() })));
    const save = async () => {
      const text = input.value.trim();
      pop.remove();
      if (!text) return;
      await api.design.comment(this.cwd, artboard, Math.round(x), Math.round(y), text).catch((e) => toast(String(e), "err"));
      this.selected = artboard;
      await this.refresh();
    };
    input.addEventListener("keydown", (e) => {
      e.stopPropagation();
      if (e.key === "Enter") save();
      if (e.key === "Escape") pop.remove();
    });
    // Inside the app, so it goes inert with it when a dialog opens.
    document.getElementById("app")!.appendChild(pop);
    // Focus after the click that opened it has finished.
    requestAnimationFrame(() => input.focus());
  }

  /** A small native dialog with a body and Cancel / save buttons. Enter in a single-line input saves. */
  private dialog(title: string, body: HTMLElement, onSave: () => Promise<void>, saveLabel = "Save", danger = false) {
    const d = h("dialog", { class: "form-dialog", "aria-label": title }) as HTMLDialogElement;
    let release = () => {};
    const close = () => { release(); d.remove(); };
    const save = async () => {
      try { await onSave(); close(); } catch (e) { toast(String(e), "err"); }
    };
    d.append(
      h("h2", { class: "t-head" }, title),
      body,
      h("div", { class: "design-add-row end" },
        button("Cancel", { kind: "plain", onclick: close }),
        button(saveLabel, { kind: danger ? "danger" : "primary", onclick: save })));
    d.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && (e.target as HTMLElement).tagName === "INPUT") { e.preventDefault(); save(); }
    });
    layer().appendChild(d);
    release = openModal(d, { escape: close, backdrop: close });
    (body.matches("textarea, input") ? body : body.querySelector("textarea, input") as HTMLElement | null)?.focus();
  }

  private async editTokens() {
    const css = await api.design.getTokens(this.cwd).catch((e) => { toast(String(e), "err"); return null; });
    if (css === null) return;
    const ta = h("textarea", { class: "field mono", rows: 18, spellcheck: "false", "aria-label": "tokens.css" }) as HTMLTextAreaElement;
    ta.value = css;
    this.dialog("tokens.css", ta, async () => {
      await api.design.setTokens(this.cwd, ta.value);
      await this.refresh();
      toast("Tokens saved", "ok");
    });
  }

  private rename(a: Artboard) {
    const input = textInput({ value: a.name, ariaLabel: "Artboard name" });
    this.dialog("Rename artboard", input, async () => { await api.design.rename(this.cwd, a.id, input.value); await this.refresh(); }, "Rename");
  }

  private remove(a: Artboard) {
    this.dialog(`Delete ${a.name || a.id}?`, h("p", { class: "dim dialog-text" }, `This removes boards/${a.id}.html and its comments.`), async () => {
      await api.design.remove(this.cwd, a.id);
      this.selected = null;
      await this.refresh();
    }, "Delete", true);
  }

  // ---------- agents ----------

  private variants() {
    if (!this.selected) { toast("Select an artboard first", "err"); return; }
    this.send(`Make two distinct variants of artboard ${this.selected}: duplicate it twice with design_duplicate (or copy the file), then change each one in a clearly different direction (layout, hierarchy or visual style). Name them by their direction.`);
  }

  private async send(request: string) {
    const text = request.trim();
    if (!text || !this.cwd) return;
    const brief = await api.design.brief(this.cwd, this.selected, text).catch((e) => { toast(String(e), "err"); return null; });
    if (!brief) return;
    // Plan mode can't write; the design tools are approved automatically in every other mode.
    const ok = await this.session.sendFrom(brief, store.mode === "plan" ? "accept-edits" : store.mode);
    if (ok) {
      if (text === this.ask.value.trim()) this.ask.value = "";
      toast("Sent. The canvas updates as the agent works.", "ok");
    }
  }
}
