// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { statCells } from "./judge-stats.ts";

const row = { key: "haiku", decisions: 20, judged: 18, judge_errors: 2, avg_judge_ms: 900, level_changed: 5, raised: 1, lowered: 4, sticky: 3, with_outcome: 10, done: 9, tool_calls: 40, tool_errors: 4, corrected: 2 };

test("shares are measured against what they belong to", () => {
  const c = statCells(row);
  assert.deepEqual([c.failed, c.changed, c.corrected, c.toolErrors, c.ms], ["10%", "25%", "20%", "10%", "900 ms"]);
});

test("nothing to divide by shows a dash, not NaN", () => {
  const c = statCells({ ...row, decisions: 0, judged: 0, with_outcome: 0, tool_calls: 0 });
  assert.deepEqual([c.failed, c.changed, c.corrected, c.toolErrors, c.ms], ["–", "–", "–", "–", "–"]);
});
