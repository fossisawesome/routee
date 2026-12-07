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

// ---------- toasts ----------
// One stack, newest at the bottom, at most three. They enter and leave from the bottom edge.
// Hovering pauses every timer; errors stay until clicked; a hidden window pauses timers too.

const MAX_TOASTS = 3;
let stack: HTMLElement | null = null;

interface Live { el: HTMLElement; left: number; started: number; timer: number | null }
const live: Live[] = [];
let paused = false;

function toastStack() {
  if (stack && stack.isConnected) return stack;
  stack = h("div", { class: "toasts", "aria-live": "polite", "aria-relevant": "additions" });
  stack.addEventListener("pointerenter", () => setPaused(true));
  stack.addEventListener("pointerleave", () => setPaused(false));
  document.body.appendChild(stack);
  return stack;
}

function setPaused(p: boolean) {
  if (paused === p) return;
  paused = p;
  for (const t of live) {
    if (t.left === Infinity) continue;
    if (p && t.timer !== null) {
      clearTimeout(t.timer);
      t.timer = null;
      t.left -= performance.now() - t.started;
    } else if (!p) arm(t);
  }
}

function arm(t: Live) {
  t.started = performance.now();
  t.timer = window.setTimeout(() => dismiss(t), Math.max(400, t.left));
}

function dismiss(t: Live) {
  const i = live.indexOf(t);
  if (i < 0) return;
  live.splice(i, 1);
  if (t.timer !== null) clearTimeout(t.timer);
  t.el.classList.add("leaving");
  setTimeout(() => t.el.remove(), 150);
}

document.addEventListener("visibilitychange", () => setPaused(document.hidden));

export function toast(text: string, level: "ok" | "err" | "dim" = "dim") {
  const el = h("div", { class: `toast ${level} entering`, role: level === "err" ? "alert" : "status", title: level === "err" ? "Click to dismiss" : undefined },
    level === "dim" ? null : h("span", { class: `dot ${level}` }), h("span", null, text));
  const t: Live = { el, left: level === "err" ? Infinity : 3200, started: 0, timer: null };
  if (level === "err") el.addEventListener("click", () => dismiss(t));
  toastStack().appendChild(el);
  live.push(t);
  while (live.length > MAX_TOASTS) dismiss(live[0]);
  requestAnimationFrame(() => requestAnimationFrame(() => el.classList.remove("entering")));
  if (t.left !== Infinity && !paused) arm(t);
}
