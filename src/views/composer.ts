// Composer pieces for the session view: the "/" menu, the prompt queue,
// attachments, and the status icon beside each session's name.
import { open } from "@tauri-apps/plugin-dialog";
import type { Effort, ModelEntry, SessionSummary } from "../api";
import { clear, h, span } from "../dom";
import { store } from "../state";
import { button, dot, icon, type DotState } from "../ui";

export interface SlashItem {
  name: string;
  hint: string;
  /** A routing override (`/opus`, `/high`): picking it adds it to the prompt, and Enter never sends it alone. */
  override?: boolean;
}

/** A menu of slash commands that opens above a prompt box while its text is a "/word". */
export class SlashMenu {
  el = h("div", { class: "slash-menu popover", role: "listbox", "aria-label": "Commands" });
  private items: SlashItem[] = [];
  private sel = 0;
  /** Overrides already typed before the word being completed ("/opus /high "). */
  private prefix = "";

  constructor(private input: HTMLTextAreaElement, private source: () => Promise<SlashItem[]>) {
    this.el.hidden = true;
    input.addEventListener("input", () => this.update());
    // A click on an item lands before the blur closes the menu (items use mousedown).
    input.addEventListener("blur", () => this.close());
  }

  get isOpen() {
    return !this.el.hidden;
  }

  /** The word being typed, or null when the text isn't a run of "/word"s. Earlier words in the run
   * (overrides like "/opus ") stay in front of the one being completed. */
  private query(): string | null {
    const m = /^((?:\/\S+\s+)*)\/(\S*)$/.exec(this.input.value);
    return m ? m[2].toLowerCase() : null;
  }

  private async update() {
    const q = this.query();
    if (q === null) return this.close();
    const all = await this.source();
    if (this.query() !== q) return; // typed on while the list loaded
    this.prefix = /^((?:\/\S+\s+)*)/.exec(this.input.value)?.[1] ?? "";
    const name = (c: SlashItem) => c.name.toLowerCase();
    const starts = all.filter((c) => name(c).startsWith(q));
    const inside = all.filter((c) => !name(c).startsWith(q) && name(c).includes(q));
    this.items = [...starts, ...inside].slice(0, 14);
    this.sel = 0;
    this.render();
  }

  private render() {
    clear(this.el);
    if (!this.items.length) return this.close();
    this.items.forEach((c, i) =>
      this.el.appendChild(
        h("button", {
          type: "button",
          class: "slash-item",
          role: "option",
          tabindex: "-1",
          "aria-selected": i === this.sel ? "true" : "false",
          onmousedown: (e: Event) => {
            e.preventDefault();
            this.pick(i);
          },
        }, span("slash-name mono", `/${c.name}`), span("dim ellipsis", c.hint)),
      ),
    );
    this.el.hidden = false;
    this.el.querySelector<HTMLElement>('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  }

  close() {
    this.el.hidden = true;
    this.items = [];
  }

  private pick(i: number) {
    const c = this.items[i];
    if (!c) return;
    this.input.value = `${this.prefix}/${c.name} `;
    this.close();
    this.input.focus();
  }

  /** Handles a key while the menu is open; true when the key was the menu's. Enter on a command
   * that's already typed out in full falls through, so it runs. */
  key(e: KeyboardEvent): boolean {
    if (!this.isOpen) return false;
    const n = this.items.length;
    if (e.key === "ArrowDown") this.sel = (this.sel + 1) % n;
    else if (e.key === "ArrowUp") this.sel = (this.sel - 1 + n) % n;
    else if (e.key === "Escape") this.close();
    else if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey)) {
      const it = this.items[this.sel];
      if (e.key === "Enter" && !it?.override && this.input.value.trim().toLowerCase() === `${this.prefix}/${it?.name.toLowerCase()}`.trim()) {
        this.close();
        return false;
      }
      this.pick(this.sel);
    } else return false;
    if (this.isOpen) this.render();
    e.preventDefault();
    e.stopPropagation();
    return true;
  }
}

/** The prompts waiting behind a running turn, each with a way to take it off. */
export class QueueBar {
  el = h("div", { class: "queue-bar", "aria-live": "polite" });

  constructor(private remove: (index: number) => void) {}

  render(items: string[]) {
    clear(this.el);
    items.forEach((t, i) =>
      this.el.appendChild(
        h("div", { class: "queue-item" },
          span("dim t-small", `Queued ${i + 1}`),
          h("span", { class: "queue-text ellipsis", title: t, dir: "auto" }, t.split("\n")[0]),
          h("button", { class: "chip-x", type: "button", title: "Take this prompt off the queue", "aria-label": "Remove from queue", onclick: () => this.remove(i) }, icon("close", 14))),
      ),
    );
  }
}

const IMAGE = /\.(png|jpe?g|gif|webp)$/i;

/** Files picked (or dropped) to go with the next prompt. */
export class Attachments {
  el = h("div", { class: "attach-bar" });
  button = button("", {
    kind: "plain",
    icon: "attach",
    title: "Attach files (or drop them on the window). Text files go into the prompt; images go to models that can see them (Claude, Codex).",
    onclick: () => this.pick(),
  });
  private paths: string[] = [];

  async pick() {
    const r = await open({ multiple: true, title: "Attach files" });
    if (r) this.add(Array.isArray(r) ? r : [r]);
  }

  add(paths: string[]) {
    for (const p of paths) if (!this.paths.includes(p)) this.paths.push(p);
    this.render();
  }

  /** The attached paths, cleared for the next prompt. */
  take(): string[] {
    const p = this.paths;
    this.paths = [];
    this.render();
    return p;
  }

