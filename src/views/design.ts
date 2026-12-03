// routee design: a pannable canvas of HTML artboards that you and the agents work on together.
// Artboards live as files in <project>/.routee/design, so Claude (through the design_* MCP tools)
// and opencode (by editing files) can both change them. The canvas reloads when files change.
//
// Mouse: drag the background to pan, ctrl+wheel to zoom, drag an artboard's label to move it,
// drag its corner to resize. Keys: c comment mode, f fit, esc leave comment mode.
import { api, type Artboard, type DesignComment, type DesignState } from "../api";
import { box, clear, h, span, toast } from "../dom";
import { store } from "../state";
import type { SessionView } from "./session";

const PRESETS: { label: string; w: number; h: number }[] = [
  { label: "desktop 1440×900", w: 1440, h: 900 },
  { label: "laptop 1280×800", w: 1280, h: 800 },
  { label: "tablet 820×1180", w: 820, h: 1180 },
  { label: "mobile 390×844", w: 390, h: 844 },
  { label: "component 600×400", w: 600, h: 400 },
];

interface BoardEls { root: HTMLElement; frame: HTMLIFrameElement; label: HTMLElement; pins: HTMLElement; html: string }

export class DesignView {
  el = h("div", { class: "view design-view" });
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

  private rail = h("div", { class: "design-rail" });
  private toolbar = h("div", { class: "design-toolbar row" });
  private viewport = h("div", { class: "design-viewport", tabindex: "0", "aria-label": "design canvas" });
  private world = h("div", { class: "design-world" });
  private ask = h("textarea", {
    class: "prompt-input", rows: 2, id: "design-ask", "aria-label": "Ask an agent about this design",
    placeholder: "ask an agent: \"a settings screen with profile, API keys and a danger zone\"",
  }) as HTMLTextAreaElement;
  private composer: HTMLElement;

