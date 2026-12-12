// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { pastedImages } from "./paste.ts";

const item = (kind: string, type: string) => ({ kind, type, getAsFile: () => new File(["x"], "f") });

test("pastedImages picks image files and names their extension", () => {
  const r = pastedImages([item("file", "image/png"), item("file", "image/jpeg")]);
  assert.deepEqual(r.map((x) => x.ext), ["png", "jpg"]);
});

test("pastedImages ignores text and non-image files", () => {
  assert.deepEqual(pastedImages([item("string", "text/plain"), item("file", "application/pdf")]), []);
});
