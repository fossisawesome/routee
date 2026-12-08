import { flushSync } from "svelte";

/**
 * Runs a change that rebuilds part of a page (a `{#key}` bump) without the page jumping: the old
 * content leaves before the new arrives, and the browser pulls the scroll up to fit.
 */
export function rebuild(change: () => void) {
  const tops = Array.from(document.querySelectorAll(".page"), (page) => [page, page.scrollTop] as const);
  change();
  flushSync();
  for (const [page, top] of tops) page.scrollTop = top;
}
