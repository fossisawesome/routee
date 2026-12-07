// A tiny element builder. Text always goes through textContent, never innerHTML.

type Child = Node | string | number | null | undefined | false | Child[];
type Attrs = Record<string, any>;

export function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  attrs: Attrs | null = null,
  ...children: Child[]
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  if (attrs) {
    for (const [k, v] of Object.entries(attrs)) {
      if (v === undefined || v === null || v === false) continue;
      if (k === "class") el.className = v;
      else if (k === "style" && typeof v === "object") Object.assign(el.style, v);
      else if (k.startsWith("on") && typeof v === "function") el.addEventListener(k.slice(2).toLowerCase(), v);
      else if (k === "value") (el as any).value = v;
      else if (k === "checked") (el as any).checked = v;
      else el.setAttribute(k, v === true ? "" : String(v));
    }
  }
  append(el, children);
  return el;
}

function append(el: Node, children: Child[]) {
  for (const c of children) {
    if (c === null || c === undefined || c === false) continue;
    if (Array.isArray(c)) append(el, c);
    else if (c instanceof Node) el.appendChild(c);
    else el.appendChild(document.createTextNode(String(c)));
  }
}

/** A box with its label sitting on the top border, TUI style. */
export function box(label: string | Node, attrs: Attrs | null, ...children: Child[]) {
  const a = { ...(attrs ?? {}) };
  a.class = `box ${a.class ?? ""}`.trim();
  return h("section", a, h("span", { class: "box-label" }, label), ...children);
}

export function span(cls: string, ...children: Child[]) {
  return h("span", { class: cls }, ...children);
}

/** A ten-cell text bar like ████░░░░░░. */
export function bar(pct: number, cells = 10) {
  const n = Math.max(0, Math.min(cells, Math.round((pct / 100) * cells)));
  return "█".repeat(n) + "░".repeat(cells - n);
}

export function clear(el: Element) {
  while (el.firstChild) el.removeChild(el.firstChild);
}

export { ago, cost, duration, kfmt, until } from "./format";

export function toast(text: string, level: "ok" | "err" | "dim" = "dim") {
  const t = h("div", { class: `toast ${level}`, role: "status" }, text);
  document.body.appendChild(t);
  setTimeout(() => t.remove(), 3200);
}
