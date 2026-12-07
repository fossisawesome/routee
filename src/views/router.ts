// Router: test a prompt against the judge, edit the model catalog and routing settings.
import { api, type Decision, type Effort, type Level, type ModelEntry } from "../api";
import { clear, duration, h, toast } from "../dom";
import { store } from "../state";
import { button, card, empty, group, meter, pageHeader, switchEl } from "../ui";
import { field, toggle } from "./common";

const CATALOG_LIMIT = 50;
type Part = "judge" | "matrix" | "decisions" | "catalog";

const LEVELS: Level[] = ["light", "mid", "strong", "frontier"];
const EFFORTS: Effort[] = ["low", "medium", "high", "xhigh", "max"];

export interface RouteLog {
  ts: number;
  level: Level;
  effort: Effort;
  alias: string;
  free: boolean;
  prompt: string;
}

export function logRoute(d: Decision, prompt: string) {
  const list: RouteLog[] = JSON.parse(localStorage.getItem("routee.routes") ?? "[]");
  list.push({ ts: Date.now(), level: d.level, effort: d.effort, alias: d.alias, free: d.free, prompt: prompt.slice(0, 120) });
  localStorage.setItem("routee.routes", JSON.stringify(list.slice(-300)));
}

function routes(): RouteLog[] {
  return JSON.parse(localStorage.getItem("routee.routes") ?? "[]");
}

export class RouterView {
  el = h("div", { class: "page" });
  private preview: Decision | null = null;
  private testText = "";
  private models: string[] = [];
  private judging = false;
  private showAllModels = false;
  private parts: Record<Part, HTMLElement> = {
    judge: h("div", { class: "part" }),
    matrix: h("div", { class: "part" }),
    decisions: h("div", { class: "part" }),
    catalog: h("div", { class: "part" }),
  };

  show() {
    this.render();
    api.opencodeModels().then((m) => {
      this.models = m;
    });
  }

  /** Builds the whole page. Settings save in place; edits re-render only their own block. */
  render() {
    const top = this.el.scrollTop;
    clear(this.el);
    for (const p of Object.keys(this.parts) as Part[]) this.rerender(p);
    this.el.append(h("div", { class: "page-inner" },
      pageHeader("Router", h("span", { class: "dim" }, store.config.router.enabled ? `Judge · ${store.config.router.judge_model.split("/").pop()}` : "Off")),
      h("div", { class: "cols" },
        h("div", { class: "stack-lg" }, this.parts.judge, this.parts.matrix, this.parts.decisions),
        h("div", { class: "stack-lg" }, this.settingsBox(), this.extrasBox())),
      this.parts.catalog,
      this.promptBox()));
    this.el.scrollTop = top;
  }

  private rerender(part: Part) {
    const el = this.parts[part];
    clear(el);
    el.appendChild(part === "judge" ? this.judgeBox() : part === "matrix" ? this.matrixBox() : part === "decisions" ? this.recentBox() : this.catalogBox());
  }

