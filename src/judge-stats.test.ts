// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { statCells } from "./judge-stats.ts";

const row = { key: "haiku", decisions: 20, judged: 18, judge_errors: 2, avg_judge_ms: 900, level_changed: 5, raised: 1, lowered: 4, sticky: 3, with_outcome: 10, done: 9, tool_calls: 40, tool_errors: 4, corrected: 2, voted_higher: 3, voted_lower: 1, test_commands: 8, test_failures: 2 };

test("shares are measured against what they belong to", () => {
  const c = statCells(row);
  assert.deepEqual([c.failed, c.changed, c.corrected, c.toolErrors, c.ms], ["10%", "25%", "20%", "10%", "900 ms"]);
});

test("votes are counted both ways and test failures are a share of test runs", () => {
  const c = statCells(row);
  assert.deepEqual([c.votes, c.testFailures], ["3 higher · 1 lower", "25%"]);
  const none = statCells({ ...row, voted_higher: 0, voted_lower: 0, test_commands: 0, test_failures: 0 });
  assert.deepEqual([none.votes, none.testFailures], ["–", "–"]);
});

test("nothing to divide by shows a dash, not NaN", () => {
  const c = statCells({ ...row, decisions: 0, judged: 0, with_outcome: 0, tool_calls: 0 });
  assert.deepEqual([c.failed, c.changed, c.corrected, c.toolErrors, c.ms], ["–", "–", "–", "–", "–"]);
});

test("a typed list of model ids is trimmed and de-duplicated", async () => {
  const { splitModelList, healthLine } = await import("./judge-stats.ts");
  assert.deepEqual(splitModelList(" haiku, codex/gpt-6-luna ,, haiku\nzen/x "), ["haiku", "codex/gpt-6-luna", "zen/x"]);
  assert.deepEqual(splitModelList("  "), []);
  assert.equal(healthLine({ model: "haiku", calls: 4, failures: 1, avg_ms: 500 }), "haiku · 4 calls · 25% failed · 500 ms");
});
