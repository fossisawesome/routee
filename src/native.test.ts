// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { browserKey } from "./native.ts";

const key = (combo: string) => {
  const parts = combo.split(" ");
  const k = parts.pop()!;
  return { key: k, ctrlKey: parts.includes("ctrl"), metaKey: parts.includes("meta"), altKey: parts.includes("alt"), shiftKey: parts.includes("shift") };
};
const blocked = (combos: string[], dev = false) => combos.filter((c) => browserKey(key(c), dev));

const BROWSER = [
  "F5", "F3", "F7", "ctrl r", "ctrl shift R", "ctrl f", "ctrl g", "ctrl p", "ctrl s", "ctrl u", "ctrl j",
  "ctrl +", "ctrl =", "ctrl -", "ctrl shift _", "ctrl 0", "alt ArrowLeft", "alt ArrowRight", "meta r",
];
const OURS = [
  "ctrl c", "ctrl v", "ctrl x", "ctrl a", "ctrl z", "ctrl y", "ctrl k", "ctrl n", "ctrl shift N", "ctrl ,",
  "ctrl shift I", "r", "f", "0", "Escape", "Enter", "ArrowLeft", "ctrl ArrowLeft", "alt F4",
  // AltGr arrives as ctrl+alt and types a character.
  "ctrl alt 0",
];

test("the browser's own keys are blocked", () => {
  assert.deepEqual(blocked(BROWSER), BROWSER);
});

test("editing keys and routee's shortcuts are left alone", () => {
  assert.deepEqual(blocked(OURS), []);
});

test("a dev build keeps reload", () => {
  assert.deepEqual(blocked(["F5", "ctrl r", "ctrl shift R"], true), []);
  assert.deepEqual(blocked(["ctrl p"], true), ["ctrl p"]);
});
