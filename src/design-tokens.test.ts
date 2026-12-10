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

// Android screens use the generated scales for padding, gaps, corner radii and text size.
// App.kt and Chat.kt are still to be migrated.
import { readdirSync } from "node:fs";
const KT_DIR = new URL("../android/app/src/main/java/routee/phone/ui/", import.meta.url);
const PENDING = new Set(["App.kt", "Chat.kt"]);

test("Android UI files use Space, Radius and TypeScale for on-scale values", () => {
  const bad: string[] = [];
  for (const f of readdirSync(KT_DIR).filter((n) => n.endsWith(".kt") && n !== "Tokens.kt" && !PENDING.has(n))) {
    const src = readFileSync(new URL(f, KT_DIR), "utf8");
    for (const m of src.matchAll(/\b(?:padding|spacedBy|contentPadding)\(([^()]*)\)/g)) if (/(?<![\w.])(4|8|12|16|24|32)\.dp\b/.test(m[1])) bad.push(`${f}: ${m[0]}`);
    for (const m of src.matchAll(/RoundedCornerShape\(([^()]*)\)/g)) if (/(?<![\w.])(8|12|16)\.dp\b/.test(m[1])) bad.push(`${f}: ${m[0]}`);
    for (const m of src.matchAll(/fontSize\s*=\s*(11|12|13|15|20|28)\.sp\b/g)) bad.push(`${f}: ${m[0]}`);
  }
  assert.deepEqual(bad, []);
});
