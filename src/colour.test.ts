// Run with `npm test`. Checks the colours derived from each built-in theme (read from themes.rs).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { contrast, derived } from "./colour.ts";

type T = { name: string; bg: string; panel: string; fg: string; dim: string; accent: string; surface: string };

function builtins(): T[] {
  const src = readFileSync(new URL("../src-tauri/src/themes.rs", import.meta.url), "utf8");
  const out: T[] = [];
  for (const m of src.matchAll(/t\("(\w+)", "(#\w+)", "(#\w+)", "(#\w+)", "(#\w+)", "(#\w+)", "(#\w+)"/g)) {
    const [, name, bg, panel, , fg, dim, accent] = m;
    const own = new RegExp(`surface: "(#\\w+)"[^]*?t\\("${name}"`).exec(src);
    out.push({ name, bg, panel, fg, dim, accent, surface: own?.[1] ?? panel });
  }
  return out;
}

test("the built-in themes are found", () => {
  assert.equal(builtins().length, 6);
});

test("text on an accent fill is readable in every built-in theme", () => {
  for (const t of builtins()) {
    const c = contrast(derived(t)["--on-accent"], t.accent);
    assert.ok(c >= 4.5, `${t.name}: on-accent/accent ${c.toFixed(2)}`);
  }
});

test("an off switch stands out from the surface in every built-in theme", () => {
  for (const t of builtins()) {
    const d = derived(t);
    const edge = Math.max(contrast("#ffffff", t.surface), d["--switch-ring"] === "transparent" ? 0 : contrast(d["--switch-ring"], t.surface));
    assert.ok(edge >= 3, `${t.name}: off switch ${edge.toFixed(2)}`);
  }
});

test("colours that aren't hex fall back to white text and no ring", () => {
  const d = derived({ bg: "rgb(0,0,0)", dim: "#888888", accent: "hsl(0 0% 50%)" });
  assert.equal(d["--on-accent"], "#ffffff");
  assert.equal(d["--switch-ring"], "transparent");
});
