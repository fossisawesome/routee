// The building blocks of the design view, the one view still built by hand. Text always goes through textContent.
import { h } from "./dom";
import { icon, type IconName } from "./icons";
import { anchorList, step, typeahead } from "./select";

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

/** routee's own dropdown for the design view: the same look and keys as components/Select.svelte. */
export function selectEl(o: { options: { value: string; label: string; disabled?: boolean }[]; value: string; id?: string; onchange: (v: string) => void; ariaLabel?: string; width?: string }): HTMLElement {
  const uid = `sel-${Math.random().toString(36).slice(2, 8)}`;
  let value = o.value;
  let list: HTMLElement | null = null;
  let active = -1;
  let typed = "";
  let typedAt = 0;
  const label = h("span", { class: "sel-value ellipsis" }, o.options.find((x) => x.value === value)?.label ?? "");
  const t = h("button", { type: "button", id: o.id, class: "field sel", role: "combobox", "aria-label": o.ariaLabel, "aria-haspopup": "listbox", "aria-expanded": "false", style: o.width ? { width: o.width } : undefined },
    label, h("span", { class: "sel-caret" }, icon("chevron", 14)));

  function mark(i: number) {
    active = i;
    if (!list) return;
    list.querySelectorAll<HTMLElement>(".sel-opt").forEach((el, j) => el.classList.toggle("on", j === i));
    list.querySelector<HTMLElement>(`[data-i="${i}"]`)?.scrollIntoView({ block: "nearest" });
    if (i >= 0) t.setAttribute("aria-activedescendant", `${uid}-${i}`);
    else t.removeAttribute("aria-activedescendant");
  }

  function close(refocus = true) {
    if (!list) return;
    list.remove();
    list = null;
    t.setAttribute("aria-expanded", "false");
    t.removeAttribute("aria-activedescendant");
    window.removeEventListener("keydown", keys, true);
    window.removeEventListener("mousedown", outside, true);
    window.removeEventListener("scroll", follow, true);
    window.removeEventListener("resize", gone);
    window.removeEventListener("blur", gone);
    if (refocus) t.focus();
  }
  const gone = () => close(false);

  function pick(i: number) {
    const x = o.options[i];
    if (!x || x.disabled) return;
    close();
    if (x.value !== value) {
      value = x.value;
      label.textContent = x.label;
      o.onchange(x.value);
    }
  }

  function show() {
    if (list || !o.options.length) return;
    const cur = o.options.findIndex((x) => x.value === value);
    list = h("div", { class: "popover sel-list", role: "listbox", tabindex: "-1", "aria-label": o.ariaLabel, onmousedown: (e: Event) => e.preventDefault() },
      o.options.map((x, i) => h("button", { type: "button", tabindex: "-1", id: `${uid}-${i}`, "data-i": String(i), role: "option",
        class: "sel-opt", "aria-selected": String(x.value === value), "aria-disabled": x.disabled ? "true" : undefined,
        onpointerenter: () => { if (!x.disabled) mark(i); }, onclick: () => pick(i) }, x.label)));
    t.after(list);
    t.setAttribute("aria-expanded", "true");
    mark(cur >= 0 && !o.options[cur].disabled ? cur : step(o.options, -1, 1));
    anchorList(t, list);
    window.addEventListener("keydown", keys, true);
    window.addEventListener("mousedown", outside, true);
    window.addEventListener("scroll", follow, true);
    window.addEventListener("resize", gone);
    window.addEventListener("blur", gone);
  }

  // While the list is up, the keys belong to it.
  function keys(e: KeyboardEvent) {
    if (!list || (e.altKey && e.key === "F4")) return;
    if (e.key === "Tab") return close(false);
    e.preventDefault();
    e.stopImmediatePropagation();
    if (e.key === "ArrowDown") mark(step(o.options, active, 1));
    else if (e.key === "ArrowUp") mark(step(o.options, active, -1));
    else if (e.key === "Home") mark(step(o.options, -1, 1));
    else if (e.key === "End") mark(step(o.options, -1, -1));
    else if (e.key === "Enter" || e.key === " ") pick(active);
    else if (e.key === "Escape") close();
    else if (e.key.length === 1) {
      const now = Date.now();
      typed = now - typedAt > 600 ? e.key : typed + e.key;
      typedAt = now;
      const i = typeahead(o.options, typed, active);
      if (i >= 0) mark(i);
    }
  }

  function outside(e: Event) {
    if (list && !list.contains(e.target as Node) && !t.contains(e.target as Node)) close(false);
  }

  function follow(e: Event) {
    if (!t.isConnected) return close(false);
    if (list && !list.contains(e.target as Node)) anchorList(t, list);
  }

  t.addEventListener("click", () => (list ? close() : show()));
  t.addEventListener("keydown", (e) => {
    if (!list && ["ArrowDown", "ArrowUp", "Enter", " "].includes(e.key)) {
      e.preventDefault();
      show();
    }
  });
  return t;
}

/** A quiet empty state. */
export function empty(title: string, hint?: string): HTMLElement {
  return h("div", { class: "empty" }, h("div", { class: "empty-title" }, title), hint ? h("div", null, hint) : null);
}
