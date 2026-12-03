// Small controls shared by the settings-style views.
import type { Config } from "../api";
import { h, span } from "../dom";
import { store } from "../state";

/** A `[x] label` toggle bound to a config value. */
export function toggle(label: string, get: (c: Config) => boolean, set: (c: Config, v: boolean) => void, hint?: string) {
  const on = get(store.config);
  return h("button", {
    class: "check",
    role: "switch",
    "aria-checked": on ? "true" : "false",
    onclick: () => store.saveConfig((c) => set(c, !get(c))),
  }, span("mark", on ? "[x]" : "[ ]"), " ", label, hint ? span("dim", ` · ${hint}`) : null);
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

/** A finished thinking block: folded to one line until opened. Hidden with the rest when thinking is off. */
export function thinkingEl(text: string) {
  const lines = text.trim().split("\n").length;
  return h("details", { class: "msg-thinking" },
    h("summary", null, span("dim", `◇ thinking · ${lines} line${lines === 1 ? "" : "s"}`)),
    h("div", { class: "thinking-body" }, text.trim()));
}

/** Thinking as it streams in, shown open; replaced by `thinkingEl` when the block is done. */
export function liveThinkingEl() {
  return h("div", { class: "msg-thinking live" }, span("dim", "◇ thinking…"), h("div", { class: "thinking-body" }));
}

/** The composer button that turns thinking on and off (saved in config, for sessions and chats alike). */
export function thinkingButton() {
  const b = h("button", {
    class: "mode-btn",
    type: "button",
    title: "Show the model's thinking where it's given: Claude's thinking summaries and API models' reasoning",
    onclick: () => store.saveConfig((c) => (c.show_thinking = !c.show_thinking)),
  });
  const render = () => {
    const on = !!store.config?.show_thinking;
    b.textContent = on ? "◇ thinking shown" : "◇ thinking hidden";
    b.setAttribute("aria-pressed", on ? "true" : "false");
    b.style.color = on ? "var(--accent2)" : "var(--dim)";
  };
  store.on(render);
  render();
  return b;
}

export function header(title: string, back: () => void) {
  return h("div", { class: "row", style: { flexBasis: "100%" } },
    span("bold", title), span("spacer"),
    h("button", { class: "link", onclick: back }, "esc back"));
}
