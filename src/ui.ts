// The building blocks of the design view, the one view still built by hand. Text always goes through textContent.
import { h } from "./dom";
import { icon, type IconName } from "./icons";

export { icon, type IconName };

type Child = Node | string | number | null | undefined | false | Child[];

/** A section with an optional small uppercase label above a rounded surface. */
export function card(title: string | null, ...children: Child[]): HTMLElement {
  return h("section", { class: "card" },
    title ? h("h3", { class: "label" }, title) : null,
    h("div", { class: "card-body" }, ...children));
}

/** An inset grouped list: rows on one surface with hairline separators. */
export function group(...rows: Child[]): HTMLElement {
  return h("div", { class: "group" }, ...rows);
}

export interface RowOpts {
  label: Child;
  detail?: Child;
  lead?: Child;
  trailing?: Child;
  onclick?: () => void;
  title?: string;
  current?: boolean;
  dir?: "auto";
}

/** One list row. Label and detail ellipsise; trailing controls never shrink. */
export function row(o: RowOpts): HTMLElement {
  const pressable = !!o.onclick;
  return h("div", {
    class: "list-item",
    role: pressable ? "button" : undefined,
    tabindex: pressable ? "0" : undefined,
    title: o.title,
    "aria-current": o.current ? "true" : undefined,
    onclick: o.onclick,
    onkeydown: pressable ? (e: KeyboardEvent) => {
      if ((e.key === "Enter" || e.key === " ") && e.target === e.currentTarget) { e.preventDefault(); o.onclick!(); }
    } : undefined,
  },
    o.lead != null && o.lead !== false ? h("span", { class: "row-lead" }, o.lead) : null,
    h("span", { class: "row-text" },
      h("span", { class: "row-label", dir: o.dir }, o.label),
      o.detail != null && o.detail !== false && o.detail !== "" ? h("span", { class: "row-detail", dir: o.dir }, o.detail) : null),
    o.trailing != null && o.trailing !== false ? h("span", { class: "row-trail", onclick: (e: Event) => pressable && e.stopPropagation() }, o.trailing) : null);
}

export type DotState = "run" | "wait" | "ask" | "err" | "new" | "ok" | "idle";
export function dot(state: DotState, title?: string): HTMLElement {
  return h("span", { class: `dot ${state}`, title, role: title ? "img" : undefined, "aria-label": title });
}

export interface ButtonOpts {
  kind?: "primary" | "secondary" | "danger" | "plain";
  onclick?: (e: MouseEvent) => void;
  title?: string;
  disabled?: boolean;
  icon?: IconName;
  type?: "button" | "submit";
}
export function button(label: Child, o: ButtonOpts = {}): HTMLButtonElement {
  const kind = o.kind && o.kind !== "secondary" ? o.kind : "";
  const onlyIcon = o.icon && (label === null || label === "");
  return h("button", {
    class: `btn ${kind} ${onlyIcon ? "icon" : ""}`.trim(), type: o.type ?? "button",
    title: o.title, "aria-label": onlyIcon ? o.title : undefined, disabled: o.disabled, onclick: o.onclick,
  }, o.icon ? icon(o.icon, 16) : null, label);
}

export function textInput(o: { value?: string; placeholder?: string; type?: string; id?: string; mono?: boolean; width?: string; onchange?: (v: string) => void; oninput?: (v: string) => void; ariaLabel?: string }): HTMLInputElement {
  return h("input", {
    class: `field ${o.mono ? "mono" : ""}`.trim(), id: o.id, type: o.type ?? "text", value: o.value ?? "", placeholder: o.placeholder,
    "aria-label": o.ariaLabel, style: o.width ? { width: o.width } : undefined,
    onchange: o.onchange ? (e: Event) => o.onchange!((e.target as HTMLInputElement).value) : undefined,
    oninput: o.oninput ? (e: Event) => o.oninput!((e.target as HTMLInputElement).value) : undefined,
  });
}

export function selectEl(o: { options: { value: string; label: string }[]; value: string; id?: string; onchange: (v: string) => void; ariaLabel?: string; width?: string }): HTMLSelectElement {
  const s = h("select", { class: "field", id: o.id, "aria-label": o.ariaLabel, style: o.width ? { width: o.width } : undefined, onchange: (e: Event) => o.onchange((e.target as HTMLSelectElement).value) },
    ...o.options.map((x) => h("option", { value: x.value }, x.label)));
  s.value = o.value;
  return s;
}

/** A quiet empty state. */
export function empty(title: string, hint?: string): HTMLElement {
  return h("div", { class: "empty" }, h("div", { class: "empty-title" }, title), hint ? h("div", null, hint) : null);
}
