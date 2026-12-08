// Dialogs that leave the title bar working. A browser modal (showModal) makes the whole window
// inert, so these open as ordinary dialogs in their own layer, over a backdrop that starts under the
// bar, and make the app behind them inert themselves.
import { untrack } from "svelte";

export interface ModalOpts {
  /** Stays above every other dialog, whichever opened first (approvals). */
  top?: boolean;
  /** Esc, unless the dialog handled the key itself. */
  escape?: () => void;
  /** A click on the backdrop. */
  backdrop?: () => void;
}

interface Open {
  d: HTMLDialogElement;
  shade: HTMLElement;
  top: boolean;
  /** Where focus was, to give it back. */
  from: HTMLElement | null;
}

const FOCUSABLE = "button, input, textarea, select, a[href], [tabindex]";
const open: Open[] = [];
let el: HTMLElement | undefined;
let opening = () => {};

/** For what floats over everything (the right-click menu) and must go when a dialog comes. */
export const whenModalOpens = (fn: () => void) => (opening = fn);

/** Where every dialog lives: outside #app, which is inert while one is open. */
export function layer(): HTMLElement {
  if (!el) {
    el = document.createElement("div");
    el.id = "layers";
    document.body.appendChild(el);
    // A press outside the front dialog (backdrop, title bar, a toast) must not take focus from it:
    // its keys would stop working.
    window.addEventListener("mousedown", (e) => {
      const f = front();
      if (f && !f.d.contains(e.target as Node)) e.preventDefault();
    }, true);
  }
  return el;
}

const front = (): Open | undefined => [...open].reverse().find((o) => o.top) ?? open[open.length - 1];

/** Stacks the dialogs, front last, and leaves only the front one usable. */
function arrange() {
  const f = front();
  const app = document.getElementById("app");
  if (app) app.inert = !!f;
  [...open.filter((o) => !o.top), ...open.filter((o) => o.top)].forEach((o, i) => {
    o.d.inert = o.shade.inert = o !== f;
    o.shade.style.zIndex = String(40 + i * 2);
    o.d.style.zIndex = String(41 + i * 2);
  });
}

const focusable = (d: HTMLElement) =>
  Array.from(d.querySelectorAll<HTMLElement>(FOCUSABLE)).filter((x) => x.tabIndex >= 0 && !(x as HTMLButtonElement).disabled);

/** Keys must reach the front dialog: puts focus back in it if it has strayed. */
function keep(prefer: HTMLElement | null) {
  const f = front();
  if (!f || f.d.contains(document.activeElement)) return;
  (prefer && f.d.contains(prefer) ? prefer : (focusable(f.d)[0] ?? f.d)).focus();
}

/** Tab goes round inside the dialog. */
function wrap(d: HTMLElement, e: KeyboardEvent) {
  if (e.key !== "Tab") return;
  const all = focusable(d);
  const i = all.indexOf(document.activeElement as HTMLElement);
  const next = e.shiftKey ? (i <= 0 ? all[all.length - 1] : null) : i < 0 || i === all.length - 1 ? all[0] : null;
  if (!next && all.length) return;
  e.preventDefault();
  next?.focus();
}

/** A copy that fades away while the real one closes at once, so no key or click waits for it. It has
 * no `open` attribute (shortcuts look for that), takes no input and sits under any new dialog. */
function fadeOut(el: HTMLElement) {
  const g = el.cloneNode(true) as HTMLElement;
  g.style.display = getComputedStyle(el).display;
  g.removeAttribute("open");
  g.removeAttribute("aria-label");
  g.classList.remove("fade");
  g.classList.add("ghost");
  g.inert = true;
  g.setAttribute("aria-hidden", "true");
  g.style.zIndex = "39";
  g.style.pointerEvents = "none";
  el.parentElement!.appendChild(g);
  g.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 140, easing: "ease-out", fill: "forwards" });
  setTimeout(() => g.remove(), 150);
}

/** Opens `d` (already in the layer). The returned close is immediate and safe to call twice. */
export function openModal(d: HTMLDialogElement, o: ModalOpts = {}): () => void {
  // Untracked: moving focus runs handlers, and a caller's effect must not come to depend on them.
  return untrack(() => {
    opening();
    const shade = document.createElement("div");
    shade.className = "backdrop fade";
    if (o.backdrop) shade.addEventListener("click", o.backdrop);
    d.before(shade);
    const me: Open = { d, shade, top: !!o.top, from: document.activeElement as HTMLElement | null };
    open.push(me);
    // A click on text inside focuses the dialog itself, so its keys keep working.
    d.tabIndex = -1;
    const trap = (e: KeyboardEvent) => wrap(d, e);
    const esc = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented || !o.escape) return;
      // Kept from the shell, which would find no dialog left and stop the turn.
      e.preventDefault();
      e.stopPropagation();
      o.escape();
    };
    d.addEventListener("keydown", trap, true);
    d.addEventListener("keydown", esc);
    // Before show(): a dialog opened underneath the front one must not take focus.
    arrange();
    d.show();
    // Showing one underneath still drops focus from the front one.
    if (front() !== me) keep(me.from);

    return () => {
      const i = open.indexOf(me);
      if (i < 0) return;
      open.splice(i, 1);
      const had = d.contains(document.activeElement) || document.activeElement === document.body;
      // A dialog opened over this one gives focus back to where this one would have.
      for (const x of open) if (x.from && d.contains(x.from)) x.from = me.from;
      d.removeEventListener("keydown", trap, true);
      d.removeEventListener("keydown", esc);
      d.inert = false;
      arrange();
      // Only the last one out fades: another dialog must be seen at once.
      if (!open.length && d.open && d.isConnected) {
        fadeOut(shade);
        fadeOut(d);
      }
      if (d.open) d.close();
      shade.remove();
      if (!had) return;
      if (me.from?.isConnected && me.from !== document.body) me.from.focus();
      keep(me.from);
    };
  });
}
