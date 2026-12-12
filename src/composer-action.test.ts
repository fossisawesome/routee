// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { composerAction } from "./composer-action.ts";

test("idle chat shows send, typed or not", () => {
  assert.equal(composerAction(false, false), "send");
  assert.equal(composerAction(false, true), "send");
});

test("running turn with an empty box shows stop", () => {
  assert.equal(composerAction(true, false), "stop");
});

test("typing during a running turn turns the stop back into send", () => {
  assert.equal(composerAction(true, true), "send");
});
