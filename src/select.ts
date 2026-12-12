// The logic behind routee's own dropdowns (components/Select.svelte, components/Combobox.svelte).
// Kept apart from the components so it can be tested without the DOM.

export interface Choice { value: string; label: string; disabled?: boolean }

/** The next enabled index from `from` in direction `dir`, wrapping round. -1 when nothing is enabled. */
export function step(items: Choice[], from: number, dir: 1 | -1): number {
  const n = items.length;
  if (!n) return -1;
  let i = from < 0 ? (dir > 0 ? -1 : n) : from;
  for (let k = 0; k < n; k++) {
    i = (i + dir + n) % n;
    if (!items[i].disabled) return i;
  }
  return -1;
}

/** The first enabled item after `from` (wrapping) whose label starts with `query`. -1 when none does. */
export function typeahead(items: Choice[], query: string, from: number): number {
  const q = query.toLowerCase();
  const n = items.length;
  if (!q) return -1;
  for (let k = 1; k <= n; k++) {
    const i = (from + k + n) % n;
    if (!items[i].disabled && items[i].label.toLowerCase().startsWith(q)) return i;
  }
  return -1;
}

/** The suggestions containing `query` (case-insensitive), in their original order. */
export function filterChoices(values: string[], query: string): string[] {
  const q = query.trim().toLowerCase();
  return q ? values.filter((v) => v.toLowerCase().includes(q)) : values;
}

/** Whether a list of `listH` px fits above the trigger but not below it. */
export function flipUp(anchor: { top: number; bottom: number }, listH: number, viewportH: number, gap = 6): boolean {
  const fitsBelow = anchor.bottom + gap + listH <= viewportH;
  const fitsAbove = anchor.top - gap - listH >= 0;
  return !fitsBelow && fitsAbove;
}

/** Puts a floating list under its anchor, or above it when that is the only side with room. */
export function anchorList(anchor: HTMLElement, list: HTMLElement, gap = 4): void {
  const r = anchor.getBoundingClientRect();
  const h = list.offsetHeight;
  const up = flipUp({ top: r.top, bottom: r.bottom }, h, innerHeight, gap);
  list.style.minWidth = `${r.width}px`;
  list.style.left = `${Math.max(8, Math.min(r.left, innerWidth - list.offsetWidth - 8))}px`;
  list.style.top = `${up ? r.top - h - gap : r.bottom + gap}px`;
}
