// Run with `npm test`. Token lint for styles.css: values that must come from :root tokens.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const css = readFileSync(new URL("./styles.css", import.meta.url), "utf8");
const rootStart = css.indexOf(":root {");
const rootEnd = rootStart + css.slice(rootStart).search(/\r?\n\}\r?\n/);
const root = css.slice(rootStart, rootEnd);
const rest = css.slice(rootEnd);

const TOKENS = [
  "--s-1", "--s-2", "--s-3", "--s-4", "--s-6", "--s-8",
  "--fs-xs", "--fs-sm", "--fs-md", "--fs-lg", "--fs-xl", "--fs-2xl",
  "--r-lg", "--r-pill",
  "--dur-fast", "--dur-base", "--dur-slow",
  "--shadow-sm", "--shadow-md",
  "--scrim", "--scrim-light", "--thumb", "--danger-strong",
  "--z-popover", "--z-sheet", "--z-titlebar", "--z-toast", "--z-menu",
];

test("root defines every design token", () => {
  assert.ok(rootStart >= 0 && rootEnd > rootStart, "could not find :root block");
  for (const t of TOKENS) assert.match(root, new RegExp(`${t}:`), `missing ${t}`);
});

test("z-index is only set from --z-* tokens", () => {
  const bad = [...rest.matchAll(/z-index:\s*([^;}]+)/g)].map((m) => m[1].trim()).filter((v) => !/^var\(--z-/.test(v));
  assert.deepEqual(bad, []);
});

test("no raw close-red or scrim colours outside :root", () => {
  assert.doesNotMatch(rest, /#e81123/);
  assert.doesNotMatch(rest, /rgb\(0 0 0 \/ 0\.(45|3)\)\s*;/);
});

test("transition durations come from tokens", () => {
  const bad = [...rest.matchAll(/transition:\s*([^;}]+)/g)].map((m) => m[1]).filter((v) => /\b\d+ms\b/.test(v));
  assert.deepEqual(bad, []);
});
