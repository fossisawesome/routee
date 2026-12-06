// Router: test a prompt against the judge, edit the model catalog and routing settings.
import { api, type Decision, type Effort, type Level, type ModelEntry } from "../api";
import { bar, box, clear, h, span, toast } from "../dom";
import { store } from "../state";
import { field, toggle } from "./common";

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
  el = h("div", { class: "view" });
  private preview: Decision | null = null;
  private testText = "";
  private models: string[] = [];

  show() {
    this.render();
    api.opencodeModels().then((m) => {
      this.models = m;
    });
  }

  render() {
    // Saving a setting re-renders the view; keep the reader where they were.
    const top = this.el.scrollTop;
    clear(this.el);
    this.el.append(
      h("div", { class: "col" }, this.judgeBox(), this.matrixBox(), this.recentBox()),
      h("div", { class: "col" }, this.settingsBox(), this.extrasBox()),
      this.catalogBox(),
      this.promptBox(),
    );
    this.el.scrollTop = top;
  }

  private judgeBox() {
    const input = h("input", { id: "test-prompt", class: "field", placeholder: "type a prompt to see where it routes", value: this.testText });
    const run = async () => {
      this.testText = input.value;
      if (!input.value.trim()) return;
      btn.textContent = "judging…";
      try {
        this.preview = await api.routePreview(input.value, store.mode);
      } catch (e) {
        toast(String(e), "err");
      }
      this.render();
    };
    input.addEventListener("keydown", (e) => e.key === "Enter" && run());
    const btn = h("button", { class: "btn primary", onclick: run }, "test");
    const d = this.preview;
    const ax = d?.axes;
    const axis = (k: keyof NonNullable<typeof ax>) => {
      const v = ax ? ax[k] : 0;
      return h("div", null, span("dim", k.padEnd(10, " ")), " ", span(v > 0.6 ? "warn" : "ok", bar(v * 100)), ` ${v.toFixed(2)}`);
    };
    return box(`judge · ${store.config.router.judge_model}`, { class: "focus" },
      h("label", { for: "test-prompt", class: "dim" }, "test a prompt"),
      h("div", { class: "row", style: { flexWrap: "nowrap" } }, input, btn),
      d ? [
        h("div", { class: "axes", style: { marginTop: "8px" } },
          axis("scope"), axis("reasoning"), axis("ambiguity"), axis("risk"), axis("context"), axis("verify")),
        h("div", { class: "row", style: { borderTop: "1px solid var(--border)", paddingTop: "6px" } },
          span("dim", "level"), span("acc2", d.level),
          span("dim", "model"), span("acc2", d.alias), d.free ? span("ok", "free") : null,
          span("dim", "effort"), span("acc2", d.effort),
          span("dim", "via"), span("", d.source),
          span("dim", "took"), span("", `${(d.elapsed_ms / 1000).toFixed(1)}s`)),
        h("div", { class: "dim" }, `why: ${d.why}`),
        d.fallbacks.length ? h("div", { class: "dim" }, `fallbacks: ${d.fallbacks.map(aliasOf).join(" → ")}`) : null,
        d.judge_error ? h("div", { class: "warn" }, `judge: ${d.judge_error}`) : null,
        d.questions.length ? h("div", null, span("warn", "would ask: "), d.questions.join(" · ")) : null,
      ] : h("div", { class: "dim" }, "level follows breadth · effort follows depth · they are picked separately"),
    );
  }

  private matrixBox() {
    const today = new Date().toDateString();
    const list = routes().filter((r) => new Date(r.ts).toDateString() === today);
    const all = routes();
    const last = all[all.length - 1];
    const cells = [h("div"), ...EFFORTS.map((e) => h("div", { class: "dim" }, e === "medium" ? "med" : e))];
    for (const l of LEVELS) {
      cells.push(h("div", { style: { textAlign: "left" }, class: "acc2" }, l));
      for (const e of EFFORTS) {
        const n = list.filter((r) => r.level === l && r.effort === e).length;
        const cur = last && last.level === l && last.effort === e;
        cells.push(h("div", { class: `cell ${n ? "" : "zero"} ${cur ? "cur" : ""}` }, n ? (cur ? `▸ ${n}` : String(n)) : "·"));
      }
    }
    return box("level × effort · routes today", null,
      h("div", { class: "scroll-x" }, h("div", { class: "matrix" }, cells)),
      h("div", { class: "dim", style: { marginTop: "8px" } }, "levels are capability, not vendor · any model that reaches a level can take it"));
  }

  private recentBox() {
    const list = routes().slice(-8).reverse();
    return box("recent decisions", null,
      list.length ? list.map((r) =>
        h("div", null, span(r.free ? "ok" : "acc", `${r.alias}·${r.effort}`.padEnd(18, " ")), span("dim", r.prompt))) : span("dim", "nothing routed yet"));
  }

  private settingsBox() {
    const c = store.config;
    const judgeOpts = Array.from(new Set([c.router.judge_model, ...c.router.catalog.filter((m) => m.provider === "opencode").map((m) => m.id), ...this.models]));
    return box("router", null,
      toggle("router on", (x) => x.router.enabled, (x, v) => (x.router.enabled = v)),
      toggle("AI judge ranks prompts", (x) => x.router.judge_enabled, (x, v) => (x.router.judge_enabled = v), "heuristics when off or slow"),
      toggle("prefer free models when one is good enough", (x) => x.router.prefer_free, (x, v) => (x.router.prefer_free = v)),
      toggle("ask for more context when a prompt is vague", (x) => x.router.ask_when_unclear, (x, v) => (x.router.ask_when_unclear = v)),
      toggle("learn from overrides", (x) => x.router.learn_from_overrides, (x, v) => (x.router.learn_from_overrides = v), "your !picks become judge examples"),
      h("div", { class: "kv", style: { marginTop: "8px" } },
        h("label", { for: "judge-model" }, "judge model"),
        h("select", {
          id: "judge-model", class: "field",
          onchange: (e: Event) => store.saveConfig((x) => (x.router.judge_model = (e.target as HTMLSelectElement).value)),
        }, ...judgeOpts.map((m) => h("option", { value: m, selected: m === c.router.judge_model ? "" : undefined }, m))),
        ...field("judge-timeout", "timeout ms", c.router.judge_timeout_ms, (x, v) => (x.router.judge_timeout_ms = Math.max(500, Number(v) || 8000)), { type: "number", width: "110px" }),
        ...field("skip-short", "skip under chars", c.router.skip_short_chars, (x, v) => (x.router.skip_short_chars = Math.max(0, Number(v) || 0)), { type: "number", width: "110px" }),
        ...field("unclear", "ask at ambiguity ≥", c.router.unclear_threshold, (x, v) => (x.router.unclear_threshold = Math.min(1, Math.max(0, Number(v) || 0.7))), { type: "number", width: "110px" }),
        h("label", { for: "bias" }, "bias"),
        h("div", { class: "row", style: { flexWrap: "nowrap" } }, span("dim", "cheaper"),
          h("input", {
            id: "bias", type: "range", min: "0", max: "1", step: "0.05", value: String(c.router.bias),
            onchange: (e: Event) => store.saveConfig((x) => (x.router.bias = Number((e.target as HTMLInputElement).value))),
          }), span("dim", "smarter"))),
    );
  }

  private extrasBox() {
    const c = store.config;
    return box("context · tokens · safety", null,
      toggle("auto-compact long sessions", (x) => x.compact.enabled, (x, v) => (x.compact.enabled = v)),
      h("div", { class: "kv" },
        ...field("compact-at", "compact at tokens", c.compact.threshold_tokens, (x, v) => (x.compact.threshold_tokens = Math.max(10000, Number(v) || 140000)), { type: "number", width: "120px" })),
      h("div", { class: "dim", style: { marginTop: "6px" } }, "token saver · experimental"),
      toggle("on", (x) => x.optimize.enabled, (x, v) => (x.optimize.enabled = v)),
      toggle("strip filler from prompts (code untouched)", (x) => x.optimize.compress_prompts, (x, v) => (x.optimize.compress_prompts = v)),
      toggle("ask for terse, caveman-style replies", (x) => x.optimize.terse_replies, (x, v) => (x.optimize.terse_replies = v)),
      h("div", { class: "dim", style: { marginTop: "6px" } }, "safety filter"),
      toggle("retry on the next model when a turn is declined", (x) => x.safety.fallback_on_refusal, (x, v) => (x.safety.fallback_on_refusal = v)),
      toggle("allow that retry to go to opencode", (x) => x.safety.allow_opencode_downgrade, (x, v) => (x.safety.allow_opencode_downgrade = v)),
      h("div", { class: "dim", style: { marginTop: "6px" } }, "spend caps · US$, 0 = no limit"),
      h("div", { class: "kv" },
        ...field("cap-turn", "most per Claude turn", c.safety.max_turn_usd, (x, v) => (x.safety.max_turn_usd = Math.max(0, Number(v) || 0)), { type: "number", width: "120px" }),
        ...field("cap-day", "most per day", c.safety.max_day_usd, (x, v) => (x.safety.max_day_usd = Math.max(0, Number(v) || 0)), { type: "number", width: "120px" })),
      h("div", { class: "dim", style: { marginTop: "6px" } }, "opencode"),
      toggle("opencode on", (x) => x.opencode.enabled, (x, v) => (x.opencode.enabled = v)),
      toggle("Claude may hand side tasks to opencode subagents", (x) => x.opencode.allow_subagent, (x, v) => (x.opencode.allow_subagent = v)),
      toggle("send effort as a model variant (#high)", (x) => x.opencode.use_variants, (x, v) => (x.opencode.use_variants = v)),
      h("div", { class: "kv" },
        ...field("oc-key", "API key (paid models)", c.opencode.api_key ?? "", (x, v) => (x.opencode.api_key = v.trim() || null), { type: "password", placeholder: "or set OPENCODE_API_KEY" })),
    );
  }

  private catalogBox() {
    const c = store.config;
    const save = (mut: (m: ModelEntry[]) => void) => store.saveConfig((x) => mut(x.router.catalog)).then(() => this.render());
    // Edits find their entry by id, so a re-rank that adds models meanwhile can't misdirect them.
    const upd = (id: string, f: (e: ModelEntry) => void) => save((l) => { const e = l.find((x) => x.id === id); if (e) f(e); });
    const rows = c.router.catalog.map((m) =>
      h("tr", { class: m.unlisted ? "dim" : "" },
        h("td", null, h("button", {
          class: "check", role: "switch", "aria-checked": m.enabled ? "true" : "false", "aria-label": `use ${m.alias}`,
          onclick: () => upd(m.id, (e) => (e.enabled = !e.enabled)),
        }, span("mark", m.enabled ? "[x]" : "[ ]"))),
        h("td", null, h("input", {
          class: "field", value: m.alias, "aria-label": `alias for ${m.id}`, style: { width: "110px" },
          onchange: (ev: Event) => upd(m.id, (e) => (e.alias = (ev.target as HTMLInputElement).value.trim() || e.alias)),
        })),
        h("td", null, h("select", {
          class: "field", "aria-label": `provider for ${m.alias}`, style: { width: "130px" },
          onchange: (ev: Event) => upd(m.id, (e) => (e.provider = (ev.target as HTMLSelectElement).value)),
        }, ...providerIds(m.provider).map((p) => h("option", { value: p, selected: p === m.provider ? "" : undefined }, p)))),
        h("td", null, m.id, m.unlisted ? span("warn", " · no longer free on Zen") : null),
        h("td", null, h("div", { class: "row", style: { gap: "6px", flexWrap: "nowrap" } },
          h("select", {
            class: "field", "aria-label": `level for ${m.alias}`, style: { width: "110px" },
            // Choosing a level yourself pins it: ranking won't change it again.
            onchange: (ev: Event) => upd(m.id, (e) => {
              e.level = (ev.target as HTMLSelectElement).value as Level;
              e.pinned = true;
              e.level_by = "you";
              e.level_note = "";
            }),
          }, ...LEVELS.map((l) => h("option", { value: l, selected: l === m.level ? "" : undefined }, l))),
          levelSource(m, () => upd(m.id, (e) => { e.pinned = false; e.level_by = ""; e.level_note = ""; })))),
        h("td", null, h("button", {
          class: "check", role: "switch", "aria-checked": m.free ? "true" : "false", "aria-label": `${m.alias} is free`,
          onclick: () => upd(m.id, (e) => (e.free = !e.free)),
        }, span("mark", m.free ? "[x]" : "[ ]"), " free")),
        h("td", null, h("button", { class: "link", onclick: () => save((l) => { const i = l.findIndex((x) => x.id === m.id); if (i >= 0) l.splice(i, 1); }) }, "remove")),
      ));
    const add = h("input", { id: "add-model", class: "field", placeholder: "claude alias · opencode/model · codex/model · anthropic/claude-opus-5-5 · openrouter/vendor/model", list: "oc-models" });
    const dl = h("datalist", { id: "oc-models" }, ...this.models.map((m) => h("option", { value: m })));
    const rankBtn = h("button", {
      class: "btn",
      onclick: async () => {
        rankBtn.textContent = "ranking…";
        rankBtn.setAttribute("disabled", "");
        try {
          const r = await api.rankModels();
          const parts = [
            r.sync.added.length ? `added ${r.sync.added.join(", ")}` : "",
            r.sync.turned_off.length ? `turned off ${r.sync.turned_off.join(", ")}` : "",
            r.ranked ? `${r.ranked} ranked by ${r.ranked_by === "judge" ? "the judge" : "metadata"}, ${r.changed} changed` : "nothing to rank",
            ...r.problems,
          ].filter(Boolean);
          toast(parts.join(" · "), r.problems.length ? "err" : "ok");
        } catch (e) {
          toast(String(e), "err");
        }
        store.config = await api.getConfig();
        this.render();
      },
    }, "rank now");
    return box("model catalog · every provider on equal terms", { style: { flexBasis: "100%" } },
      h("div", { class: "row", style: { marginBottom: "8px" } },
        rankBtn,
        span("dim", "checks opencode Zen for new or retired free models, then the judge ranks every automatic level · every"),
        h("input", {
          class: "field", type: "number", min: "0", value: String(c.router.rank_every_hours), "aria-label": "re-rank every N hours", style: { width: "70px" },
          onchange: (ev: Event) => store.saveConfig((x) => (x.router.rank_every_hours = Math.max(0, Math.round(Number((ev.target as HTMLInputElement).value)) || 0))),
        }),
        span("dim", "hours (0 = only by hand)")),
      h("div", { class: "scroll-x" },
        h("table", { class: "tui", style: { minWidth: "900px" } },
          h("thead", null, h("tr", null, ...["on", "alias", "provider", "id", "handles up to", "cost", ""].map((t) => h("th", null, t)))),
          h("tbody", null, rows))),
      h("div", { class: "row", style: { marginTop: "10px", flexWrap: "nowrap" } },
        h("label", { for: "add-model", class: "dim" }, "add"), add, dl,
        h("button", {
          class: "btn primary", style: { whiteSpace: "nowrap", flexShrink: "0" },
          onclick: () => {
            const id = add.value.trim();
            if (!id) return;
            // The part before the first "/" names the provider: opencode, codex, or an API provider id.
            const head = id.includes("/") ? id.split("/")[0] : "claude";
            const provider = ["claude", "opencode", "codex"].includes(head) || c.providers.some((p) => p.id === head) ? head : "opencode";
            const free = provider === "opencode" && /free|pickle/.test(id);
            save((l) => l.push({ id, alias: id.split("/").pop()!.split("-")[0], provider, level: "mid", free, enabled: true, pinned: false, level_by: "", level_note: "", unlisted: false, efforts: [] }));
          },
        }, "+ add")),
      h("div", { class: "dim" },
        "Claude levels are fixed by tier (Opus frontier, Sonnet strong, Haiku mid, whatever the version), and Codex's default is frontier. ",
        "Everything else is ranked by the judge from each model's published details and how it has done here. Pick a level yourself to pin it."));
  }

  private promptBox() {
    const ta = h("textarea", { id: "judge-prompt", class: "field", rows: 14, spellcheck: "false" }) as HTMLTextAreaElement;
    api.getJudgePrompt().then((t) => (ta.value = t));
    return box("judge system prompt · ~/.routee/router/judge.md", { style: { flexBasis: "100%" } },
      h("label", { for: "judge-prompt", class: "dim" }, "the judge scores six axes and replies with JSON: axes, level, effort, why, questions"),
      ta,
      h("div", { class: "row" },
        h("button", { class: "btn primary", onclick: () => api.saveJudgePrompt(ta.value).then(() => toast("judge prompt saved", "ok")) }, "save"),
        h("button", { class: "btn", onclick: () => api.saveJudgePrompt("").then(() => api.getJudgePrompt()).then((t) => { ta.value = t; toast("reset to default", "ok"); }) }, "reset to default")));
  }
}

/** Providers a catalog model can use: Claude Code, the opencode CLI, and each API provider. */
function providerIds(current: string) {
  return Array.from(new Set(["claude", "opencode", "codex", ...store.config.providers.map((p) => p.id), current]));
}

/** Who set a level, with the reason on hover; a pinned level can be handed back to ranking. */
function levelSource(m: ModelEntry, unpin: () => void) {
  if (m.pinned) {
    return h("button", { class: "link", title: "you set this level · click to let ranking decide again", onclick: unpin }, "pinned ↺");
  }
  const label: Record<string, string> = { judge: "judge", metadata: "estimate", family: "fixed", codex: "fixed", "": "starting guess" };
  const cls = m.level_by === "judge" ? "acc2" : m.level_by === "family" || m.level_by === "codex" ? "dim" : "warn";
  return h("span", { class: cls, title: m.level_note || undefined }, label[m.level_by] ?? m.level_by);
}

function aliasOf(id: string) {
  return store.config.router.catalog.find((m) => m.id === id)?.alias ?? id;
}
