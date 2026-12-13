// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { step, typeahead, filterChoices, flipUp } from "./select.ts";

const items = [
  { value: "a", label: "Alpha" },
  { value: "b", label: "Beta", disabled: true },
  { value: "c", label: "Gamma" },
  { value: "d", label: "Delta" },
];

test("step moves to the next enabled item and wraps", () => {
  assert.equal(step(items, 0, 1), 2);
  assert.equal(step(items, 2, 1), 3);
  assert.equal(step(items, 3, 1), 0);
});

test("step moves backwards past disabled items and wraps", () => {
  assert.equal(step(items, 2, -1), 0);
  assert.equal(step(items, 0, -1), 3);
});

test("step from nothing starts at the first or last enabled item", () => {
  assert.equal(step(items, -1, 1), 0);
  assert.equal(step(items, -1, -1), 3);
});

test("step returns -1 when nothing is enabled or there are no items", () => {
  assert.equal(step([], -1, 1), -1);
  assert.equal(step([{ value: "x", label: "X", disabled: true }], 0, 1), -1);
});

test("typeahead finds the next item starting with the typed text, after the current one", () => {
  assert.equal(typeahead(items, "ga", 0), 2);
  assert.equal(typeahead(items, "de", -1), 3);
  assert.equal(typeahead(items, "D", 3), 3); // wraps back to itself when it is the only match
});

test("typeahead skips disabled items and is case-insensitive", () => {
  assert.equal(typeahead(items, "be", 0), -1);
  assert.equal(typeahead(items, "ALP", 3), 0);
});

test("typeahead with no text or no match is -1", () => {
  assert.equal(typeahead(items, "", 0), -1);
  assert.equal(typeahead(items, "zz", 0), -1);
});

test("filterChoices keeps values containing the text, case-insensitively, in order", () => {
  const list = ["openai/gpt-5", "anthropic/claude-opus-5-5", "zen/Big-Model"];
  assert.deepEqual(filterChoices(list, ""), list);
  assert.deepEqual(filterChoices(list, "OPEN"), ["openai/gpt-5"]);
  assert.deepEqual(filterChoices(list, "BIG"), ["zen/Big-Model"]);
  assert.deepEqual(filterChoices(list, "nope"), []);
});

test("flipUp opens above only when there is no room below and there is room above", () => {
  // 800px tall window, trigger near the bottom, 200px list
  assert.equal(flipUp({ top: 700, bottom: 730 }, 200, 800), true);
  // trigger near the top: stays below
  assert.equal(flipUp({ top: 40, bottom: 70 }, 200, 800), false);
  // no room either way: stays below rather than going off the top
  assert.equal(flipUp({ top: 20, bottom: 40 }, 900, 800), false);
});
