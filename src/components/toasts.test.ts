// Run with `npm test`. What clicking a toast does; its timers are in ../toasts.test.ts.
import { test } from "node:test";
import assert from "node:assert/strict";
import "../dev/runes.mjs";
import { draw } from "../dev/page.mjs";

const { toast, toasts } = await import("../toasts.svelte.ts");
Object.assign(globalThis, { matchMedia: () => ({ matches: true }) });
const select = (on: boolean) => Object.assign(globalThis, { getSelection: () => ({ isCollapsed: !on, containsNode: () => on }) });

test("selecting an error toast's text doesn't dismiss it; a click does", async () => {
  toast("it broke", "err");
  const { root, flush } = await draw("components/Toasts.svelte");
  const error = root.all("div").find((d: any) => d.attrs.role === "alert");
  const leaving = () => toasts.list[0]?.phase === "leaving" || !toasts.list.length;
  select(true);
  error.click();
  flush();
  assert.equal(leaving(), false);
  select(false);
  error.click();
  flush();
  assert.equal(leaving(), true);
});
