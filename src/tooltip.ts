// The logic behind routee's own tooltips (components/Tooltip.svelte), kept apart so it can be tested.

export interface Box { left: number; top: number; width: number; height: number }

/** Where the tip goes: centred under what it is about, or above it when there's no room below, and
 *  kept inside the window. */
export function placeTip(anchor: Box, tip: { width: number; height: number }, view: { width: number; height: number }, gap = 8, margin = 8): { x: number; y: number } {
  const below = anchor.top + anchor.height + gap;
  const y = below + tip.height + margin <= view.height ? below : Math.max(margin, anchor.top - gap - tip.height);
  const centred = anchor.left + anchor.width / 2 - tip.width / 2;
  const x = Math.max(margin, Math.min(centred, view.width - tip.width - margin));
  return { x, y };
}

/** How long to wait before showing a tip: none if one was showing a moment ago (moving along a toolbar). */
export function tipDelay(now: number, lastHiddenAt: number, first = 500, warm = 300): number {
  return now - lastHiddenAt < warm ? 0 : first;
}
