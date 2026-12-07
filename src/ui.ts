// The building blocks every view is made of. Text always goes through textContent.
import { h } from "./dom";
import { meterCells } from "./format";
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
    class: "row",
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

/** A pill switch. */
export function switchEl(on: boolean, onchange: (v: boolean) => void, label: string): HTMLButtonElement {
  const b = h("button", { class: "switch", type: "button", role: "switch", "aria-checked": on ? "true" : "false", "aria-label": label });
  b.addEventListener("click", () => {
    const next = b.getAttribute("aria-checked") !== "true";
    b.setAttribute("aria-checked", next ? "true" : "false");
    onchange(next);
  });
  return b;
}

/** A switch with its label and an optional hint, as one clickable line. */
export function switchRow(label: string, on: boolean, onchange: (v: boolean) => void, hint?: string): HTMLElement {
  const sw = switchEl(on, onchange, label);
  return h("label", { class: "switch-row", onclick: (e: Event) => { if (e.target !== sw) { e.preventDefault(); sw.click(); } } },
    h("span", { class: "switch-text" }, h("span", null, label), hint ? h("div", { class: "dim t-small" }, hint) : null),
    sw);
}

/** A segmented control. */
export function segmented<T extends string>(options: { value: T; label: string; title?: string }[], value: T, onchange: (v: T) => void): HTMLElement {
  const wrap = h("div", { class: "seg", role: "group" });
  for (const o of options) {
    wrap.appendChild(h("button", {
      type: "button", title: o.title, "aria-pressed": o.value === value ? "true" : "false",
      onclick: () => {
        for (const b of wrap.children) b.setAttribute("aria-pressed", "false");
        wrap.children[options.indexOf(o)].setAttribute("aria-pressed", "true");
        onchange(o.value);
      },
    }, o.label));
  }
  return wrap;
}

/** A thin bar, or a ten-dot matrix with `dots`. Any value above zero shows. */
export function meter(pct: number, opts: { dots?: boolean; tone?: "ok" | "warn" | "err"; label?: string } = {}): HTMLElement {
  const tone = opts.tone ?? "";
  const aria = { role: "meter", "aria-valuemin": "0", "aria-valuemax": "100", "aria-valuenow": String(Math.round(Math.max(0, Math.min(100, pct)))), "aria-label": opts.label };
  if (opts.dots) {
    const n = meterCells(pct, 10);
    return h("span", { class: `dots ${tone}`, ...aria }, ...Array.from({ length: 10 }, (_, i) => h("i", { class: i < n ? "on" : "" })));
  }
  const w = pct > 0 ? Math.max(4, Math.min(100, pct)) : 0;
  return h("span", { class: `meter ${tone}`, ...aria }, h("i", { style: { width: `${w}%` } }));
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

/** A view's page header: large title, optional trailing controls. */
export function pageHeader(title: string, ...trailing: Child[]): HTMLElement {
  return h("header", { class: "page-head" }, h("h1", { class: "t-title" }, title), h("span", { class: "spacer" }), ...trailing);
}
