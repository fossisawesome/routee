// The General and Advanced settings pages.
import { clear, h } from "../dom";
import { store } from "../state.svelte";
import { card, pageHeader } from "../ui";
import { field, toggle } from "./common";

export class GeneralView {
  el = h("div", { class: "page" });

  show() {
    const c = store.config;
    clear(this.el);
    this.el.append(h("div", { class: "page-inner" },
      pageHeader("General"),
      card("Chats",
        toggle("Show the model's thinking", (x) => x.show_thinking, (x, v) => (x.show_thinking = v), "Claude's thinking summaries and API models' reasoning"),
        toggle("Auto-compact long chats", (x) => x.compact.enabled, (x, v) => (x.compact.enabled = v)),
        h("div", { class: "form" },
          ...field("compact-at", "Compact at (tokens)", c.compact.threshold_tokens, (x, v) => (x.compact.threshold_tokens = Math.max(10000, Number(v) || 140000)), { type: "number", width: "120px" })))));
  }
}

export class AdvancedView {
  el = h("div", { class: "page" });

  show() {
    const c = store.config;
    clear(this.el);
    this.el.append(h("div", { class: "page-inner" },
      pageHeader("Advanced"),
      card("Spend caps · US$, 0 = no limit",
        h("div", { class: "form" },
          ...field("cap-turn", "Most per Claude turn", c.safety.max_turn_usd, (x, v) => (x.safety.max_turn_usd = Math.max(0, Number(v) || 0)), { type: "number", width: "120px" }),
          ...field("cap-day", "Most per day", c.safety.max_day_usd, (x, v) => (x.safety.max_day_usd = Math.max(0, Number(v) || 0)), { type: "number", width: "120px" }))),
      card("Safety filter",
        toggle("Retry on the next model when a turn is declined", (x) => x.safety.fallback_on_refusal, (x, v) => (x.safety.fallback_on_refusal = v)),
        toggle("Allow that retry to go to opencode", (x) => x.safety.allow_opencode_downgrade, (x, v) => (x.safety.allow_opencode_downgrade = v))),
      card("Token saver · experimental",
        toggle("On", (x) => x.optimize.enabled, (x, v) => (x.optimize.enabled = v)),
        toggle("Strip filler from prompts", (x) => x.optimize.compress_prompts, (x, v) => (x.optimize.compress_prompts = v), "Code is left untouched"),
        toggle("Ask for terse, caveman-style replies", (x) => x.optimize.terse_replies, (x, v) => (x.optimize.terse_replies = v))),
      card("Data",
        h("div", { class: "dim t-small wrap-any" }, `Data folder: ${store.tools?.routee_home ?? ""}`))));
  }
}
