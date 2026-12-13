// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { traceLines } from "./trace.ts";

test("every step that happened gets a line, in order", () => {
  const lines = traceLines({ judged: "mid low", eased_from: null, raised_from: "mid", sticky: "stayed on sonnet", excluded: [["opencode/big-pickle", "folder not trusted"]] });
  assert.deepEqual(lines, ["asked for mid low", "raised from mid: low confidence", "stayed on sonnet", "left out: big-pickle (folder not trusted)"]);
});

test("a session from before traces has no lines", () => {
  assert.deepEqual(traceLines(undefined), []);
  assert.deepEqual(traceLines(null), []);
});

test("an empty trace says nothing", () => {
  assert.deepEqual(traceLines({ judged: null, eased_from: null, raised_from: null, sticky: null, excluded: [] }), []);
});