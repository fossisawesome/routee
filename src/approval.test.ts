// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { approvalKey } from "./approval.ts";

const press = (key: string, held = {}) => approvalKey({ key, ctrlKey: false, metaKey: false, altKey: false, repeat: false, ...held });

test("y, a, n and Esc answer", () => {
  assert.deepEqual(["y", "a", "n", "Escape", "x"].map((k) => press(k)), ["allow", "always", "deny", "stop", null]);
});

test("a shortcut isn't an answer: Ctrl+A selects the text, it doesn't always allow", () => {
  for (const mod of ["ctrlKey", "metaKey", "altKey"]) assert.equal(press("a", { [mod]: true }), null, mod);
});

test("a held key doesn't run on into the next approval", () => {
  assert.equal(press("y", { repeat: true }), null);
});
