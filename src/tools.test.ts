// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { countDiff, designRequest, diffRows, toolLabel, toolSummary } from "./tools.ts";

test("a design brief shows only what was asked", () => {
  assert.equal(designRequest("[routee design]\nRequest:\nmake it blue\n\nWhen done, reply."), "make it blue");
  assert.equal(designRequest("make it blue"), null);
  assert.equal(designRequest("[routee design]\nno request here"), null);
});

test("tool names are shortened", () => {
  assert.equal(toolLabel("mcp__routee__opencode_task"), "opencode");
  assert.equal(toolLabel("mcp__routee__design_write"), "design write");
  assert.equal(toolLabel("design_read"), "design read");
  assert.equal(toolLabel("mcp__linear__list_issues"), "linear:list_issues");
  assert.equal(toolLabel("Bash"), "Bash");
});

test("the summary names what the tool works on", () => {
  assert.equal(toolSummary("Grep", { pattern: "x", path: "src" }), "x in src");
  assert.equal(toolSummary("Read", { file_path: "a.rs", limit: 3 }), "a.rs");
  assert.equal(toolSummary("TodoWrite", { todos: [1, 2] }), "2 tasks");
  assert.equal(toolSummary("opencode_task", { prompt: "look\nmore" }), "look");
  assert.equal(toolSummary("design_write", { name: "home", width: 390, height: 844 }), "home · 390×844");
  assert.equal(toolSummary("Mystery", { a: 1 }), '{"a":1}');
  assert.equal(toolSummary("Mystery", { a: "y".repeat(200) }).length, 141);
  assert.equal(toolSummary("Bash", null), "");
});

test("added and removed lines are counted", () => {
  assert.deepEqual(countDiff({ old_string: "a\nb", new_string: "c" }), { add: 1, del: 2 });
  assert.deepEqual(countDiff({ content: "a\nb\nc" }), { add: 3, del: 0 });
  assert.deepEqual(countDiff({ edits: [{ new_string: "a" }, { old_string: "b" }] }), { add: 1, del: 1 });
});

test("an edit is shown as removed then added lines", () => {
  assert.deepEqual(diffRows({ old_string: "a\n", new_string: "b" }), [
    { kind: "diff-del", text: "- a" },
    { kind: "diff-add", text: "+ b" },
  ]);
  assert.equal(diffRows({ file_path: "x" }), null);
});

test("a long diff is cut with an ellipsis", () => {
  const rows = diffRows({ content: "x\n".repeat(100) })!;
  assert.equal(rows.length, 42);
  assert.deepEqual(rows[41], { kind: "dim", text: "…" });
});
