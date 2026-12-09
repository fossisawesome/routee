// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { previewUrl } from "./preview.ts";

test("a port or a local address opens", () => {
  assert.equal(previewUrl("5173"), "http://localhost:5173/");
  assert.equal(previewUrl(" localhost:3000/app?x=1 "), "http://localhost:3000/app?x=1");
  assert.equal(previewUrl("http://127.0.0.1:8080"), "http://127.0.0.1:8080/");
});

test("nothing else does", () => {
  for (const no of ["", "example.com:80", "https://localhost:3000", "file:///c:/x", "javascript:alert(1)", "localhost", "http://localhost:5173@evil.com:1", "http://a.localhost:3000", "http://user@localhost:3000", "99999"]) {
    assert.equal(previewUrl(no), null, no);
  }
});

test("the app's own address is refused under either name", () => {
  assert.equal(previewUrl("1420", "localhost:1420"), null);
  assert.equal(previewUrl("127.0.0.1:1420", "localhost:1420"), null);
});