  private judgeBox() {
    const input = h("input", { id: "test-prompt", class: "field", placeholder: "Type a prompt to see where it routes", value: this.testText, "aria-label": "Prompt to test" });
    const run = async () => {
      this.testText = input.value;
      if (!input.value.trim() || this.judging) return;
      this.judging = true;
      btn.textContent = "Judging…";
      btn.disabled = true;
      try {
        this.preview = await api.routePreview(input.value, store.mode);
      } catch (e) {
        toast(String(e), "err");
      }
      this.judging = false;
      this.rerender("judge");
    };
    input.addEventListener("keydown", (e) => e.key === "Enter" && run());
    const btn = button("Test", { kind: "primary", onclick: run });
    const d = this.preview;
    const ax = d?.axes;
    const axis = (k: keyof NonNullable<typeof ax>) => {
      const v = ax ? ax[k] : 0;
      return h("div", { class: "axis" }, h("span", { class: "dim" }, k[0].toUpperCase() + k.slice(1)), meter(v * 100, { tone: v > 0.6 ? "warn" : undefined, label: k }), h("span", { class: "mono t-small" }, v.toFixed(2)));
    };
    return card("Test a prompt",
      h("div", { class: "row-flex" }, input, btn),
      d ? [
        h("div", { class: "pick" },
          h("div", null, h("div", { class: "dim t-small" }, "Model"), h("div", { class: "t-head" }, d.alias, d.free ? h("span", { class: "tag" }, "free") : null)),
          h("div", null, h("div", { class: "dim t-small" }, "Level"), h("div", { class: "t-body bold" }, d.level)),
          h("div", null, h("div", { class: "dim t-small" }, "Effort"), h("div", { class: "t-body bold" }, d.effort)),
          h("div", null, h("div", { class: "dim t-small" }, "Took"), h("div", { class: "t-body bold" }, duration(d.elapsed_ms)))),
        h("div", { class: "axes" }, axis("scope"), axis("reasoning"), axis("ambiguity"), axis("risk"), axis("context"), axis("verify")),
        h("div", { class: "dim wrap-any" }, d.why, ` · via ${d.source}`),
        d.fallbacks.length ? h("div", { class: "dim t-small wrap-any" }, `Fallbacks: ${d.fallbacks.map(aliasOf).join(" → ")}`) : null,
        d.judge_error ? h("div", { class: "notice wrap-any" }, `Judge: ${d.judge_error}`) : null,
        d.questions.length ? h("div", { class: "notice wrap-any" }, `Would ask: ${d.questions.join(" · ")}`) : null,
      ] : h("div", { class: "dim t-small" }, "Level follows breadth, effort follows depth. They're picked separately."),
    );
  }

  private matrixBox() {
    const today = new Date().toDateString();
    const list = routes().filter((r) => new Date(r.ts).toDateString() === today);
    const all = routes();
    const last = all[all.length - 1];
    const cells = [h("div"), ...EFFORTS.map((e) => h("div", { class: "mx-head" }, e === "medium" ? "med" : e))];
    for (const l of LEVELS) {
      cells.push(h("div", { class: "mx-row" }, l));
      for (const e of EFFORTS) {
        const n = list.filter((r) => r.level === l && r.effort === e).length;
        const cur = last && last.level === l && last.effort === e;
        cells.push(h("div", { class: `mx-cell ${n ? "" : "zero"} ${cur ? "cur" : ""}`, title: cur ? "Last route" : undefined }, n ? String(n) : "·"));
      }
    }
    return card("Routes today",
      h("div", { class: "scroll-x" }, h("div", { class: "matrix" }, cells)),
      h("div", { class: "dim t-small" }, "Levels are capability, not vendor: any model that reaches a level can take it."));
  }

  private recentBox() {
    const list = routes().slice(-8).reverse();
    return card("Recent decisions",
      list.length
        ? h("div", { class: "decisions" }, list.map((r) => [
          h("span", { class: `ellipsis ${r.free ? "ok" : ""}`, title: `${r.alias} · ${r.effort}` }, `${r.alias} · ${r.effort}`),
          h("span", { class: "dim ellipsis", dir: "auto", title: r.prompt }, r.prompt)]))
        : empty("Nothing routed yet", "Decisions show here as prompts are sent."));
  }

