// Run with `npm test`.
import { test, mock, beforeEach } from "node:test";
import assert from "node:assert/strict";
import "./dev/runes.mjs";

mock.timers.enable({ apis: ["setTimeout"] });
const { pauseFor, toast, toasts } = await import("./toasts.svelte.ts");

/** Time goes by. In two steps: a toast that runs out sets a second timer, to leave. */
function wait(ms: number) {
  mock.timers.tick(ms);
  mock.timers.tick(1_000);
}

beforeEach(() => {
  toasts.list = [];
});

test("a toast goes away by itself", () => {
  toast("Saved", "ok");
  wait(4_000);
  assert.equal(toasts.list.length, 0);
});

test("a toast under the pointer stays when the window comes back", () => {
  toast("Saved", "ok");
  pauseFor("hover", true);
  pauseFor("hidden", true);
  pauseFor("hidden", false);
  wait(60_000);
  assert.equal(toasts.list.length, 1);
  pauseFor("hover", false);
  wait(4_000);
  assert.equal(toasts.list.length, 0);
});

test("a toast waits while the window is hidden, though the pointer has left it", () => {
  toast("Saved", "ok");
  pauseFor("hover", true);
  pauseFor("hidden", true);
  pauseFor("hover", false);
  wait(60_000);
  assert.equal(toasts.list.length, 1);
  pauseFor("hidden", false);
  wait(4_000);
  assert.equal(toasts.list.length, 0);
});
