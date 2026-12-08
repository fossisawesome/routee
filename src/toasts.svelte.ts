// One stack, newest at the bottom, at most three. They enter and leave from the bottom edge.
// Hovering pauses every timer; errors stay until clicked; a hidden window pauses timers too.
import { untrack } from "svelte";

export interface Toast {
  id: number;
  text: string;
  level: "ok" | "err" | "dim";
  phase: "entering" | "" | "leaving";
}

const MAX_TOASTS = 3;

class Toasts {
  list = $state<Toast[]>([]);
  /** The stack appears with the first toast. */
  used = $state(false);
}

export const toasts = new Toasts();

interface Timer { left: number; started: number; timer: number | null }
const timers = new Map<number, Timer>();
let nextId = 0;
/** Timers stop while the pointer is over the toasts or the window is hidden; each reason is tracked
 * on its own, so un-hiding the window under a hovering pointer keeps them stopped. */
const why = { hover: false, hidden: false };
let paused = false;

export function pauseFor(reason: keyof typeof why, on: boolean) {
  why[reason] = on;
  setPaused(why.hover || why.hidden);
}

function setPaused(p: boolean) {
  if (paused === p) return;
  paused = p;
  for (const [id, t] of timers) {
    if (t.left === Infinity) continue;
    if (p && t.timer !== null) {
      clearTimeout(t.timer);
      t.timer = null;
      t.left -= performance.now() - t.started;
    } else if (!p) arm(id, t);
  }
}

function arm(id: number, t: Timer) {
  t.started = performance.now();
  t.timer = window.setTimeout(() => dismiss(id), Math.max(400, t.left));
}

export function dismiss(id: number) {
  const t = timers.get(id);
  if (!t) return;
  timers.delete(id);
  if (t.timer !== null) clearTimeout(t.timer);
  const item = toasts.list.find((x) => x.id === id);
  if (item) item.phase = "leaving";
  setTimeout(() => {
    toasts.list = toasts.list.filter((x) => x.id !== id);
  }, 150);
}

export function toast(text: string, level: Toast["level"] = "dim") {
  // Untracked: an effect that reports an error must not come to depend on the stack.
  untrack(() => {
    const id = ++nextId;
    toasts.used = true;
    toasts.list.push({ id, text, level, phase: "entering" });
    const t: Timer = { left: level === "err" ? Infinity : 3200, started: 0, timer: null };
    timers.set(id, t);
    while (timers.size > MAX_TOASTS) dismiss(timers.keys().next().value!);
    requestAnimationFrame(() => requestAnimationFrame(() => {
      const item = toasts.list.find((x) => x.id === id);
      if (item?.phase === "entering") item.phase = "";
    }));
    if (t.left !== Infinity && !paused) arm(id, t);
  });
}

document.addEventListener("visibilitychange", () => pauseFor("hidden", document.hidden));