  private settingsBox() {
    const c = store.config;
    const judgeOpts = Array.from(new Set([c.router.judge_model, ...c.router.catalog.filter((m) => m.enabled).map((m) => m.id), ...this.models]));
    return card("Routing",
      toggle("Router on", (x) => x.router.enabled, (x, v) => (x.router.enabled = v)),
      toggle("AI judge ranks prompts", (x) => x.router.judge_enabled, (x, v) => (x.router.judge_enabled = v), "Strong · medium when off or failing"),
      toggle("Prefer free models when one is good enough", (x) => x.router.prefer_free, (x, v) => (x.router.prefer_free = v)),
      toggle("Ask for more context when a prompt is vague", (x) => x.router.ask_when_unclear, (x, v) => (x.router.ask_when_unclear = v)),
      toggle("Learn from overrides", (x) => x.router.learn_from_overrides, (x, v) => (x.router.learn_from_overrides = v), "Your /picks become judge examples"),
      h("div", { class: "form" },
        h("label", { for: "judge-model" }, "Judge model"),
        h("select", {
          id: "judge-model", class: "field",
          onchange: (e: Event) => store.saveConfig((x) => (x.router.judge_model = (e.target as HTMLSelectElement).value)),
        }, ...judgeOpts.map((m) => h("option", { value: m, selected: m === c.router.judge_model ? "" : undefined }, m))),
        ...field("judge-timeout", "Timeout (ms)", c.router.judge_timeout_ms, (x, v) => (x.router.judge_timeout_ms = Math.max(500, Number(v) || 8000)), { type: "number", width: "120px" }),
        ...field("skip-short", "Skip under (chars)", c.router.skip_short_chars, (x, v) => (x.router.skip_short_chars = Math.max(0, Number(v) || 0)), { type: "number", width: "120px" }),
        ...field("unclear", "Ask at ambiguity ≥", c.router.unclear_threshold, (x, v) => (x.router.unclear_threshold = Math.min(1, Math.max(0, Number(v) || 0.7))), { type: "number", width: "120px" })),
    );
  }

  private extrasBox() {
    const c = store.config;
    const sub = (t: string) => h("div", { class: "label sub" }, t);
    return card("Context and safety",
      toggle("Auto-compact long sessions", (x) => x.compact.enabled, (x, v) => (x.compact.enabled = v)),
      h("div", { class: "form" },
        ...field("compact-at", "Compact at (tokens)", c.compact.threshold_tokens, (x, v) => (x.compact.threshold_tokens = Math.max(10000, Number(v) || 140000)), { type: "number", width: "120px" })),
      sub("Token saver · experimental"),
      toggle("On", (x) => x.optimize.enabled, (x, v) => (x.optimize.enabled = v)),
      toggle("Strip filler from prompts", (x) => x.optimize.compress_prompts, (x, v) => (x.optimize.compress_prompts = v), "Code is left untouched"),
      toggle("Ask for terse, caveman-style replies", (x) => x.optimize.terse_replies, (x, v) => (x.optimize.terse_replies = v)),
      sub("Safety filter"),
      toggle("Retry on the next model when a turn is declined", (x) => x.safety.fallback_on_refusal, (x, v) => (x.safety.fallback_on_refusal = v)),
      toggle("Allow that retry to go to opencode", (x) => x.safety.allow_opencode_downgrade, (x, v) => (x.safety.allow_opencode_downgrade = v)),
      sub("Spend caps · US$, 0 = no limit"),
      h("div", { class: "form" },
        ...field("cap-turn", "Most per Claude turn", c.safety.max_turn_usd, (x, v) => (x.safety.max_turn_usd = Math.max(0, Number(v) || 0)), { type: "number", width: "120px" }),
        ...field("cap-day", "Most per day", c.safety.max_day_usd, (x, v) => (x.safety.max_day_usd = Math.max(0, Number(v) || 0)), { type: "number", width: "120px" })),
      sub("opencode"),
      toggle("opencode on", (x) => x.opencode.enabled, (x, v) => (x.opencode.enabled = v)),
      toggle("Claude may hand side tasks to opencode subagents", (x) => x.opencode.allow_subagent, (x, v) => (x.opencode.allow_subagent = v)),
      toggle("Send effort as a model variant (#high)", (x) => x.opencode.use_variants, (x, v) => (x.opencode.use_variants = v)),
      h("div", { class: "form" },
        ...field("oc-key", "API key (paid models)", c.opencode.api_key ?? "", (x, v) => (x.opencode.api_key = v.trim() || null), { type: "password", placeholder: "Or set OPENCODE_API_KEY" })),
    );
  }