  constructor(private session: SessionView) {
    this.viewport.appendChild(this.world);
    this.composer = box("ask an agent", { class: "prompt-box design-composer" },
      this.ask,
      h("div", { class: "row" },
        h("button", { class: "btn solid", onclick: () => this.send(this.ask.value) }, "send  ⏎"),
        h("button", { class: "btn", onclick: () => this.send("Address every open comment on the canvas, then resolve each one with a one-line reply.") }, "apply comments"),
        h("button", { class: "btn", onclick: () => this.variants() }, "2 variants"),
        h("button", { class: "btn", onclick: () => this.send("Make the artboards consistent with each other and with tokens.css. Move repeated colours, radii and spacing into tokens.css.") }, "tidy to tokens"),
        span("spacer"),
        span("dim", "routed like any prompt · agents see the canvas, tokens and comments")));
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
    if (this.el.isConnected) this.renderToolbar();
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
      toast(`design: ${e}`, "err");
      return;
    }
    if (this.selected && !this.state.canvas.artboards.some((a) => a.id === this.selected)) this.selected = null;
    if (!this.el.contains(this.viewport)) this.layout();
    await this.renderBoards();
    this.renderRail();
    this.renderToolbar();
    if (!this.fitted && this.state.canvas.artboards.length) {
      this.fit();
      this.fitted = true;
    }
  }

  private renderEmpty() {
    clear(this.el);
    this.el.append(box("design", { class: "focus", style: { maxWidth: "560px" } },
      h("div", null, "Open a session to design in its project folder."),
      h("div", { class: "dim" }, "Artboards are saved to <project>/.routee/design and agents edit them with routee's design tools."),
      h("div", { class: "row" }, h("button", { class: "btn primary", onclick: () => (document.querySelector('[data-view="session"]') as HTMLElement | null)?.click() }, "go to session"))));
  }

  private layout() {
    clear(this.el);
    this.el.append(this.rail, h("div", { class: "design-main" }, this.toolbar, this.viewport, this.composer));
  }

  // ---------- rendering ----------

  private async renderBoards() {
    const s = this.state!;
    const seen = new Set<string>();
    for (const a of s.canvas.artboards) {
      seen.add(a.id);
      let b = this.boards.get(a.id);
      if (!b) {
        b = this.makeBoard(a);
        this.boards.set(a.id, b);
        this.world.appendChild(b.root);
      }
      Object.assign(b.root.style, { left: `${a.x}px`, top: `${a.y}px`, width: `${a.w}px`, height: `${a.h}px` });
      b.root.classList.toggle("sel", a.id === this.selected);
      b.label.firstChild!.textContent = a.name || a.id;
      (b.label.lastChild as HTMLElement).textContent = `  ${a.w}×${a.h}`;
      const html = await api.design.render(this.cwd, a.id).catch((e) => `<pre>${String(e)}</pre>`);
      if (html !== b.html) {
        b.html = html;
        b.frame.srcdoc = html;
      }
      this.renderPins(a, b);
    }
    for (const [id, b] of this.boards) {
      if (!seen.has(id)) { b.root.remove(); this.boards.delete(id); }
    }
    this.applyTransform();
  }

  private makeBoard(a: Artboard): BoardEls {
    const frame = h("iframe", { title: `artboard ${a.name}`, sandbox: "", tabindex: "-1" }) as HTMLIFrameElement;
    const label = h("div", { class: "ab-label", title: "drag to move" }, h("span", null, a.name), span("dim", ""));
    const pins = h("div", { class: "ab-pins" });
    const cover = h("div", { class: "ab-cover" });
    const grip = h("div", { class: "ab-grip", title: "drag to resize", "aria-hidden": "true" });
    const root = h("div", { class: "artboard", "data-id": a.id }, label, frame, cover, pins, grip);

    cover.addEventListener("pointerdown", (e) => {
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
    this.dragger(label, (dx, dy, start) => {
      const cur = this.board(a.id);
      if (!cur) return;
      root.style.left = `${start.x + dx / this.z}px`;
      root.style.top = `${start.y + dy / this.z}px`;
    }, async () => {
      const cur = this.board(a.id);
      if (!cur) return;
      await api.design.place(this.cwd, a.id, parseFloat(root.style.left), parseFloat(root.style.top));
      await this.refresh();
    }, () => { this.select(a.id); const c = this.board(a.id)!; return { x: c.x, y: c.y }; });
    this.dragger(grip, (dx, dy, start) => {
      root.style.width = `${Math.max(120, start.x + dx / this.z)}px`;
      root.style.height = `${Math.max(120, start.y + dy / this.z)}px`;
    }, async () => {
      const cur = this.board(a.id);
      if (!cur) return;
      await api.design.place(this.cwd, a.id, cur.x, cur.y, parseFloat(root.style.width), parseFloat(root.style.height));
      await this.refresh();
    }, () => { const c = this.board(a.id)!; return { x: c.w, y: c.h }; });
    return { root, frame, label, pins, html: "" };
  }

  private renderPins(a: Artboard, b: BoardEls) {
    clear(b.pins);
    const list = this.state!.canvas.comments.filter((m) => m.artboard === a.id && (this.showResolved || !m.resolved));
    for (const m of list) {
      b.pins.appendChild(h("button", {
        class: `pin ${m.resolved ? "done" : ""}`, style: { left: `${m.x}px`, top: `${m.y}px` },
        title: m.reply ? `${m.text}\n↳ ${m.reply}` : m.text, "aria-label": `comment ${m.id}: ${m.text}`,
        onpointerdown: (e: Event) => e.stopPropagation(),
        onclick: () => this.select(a.id),
      }, m.id.replace(/^c/, "")));
    }
  }

  private renderRail() {
    const s = this.state!;
    clear(this.rail);
    const name = h("input", { class: "field", id: "ab-name", placeholder: "name, e.g. settings", "aria-label": "New artboard name" }) as HTMLInputElement;
    const preset = h("select", { class: "field", "aria-label": "Artboard size" },
      ...PRESETS.map((p, i) => h("option", { value: String(i) }, p.label))) as HTMLSelectElement;
    const add = async () => {
      const p = PRESETS[Number(preset.value)];
      const n = name.value.trim() || p.label.split(" ")[0];
      const id = await api.design.blank(this.cwd, n, p.w, p.h).catch((e) => { toast(String(e), "err"); return null; });
      if (id) { this.selected = id; await this.refresh(); this.focusBoard(id); }
    };
    name.addEventListener("keydown", (e) => { if (e.key === "Enter") add(); if (e.key === "Escape") e.stopPropagation(); });

    const comments = s.canvas.comments.filter((m) => this.showResolved || !m.resolved);
    const open = s.canvas.comments.filter((m) => !m.resolved).length;
    this.rail.append(
      box("artboard", null,
        h("div", { class: "row", style: { flexWrap: "nowrap" } }, name),
        h("div", { class: "row", style: { flexWrap: "nowrap" } }, preset, h("button", { class: "btn", onclick: add }, "add")),
        h("div", { class: "dim" }, "or ask an agent below to design one")),
      box(`artboards · ${s.canvas.artboards.length}`, null,
        s.canvas.artboards.length
          ? s.canvas.artboards.map((a) => h("button", {
              class: "sess-item", "aria-current": a.id === this.selected ? "true" : "false",
              onclick: () => { this.select(a.id); this.focusBoard(a.id); },
            }, span(a.id === this.selected ? "acc" : "dim", a.id === this.selected ? "▸" : " "), span("t", a.name || a.id), span("dim", `${a.w}×${a.h}`)))
          : span("dim", "none yet")),
      box(`comments · ${open} open`, null,
        comments.length ? comments.map((m) => this.commentRow(m)) : span("dim", this.commentMode ? "click an artboard to pin one" : "press c, then click an artboard"),
        h("button", { class: "link", onclick: () => { this.showResolved = !this.showResolved; this.refresh(); } }, this.showResolved ? "hide resolved" : "show resolved")),
      box("project", null,
        h("div", { class: "dim", style: { wordBreak: "break-all" } }, s.dir),
        h("div", { class: "row" },
          h("button", { class: "btn", onclick: () => this.editTokens() }, "tokens"),
          h("button", { class: "btn", onclick: () => api.openPath(s.dir) }, "open folder"))),
    );
  }

  private commentRow(m: DesignComment) {
    const board = this.board(m.artboard);
    return h("div", { class: `comment ${m.resolved ? "done" : ""}` },
      h("div", { class: "row", style: { flexWrap: "nowrap", gap: "6px" } },
        h("button", {
          class: "check", role: "checkbox", "aria-checked": m.resolved ? "true" : "false", title: m.resolved ? "reopen" : "resolve",
          style: { flexShrink: "0", whiteSpace: "pre" },
          onclick: async () => { await api.design.resolve(this.cwd, m.id, !m.resolved); await this.refresh(); },
        }, span("mark", m.resolved ? "[x]" : "[ ]")),
        h("button", { class: "link comment-text", style: { textAlign: "left" }, onclick: () => { this.select(m.artboard); this.focusBoard(m.artboard); } },
          span("acc2", `${m.id.replace(/^c/, "")} `), m.text)),
      h("div", { class: "dim", style: { paddingLeft: "34px" } }, board ? board.name || board.id : m.artboard, m.reply ? ` · ↳ ${m.reply}` : ""));
  }

  private renderToolbar() {
    clear(this.toolbar);
    const sel = this.selected ? this.board(this.selected) : null;
    this.toolbar.append(
      h("button", { class: "btn", onclick: () => this.zoomBy(1 / 1.25), "aria-label": "zoom out" }, "−"),
      span("", `${Math.round(this.z * 100)}%`),
      h("button", { class: "btn", onclick: () => this.zoomBy(1.25), "aria-label": "zoom in" }, "+"),
      h("button", { class: "btn", onclick: () => this.fit(), title: "f" }, "fit"),
      h("button", { class: `btn ${this.commentMode ? "primary" : ""}`, onclick: () => this.setCommentMode(!this.commentMode), title: "c", "aria-pressed": this.commentMode ? "true" : "false" },
        this.commentMode ? "● commenting" : "comment  c"),
      span("spacer"),
      ...(sel ? [
        span("acc", sel.name || sel.id),
        h("button", { class: "btn", onclick: () => this.rename(sel) }, "rename"),
        h("button", { class: "btn", onclick: async () => { const id = await api.design.duplicate(this.cwd, sel.id); this.selected = id; await this.refresh(); } }, "duplicate"),
        h("button", { class: "btn danger", onclick: () => this.remove(sel) }, "delete"),
      ] : [span("dim", "click an artboard to select it")]),
      this.busy ? span("spin", "  ◐ agent working") : "",
    );
  }

  // ---------- canvas interaction ----------

  private wireCanvas() {
    // Pan by dragging the background.
    let pan: { x: number; y: number; px: number; py: number } | null = null;
    this.viewport.addEventListener("pointerdown", (e) => {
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
    // Ctrl+wheel zooms around the cursor; plain wheel pans.
    this.viewport.addEventListener("wheel", (e) => {
      e.preventDefault();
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

  /** Pointer drag helper: `begin` returns the starting value, `move` gets the screen delta. */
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
      const onUp = () => {
        el.removeEventListener("pointermove", onMove);
        el.removeEventListener("pointerup", onUp);
        if (moved) done();
      };
      el.addEventListener("pointermove", onMove);
      el.addEventListener("pointerup", onUp);
    });
  }

  private applyTransform() {
    this.world.style.transform = `translate(${this.px}px, ${this.py}px) scale(${this.z})`;
    this.world.style.setProperty("--z", String(this.z));
    this.viewport.style.backgroundPosition = `${this.px}px ${this.py}px`;
    this.viewport.style.backgroundSize = `${24 * this.z}px ${24 * this.z}px`;
  }

  private zoomAt(factor: number, cx: number, cy: number) {
    const z = Math.min(2, Math.max(0.05, this.z * factor));
    this.px = cx - ((cx - this.px) * z) / this.z;
    this.py = cy - ((cy - this.py) * z) / this.z;
    this.z = z;
    this.applyTransform();
    this.renderToolbar();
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
    this.renderToolbar();
  }

  private fit() {
    const list = this.state?.canvas.artboards ?? [];
    if (list.length) this.showBounds(this.bounds(list));
  }

  private focusBoard(id: string) {
    const a = this.board(id);
    if (a) this.showBounds(this.bounds([a]));
  }

  private board(id: string) {
    return this.state?.canvas.artboards.find((a) => a.id === id) ?? null;
  }

  private select(id: string | null) {
    if (this.selected === id) return;
    this.selected = id;
    this.boards.forEach((b, bid) => b.root.classList.toggle("sel", bid === id));
    if (this.state) { this.renderRail(); this.renderToolbar(); }
  }

  private setCommentMode(on: boolean) {
    this.commentMode = on;
    this.viewport.classList.toggle("commenting", on);
    this.renderToolbar();
    if (this.state) this.renderRail();
  }

  private onKey(e: KeyboardEvent) {
    if (!this.el.isConnected || !this.state || e.ctrlKey || e.metaKey || e.altKey) return;
    const t = e.target as HTMLElement | null;
    if (t && (t.tagName === "INPUT" || t.tagName === "TEXTAREA" || t.tagName === "SELECT" || t.isContentEditable)) return;
    if (document.querySelector(".overlay")) return;
    if (e.key === "c") { this.setCommentMode(!this.commentMode); e.preventDefault(); }
    else if (e.key === "f") { this.fit(); e.preventDefault(); }
    else if (e.key === "Escape" && this.commentMode) { this.setCommentMode(false); e.stopImmediatePropagation(); }
  }

  // ---------- comments, tokens, edits ----------

  private newComment(artboard: string, x: number, y: number, cx: number, cy: number) {
    document.querySelector(".comment-pop")?.remove();
    const input = h("input", { class: "field", placeholder: "comment for the agent", "aria-label": "Comment" }) as HTMLInputElement;
    const pop = h("div", { class: "comment-pop box focus", style: { left: `${cx}px`, top: `${cy}px` } },
      h("span", { class: "box-label" }, "comment"), input,
      h("div", { class: "row" },
        h("button", { class: "btn solid", onclick: () => save() }, "pin"),
        h("button", { class: "btn", onclick: () => pop.remove() }, "cancel")));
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
    document.body.appendChild(pop);
    // Focus after the click that opened it has finished.
    requestAnimationFrame(() => input.focus());
  }

  private modal(title: string, body: HTMLElement, onSave: () => Promise<void>, saveLabel = "save") {
    const close = () => ov.remove();
    const ov = h("div", { class: "overlay", role: "dialog", "aria-modal": "true", "aria-label": title, onclick: (e: Event) => e.target === ov && close() },
      box(title, { class: "modal" }, body,
        h("div", { class: "row", style: { marginTop: "10px" } },
          h("button", { class: "btn solid", onclick: async () => { await onSave(); close(); } }, saveLabel),
          h("button", { class: "btn", onclick: close }, "cancel"))));
    ov.addEventListener("keydown", (e) => { if (e.key === "Escape") close(); e.stopPropagation(); });
    document.body.appendChild(ov);
    (body.querySelector("textarea, input") as HTMLElement | null)?.focus();
  }

  private async editTokens() {
    const css = await api.design.getTokens(this.cwd);
    const ta = h("textarea", { class: "field mono", rows: 22, spellcheck: "false", "aria-label": "tokens.css" }, css) as HTMLTextAreaElement;
    ta.value = css;
    this.modal("tokens.css · shared by every artboard", ta, async () => {
      await api.design.setTokens(this.cwd, ta.value);
      await this.refresh();
      toast("tokens saved", "ok");
    });
  }

  private rename(a: Artboard) {
    const input = h("input", { class: "field", value: a.name, "aria-label": "Artboard name" }) as HTMLInputElement;
    const go = async () => { await api.design.rename(this.cwd, a.id, input.value); await this.refresh(); };
    input.addEventListener("keydown", (e) => { if (e.key === "Enter") { go(); input.closest(".overlay")?.remove(); } });
    this.modal(`rename · ${a.id}`, input, go);
  }

  private remove(a: Artboard) {
    this.modal(`delete · ${a.name || a.id}`, h("div", null, `Delete this artboard and its comments? This removes boards/${a.id}.html.`), async () => {
      await api.design.remove(this.cwd, a.id);
      this.selected = null;
      await this.refresh();
    }, "delete");
  }

  // ---------- agents ----------

  private variants() {
    if (!this.selected) { toast("select an artboard first", "err"); return; }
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
      toast("sent · the canvas updates as the agent works", "ok");
    }
  }
}
