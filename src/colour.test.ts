// Run with `npm test`. Checks the colours derived from each built-in theme (read from themes.rs).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { contrast, derived } from "./colour.ts";

type T = { name: string; bg: string; panel: string; fg: string; dim: string; accent: string; surface: string; ok: string; warn: string; err: string };

function builtins(): T[] {
  const src = readFileSync(new URL("../src-tauri/src/themes.rs", import.meta.url), "utf8");
  const out: T[] = [];
  // `t("name", bg, panel, border, fg, dim, accent, …)` and, with a surface of its own,
  // `ts("name", bg, panel, surface, border, fg, dim, accent, …)`.
  for (const m of src.matchAll(/\b(ts?)\("([\w-]+)", ((?:"#\w+"(?:, )?)+)\)/g)) {
    const [, fn, name, args] = m;
    const c = [...args.matchAll(/#\w+/g)].map((x) => x[0]);
    if (fn === "ts") {
      const [bg, panel, surface, , fg, dim, accent, , ok, warn, err] = c;
      out.push({ name, bg, panel, fg, dim, accent, surface, ok, warn, err });
    } else {
      const [bg, panel, , fg, dim, accent, , ok, warn, err] = c;
      out.push({ name, bg, panel, fg, dim, accent, surface: panel, ok, warn, err });
    }
  }
  return out;
}

test("the built-in themes are found", () => {
  assert.equal(builtins().length, 15);
  assert.equal(builtins()[0].name, "wisteria");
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

test("text and status colours are readable in every built-in theme", () => {
  const low: string[] = [];
  const need = (t: T, what: string, a: string, b: string, min: number) => {
    const c = contrast(a, b);
    if (c < min) low.push(`${t.name}: ${what} ${c.toFixed(2)} < ${min}`);
  };
  for (const t of builtins()) {
    for (const bg of [t.bg, t.panel, t.surface]) {
      need(t, "fg", t.fg, bg, 4.5);
      need(t, "dim", t.dim, bg, 4.5);
      need(t, "ok", t.ok, bg, 3);
      need(t, "warn", t.warn, bg, 3);
      need(t, "err", t.err, bg, 3);
    }
    need(t, "accent/bg", t.accent, t.bg, 3);
  }
  assert.deepEqual(low, []);
});
