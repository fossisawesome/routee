// Run with `npm test`. The generated token files must match design/tokens.json.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { applyCss, cssBlock, files, kotlin, load } from "./design-tokens.ts";

const norm = (s: string) => s.replace(/\r\n/g, "\n");

test("tokens.css matches design/tokens.json", () => {
  const css = readFileSync(files.css, "utf8");
  assert.equal(norm(applyCss(css, load())), norm(css), "run `npm run tokens`");
});

test("Tokens.kt matches design/tokens.json", () => {
  assert.equal(norm(readFileSync(files.kt, "utf8")), norm(kotlin(load())), "run `npm run tokens`");
});

test("the css block names every scale", () => {
  const b = cssBlock(load());
  for (const n of ["--s-1: 4px", "--fs-2xl: 28px", "--r: 12px", "--r-sm: 8px", "--r-lg: 16px", "--r-pill: 999px", "--dur-long: 300ms"]) {
    assert.ok(b.includes(n), n);
  }
});

test("Kotlin names are valid identifiers", () => {
  const k = kotlin(load());
  assert.match(k, /val s1 = 4\.dp/);
  assert.match(k, /val fs2xl = 28\.sp/);
  assert.match(k, /val fsXs = 11\.sp/);
  assert.match(k, /val rMd = 12\.dp/);
  assert.doesNotMatch(k, /val \d/);
});

test("a tokens.css without markers is refused", () => {
  assert.throws(() => applyCss(":root {}", load()), /markers/);
});