  private render() {
    clear(this.el);
    this.paths.forEach((p, i) => {
      const name = p.split(/[\\/]/).pop() || p;
      this.el.appendChild(
        h("span", { class: "attach-chip", title: p },
          span("dim", IMAGE.test(name) ? "Image" : "File"), h("span", { class: "ellipsis" }, name),
          h("button", { class: "chip-x", type: "button", "aria-label": `Remove ${name}`, onclick: () => { this.paths.splice(i, 1); this.render(); } }, icon("close", 12))),
      );
    });
  }
}

/** Remembers that the user has seen a session as it is now. */
export function markSeen(id: string) {
  localStorage.setItem(`routee.seen.${id}`, String(Math.floor(Date.now() / 1000)));
}

/** The small dot before a session's name: running, waiting for approval, asked a question,
 * failed, or finished since the user last looked. */
export function statusIcon(s: SessionSummary, current: boolean): HTMLElement {
  const seen = Number(localStorage.getItem(`routee.seen.${s.id}`) ?? 0);
  const [state, label]: [DotState, string] =
    s.status === "running" ? ["run", "Running"]
    : s.status === "waiting" ? ["wait", "Waiting for your approval"]
    : s.status === "question" ? ["ask", "Asked a question before starting"]
    : s.status === "error" ? ["err", "The last turn failed"]
    : !current && seen > 0 && s.updated > seen ? ["new", "Finished since you last looked"]
    : ["idle", ""];
  return dot(state, label || undefined);
}

const ALL_EFFORTS: Effort[] = ["low", "medium", "high", "xhigh", "max"];

/** The effort levels a model offers, lowest first: what its provider lists, else a guess by
 * provider (the same one the engine uses, which also moves any other pick down to one of these). */
export function effortOptions(m: ModelEntry): Effort[] {
  const listed = (m.efforts ?? []).filter((e): e is Effort => ALL_EFFORTS.includes(e as Effort));
  if (listed.length) return ALL_EFFORTS.filter((e) => listed.includes(e));
  if (m.provider === "claude") return ALL_EFFORTS;
  if (m.provider === "codex") return ["low", "medium", "high", "xhigh"];
  return ["low", "medium", "high"];
}

/** The model and effort pickers under a prompt box. The effort list follows the chosen model:
 * only the levels it offers (with "auto", the levels any eligible model offers). */
export class ModelPicker {
  model = h("select", { class: "field quiet", "aria-label": "Model", title: "Model" }) as HTMLSelectElement;
  effort = h("select", { class: "field quiet", "aria-label": "Effort", title: "Effort" }) as HTMLSelectElement;

  constructor(private key: string, private eligible: (m: ModelEntry) => boolean) {
    this.model.addEventListener("change", () => {
      this.save("model", this.model.value);
      this.renderEffort();
    });
    this.effort.addEventListener("change", () => this.save("effort", this.effort.value));
  }

  private save(what: "model" | "effort", v: string) {
    if (v) localStorage.setItem(`${this.key}.${what}`, v);
    else localStorage.removeItem(`${this.key}.${what}`);
  }

  models(): ModelEntry[] {
    return store.config.router.catalog.filter((m) => m.enabled && this.eligible(m));
  }

  /** What to send with a prompt: the picked model and effort, if any. */
  get value(): { model?: string; effort?: Effort } {
    return { model: this.model.value || undefined, effort: (this.effort.value || undefined) as Effort | undefined };
  }

  render() {
    const models = this.models();
    const want = localStorage.getItem(`${this.key}.model`) ?? "";
    clear(this.model);
    this.model.appendChild(h("option", { value: "" }, "Auto model"));
    // Grouped by who runs them, so Codex's and opencode's models are listed like Claude's.
    const groups = new Map<string, ModelEntry[]>();
    for (const m of models) groups.set(m.provider, [...(groups.get(m.provider) ?? []), m]);
    for (const [provider, list] of groups) {
      const label = store.config.providers.find((x) => x.id === provider)?.name ?? provider;
      this.model.appendChild(h("optgroup", { label },
        list.map((m) => h("option", { value: m.id }, `${m.alias} · ${m.level}${m.free ? " · free" : ""}`))));
    }
    // A model that was turned off since it was picked falls back to the router.
    this.model.value = models.some((m) => m.id === want) ? want : "";
    this.renderEffort();
  }

  private renderEffort() {
    const picked = this.models().find((m) => m.id === this.model.value);
    const offered = picked ? effortOptions(picked) : ALL_EFFORTS.filter((e) => this.models().some((m) => effortOptions(m).includes(e)));
    const want = localStorage.getItem(`${this.key}.effort`) ?? "";
    clear(this.effort);
    this.effort.append(h("option", { value: "" }, "Auto effort"), ...offered.map((e) => h("option", { value: e }, e)));
    this.effort.value = (offered as string[]).includes(want) ? want : "";
  }

  /** "/" menu entries for routing overrides: the models, the levels and efforts on offer. */
  overrides(extra: { free: boolean }): SlashItem[] {
    const picked = this.models().find((m) => m.id === this.model.value);
    const efforts = picked ? effortOptions(picked) : ALL_EFFORTS;
    const items: SlashItem[] = [
      ...this.models().map((m) => ({ name: m.alias, hint: `use ${m.alias} for this message`, override: true })),
      ...efforts.map((e) => ({ name: e, hint: `${e} effort for this message`, override: true })),
      ...["light", "mid", "strong", "frontier"].map((l) => ({ name: l, hint: `a ${l}-level model`, override: true })),
      { name: "go", hint: "skip the clarifying questions", override: true },
    ];
    if (extra.free) items.push({ name: "free", hint: "free models only", override: true });
    return items;
  }
}
