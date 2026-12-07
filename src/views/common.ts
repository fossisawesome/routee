// Small controls shared by the settings-style views.
import type { Config } from "../api";
import { h } from "../dom";
import { store } from "../state";
import { button, switchEl, switchRow } from "../ui";

/** A switch bound to a config value, with its label and an optional hint. */
export function toggle(label: string, get: (c: Config) => boolean, set: (c: Config, v: boolean) => void, hint?: string) {
  return switchRow(label, get(store.config), (v) => store.saveConfig((c) => set(c, v)), hint);
}

/** A labelled text or number field that saves on change. */
export function field(
  id: string,
  label: string,
  value: string | number,
  save: (c: Config, v: string) => void,
  opts: { type?: string; placeholder?: string; width?: string } = {},
) {
  const input = h("input", {
    id,
    class: "field",
    type: opts.type ?? "text",
    value: String(value ?? ""),
    placeholder: opts.placeholder,
    style: opts.width ? { width: opts.width } : undefined,
    onchange: (e: Event) => store.saveConfig((c) => save(c, (e.target as HTMLInputElement).value)),
  });
  return [h("label", { for: id }, label), input];
}

function lineCount(text: string) {
  const n = text.trim().split("\n").length;
  return `${n} line${n === 1 ? "" : "s"}`;
}

/** A finished thinking block: folded to one line until opened. Hidden with the rest when thinking is off. */
export function thinkingEl(text: string) {
  return h("details", { class: "msg-thinking" },
    h("summary", null, h("span", null, "Thinking"), h("span", { class: "dim" }, ` · ${lineCount(text)}`)),
    h("div", { class: "thinking-body", dir: "auto" }, text.trim()));
}

/** Thinking as it streams in: open, but foldable like a finished block. Replaced by
 * `thinkingEl` when the block is done (folded, or open if the user left this one open). */
export function liveThinkingEl() {
  const el: HTMLDetailsElement = h("details", { class: "msg-thinking live", open: true },
    h("summary", {
      // Only the user's own clicks count (the toggle event also fires for the initial open).
      onclick: () => setTimeout(() => (el.dataset.touched = el.open ? "open" : "closed")),
    }, h("span", { class: "dot run" }), h("span", null, "Thinking…")),
    h("div", { class: "thinking-body", dir: "auto" }));
  return el;
}

/** Swaps a live thinking block for the finished one, keeping it open if the user opened it. */
export function finishThinking(live: HTMLElement, text: string) {
  if (!text.trim()) return live.remove();
  const done = thinkingEl(text);
  if (live.dataset.touched === "open") done.setAttribute("open", "");
  live.replaceWith(done);
}

/** The composer switch that shows or hides the model's thinking (saved in config). */
export function thinkingButton() {
  const sw = switchEl(!!store.config?.show_thinking, (v) => store.saveConfig((c) => (c.show_thinking = v)), "Show thinking");
  const wrap = h("label", {
    class: "mini-switch",
    title: "Show the model's thinking where it's given: Claude's thinking summaries and API models' reasoning",
    onclick: (e: Event) => { if (e.target !== sw) { e.preventDefault(); sw.click(); } },
  }, h("span", null, "Thinking"), sw);
  store.on(() => sw.setAttribute("aria-checked", store.config?.show_thinking ? "true" : "false"));
  return wrap;
}

export function header(title: string, back: () => void) {
  return h("div", { class: "page-head" },
    h("h2", { class: "t-head" }, title), h("span", { class: "spacer" }),
    button("Back", { kind: "plain", title: "Esc", onclick: back }));
}