  private catalogBox() {
    const c = store.config;
    const save = (mut: (m: ModelEntry[]) => void) => store.saveConfig((x) => mut(x.router.catalog)).then(() => this.rerender("catalog"));
    // Edits find their entry by id, so a re-rank that adds models meanwhile can't misdirect them.
    const upd = (id: string, f: (e: ModelEntry) => void) => save((l) => { const e = l.find((x) => x.id === id); if (e) f(e); });
    const all = c.router.catalog;
    const shown = this.showAllModels ? all : all.slice(0, CATALOG_LIMIT);
    const rows = shown.map((m) =>
      h("div", { class: `cat-row ${m.unlisted || !m.enabled ? "off" : ""}` },
        switchEl(m.enabled, () => upd(m.id, (e) => (e.enabled = !e.enabled)), `Use ${m.alias}`),
        h("input", {
          class: "field", value: m.alias, "aria-label": `Alias for ${m.id}`,
          onchange: (ev: Event) => upd(m.id, (e) => (e.alias = (ev.target as HTMLInputElement).value.trim() || e.alias)),
        }),
        h("span", { class: "cat-id" },
          h("span", { class: "mono ellipsis", title: m.id }, m.id),
          m.unlisted ? h("span", { class: "warn t-small" }, "No longer free on Zen") : null),
        h("select", {
          class: "field", "aria-label": `Provider for ${m.alias}`,
          onchange: (ev: Event) => upd(m.id, (e) => (e.provider = (ev.target as HTMLSelectElement).value)),
        }, ...providerIds(m.provider).map((p) => h("option", { value: p, selected: p === m.provider ? "" : undefined }, p))),
        h("span", { class: "cat-level" },
          h("select", {
            class: "field", "aria-label": `Level for ${m.alias}`,
            // Choosing a level yourself pins it: ranking won't change it again.
            onchange: (ev: Event) => upd(m.id, (e) => {
              e.level = (ev.target as HTMLSelectElement).value as Level;
              e.pinned = true;
              e.level_by = "you";
              e.level_note = "";
            }),
          }, ...LEVELS.map((l) => h("option", { value: l, selected: l === m.level ? "" : undefined }, l))),
          levelSource(m, () => upd(m.id, (e) => { e.pinned = false; e.level_by = ""; e.level_note = ""; }))),
        h("label", { class: "mini-switch" }, h("span", null, "Free"), switchEl(m.free, () => upd(m.id, (e) => (e.free = !e.free)), `${m.alias} is free`)),
        button("", { kind: "plain", icon: "close", title: `Remove ${m.alias}`, onclick: () => save((l) => { const i = l.findIndex((x) => x.id === m.id); if (i >= 0) l.splice(i, 1); }) }),
      ));
    const add = h("input", { id: "add-model", class: "field", placeholder: "claude alias · opencode/model · codex/model · anthropic/claude-opus-5-5 · openrouter/vendor/model", list: "oc-models", "aria-label": "Model to add" });
    const dl = h("datalist", { id: "oc-models" }, ...this.models.map((m) => h("option", { value: m })));
    const rankBtn = button("Rank now", {
      onclick: async () => {
        rankBtn.textContent = "Ranking…";
        rankBtn.disabled = true;
        try {
          const r = await api.rankModels();
          const parts = [
            r.sync.added.length ? `Added ${r.sync.added.join(", ")}` : "",
            r.sync.turned_off.length ? `turned off ${r.sync.turned_off.join(", ")}` : "",
            r.ranked ? `${r.ranked} ranked by ${r.ranked_by === "judge" ? "the judge" : "metadata"}, ${r.changed} changed` : "nothing to rank",
            ...r.problems,
          ].filter(Boolean);
          toast(parts.join(" · "), r.problems.length ? "err" : "ok");
        } catch (e) {
          toast(String(e), "err");
        }
        store.config = await api.getConfig();
        this.rerender("catalog");
      },
    });
    return card("Model catalog",
      h("div", { class: "row-flex wrap" },
        rankBtn,
        h("span", { class: "dim t-small" }, "Checks opencode Zen for new or retired free models, then the judge ranks every automatic level. Every"),
        h("input", {
          class: "field", type: "number", min: "0", value: String(c.router.rank_every_hours), "aria-label": "Re-rank every N hours", style: { width: "70px" },
          onchange: (ev: Event) => store.saveConfig((x) => (x.router.rank_every_hours = Math.max(0, Math.round(Number((ev.target as HTMLInputElement).value)) || 0))),
        }),
        h("span", { class: "dim t-small" }, "hours (0 = only by hand)")),
      all.length
        ? h("div", { class: "scroll-x" }, group(...rows,
          shown.length < all.length ? h("button", { class: "row more-row", onclick: () => { this.showAllModels = true; this.rerender("catalog"); } }, `Show all (${all.length})`) : null))
        : empty("No models yet", "Add one below: a Claude alias, an opencode model or an API model."),
      h("div", { class: "row-flex" },
        add, dl,
        button("Add", {
          kind: "primary", icon: "plus",
          onclick: () => {
            const id = add.value.trim();
            if (!id) return;
            // The part before the first "/" names the provider: opencode, codex, or an API provider id.
            const head = id.includes("/") ? id.split("/")[0] : "claude";
            const provider = ["claude", "opencode", "codex"].includes(head) || c.providers.some((p) => p.id === head) ? head : "opencode";
            const free = provider === "opencode" && /free|pickle/.test(id);
            save((l) => l.push({ id, alias: id.split("/").pop()!.split("-")[0], provider, level: "mid", free, enabled: true, pinned: false, level_by: "", level_note: "", unlisted: false, efforts: [] }));
          },
        })),
      h("div", { class: "dim t-small" },
        "Claude levels are fixed by tier (Opus frontier, Sonnet strong, Haiku mid, whatever the version), and Codex's default is frontier. ",
        "Everything else is ranked by the judge from each model's published details and how it has done here. Pick a level yourself to pin it."));
  }

