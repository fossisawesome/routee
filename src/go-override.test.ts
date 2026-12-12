// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { runAsIsText } from "./go-override.ts";

const brief = "[routee design] Make mockups.\nRequest:\nmake a login page\n\nWhen done, reply with the file names.";

test("run as is puts /go in front of a plain prompt", () => {
  assert.equal(runAsIsText("make a login page"), "/go make a login page");
});

test("run as is puts /go at the start of the request inside a design brief", () => {
  const text = runAsIsText(brief);
  assert.ok(text.includes("\nRequest:\n/go make a login page"), text);
  assert.ok(!text.includes("!go"));
});
