// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { placeTip, tipDelay } from "./tooltip.ts";

const view = { width: 1000, height: 700 };
const tip = { width: 100, height: 30 };

test("the tip sits centred under its target", () => {
  assert.deepEqual(placeTip({ left: 200, top: 100, width: 40, height: 20 }, tip, view), { x: 170, y: 128 });
});

test("near the bottom the tip goes above", () => {
  assert.deepEqual(placeTip({ left: 200, top: 680, width: 40, height: 20 }, tip, view), { x: 170, y: 642 });
});

test("the tip stays inside the window sideways", () => {
  assert.equal(placeTip({ left: 0, top: 100, width: 20, height: 20 }, tip, view).x, 8);
  assert.equal(placeTip({ left: 990, top: 100, width: 10, height: 20 }, tip, view).x, 892);
});

test("with no room either way the tip stays on screen", () => {
  const y = placeTip({ left: 0, top: 10, width: 10, height: 10 }, { width: 50, height: 900 }, view).y;
  assert.equal(y, 8);
});

test("the first tip waits, the next one along a toolbar doesn't", () => {
  assert.equal(tipDelay(10_000, 0), 500);
  assert.equal(tipDelay(10_000, 9_900), 0);
});
