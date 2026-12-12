// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { answeredPrompt } from "./clarify.ts";

test("answers go after their questions, with the request first", () => {
  const out = answeredPrompt("make it faster", ["Which screen?", "How fast?"], ["the list", "under 100 ms"]);
  assert.equal(out, "make it faster\n\nWhich screen?\n→ the list\nHow fast?\n→ under 100 ms");
});

test("a question left blank is dropped, the others stay", () => {
  const out = answeredPrompt("make it faster", ["Which screen?", "How fast?"], ["", "  under 100 ms "]);
  assert.equal(out, "make it faster\n\nHow fast?\n→ under 100 ms");
});

test("nothing answered sends nothing", () => {
  assert.equal(answeredPrompt("x", ["a?"], [""]), null);
  assert.equal(answeredPrompt("x", ["a?"], []), null);
  assert.equal(answeredPrompt("x", [], []), null);
});