  private promptBox() {
    const ta = h("textarea", { id: "judge-prompt", class: "field mono", rows: 14, spellcheck: "false", "aria-label": "Judge system prompt" }) as HTMLTextAreaElement;
    api.getJudgePrompt().then((t) => (ta.value = t));
    return card("Judge prompt",
      h("div", { class: "dim t-small" }, "~/.routee/router/judge.md · the judge scores six axes and replies with JSON: axes, level, effort, why, questions."),
      ta,
      h("div", { class: "row-flex" },
        button("Save", { kind: "primary", onclick: () => api.saveJudgePrompt(ta.value).then(() => toast("Judge prompt saved", "ok")) }),
        button("Reset to default", { onclick: () => api.saveJudgePrompt("").then(() => api.getJudgePrompt()).then((t) => { ta.value = t; toast("Reset to default", "ok"); }) })));
  }
}

/** Providers a catalog model can use: Claude Code, the opencode CLI, and each API provider. */
function providerIds(current: string) {
  return Array.from(new Set(["claude", "opencode", "codex", ...store.config.providers.map((p) => p.id), current]));
}

/** Who set a level, with the reason on hover; a pinned level can be handed back to ranking. */
function levelSource(m: ModelEntry, unpin: () => void) {
  if (m.pinned) {
    return h("button", { class: "src-btn", title: "You set this level. Click to let ranking decide again.", onclick: unpin }, "Pinned");
  }
  const label: Record<string, string> = { judge: "Judge", metadata: "Estimate", family: "Fixed", codex: "Fixed", "": "Guess" };
  const cls = m.level_by === "judge" ? "" : m.level_by === "family" || m.level_by === "codex" ? "dim" : "warn";
  return h("span", { class: `src ${cls}`, title: m.level_note || undefined }, label[m.level_by] ?? m.level_by);
}

function aliasOf(id: string) {
  return store.config.router.catalog.find((m) => m.id === id)?.alias ?? id;
}
