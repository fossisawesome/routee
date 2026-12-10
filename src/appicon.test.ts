// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { iconColours } from "./appicon.ts";

const base = { bg: "#101010", fg: "#eeeeee", accent: "#ff8800" };

test("a built-in palette uses its own icon, and its light twin shares it", () => {
  const dark = iconColours({ ...base, name: "wisteria", builtin: true });
  assert.deepEqual(dark, { tile: "#0f3b2e", mark: "#f1f4ea", dot: "#c9a7f0" });
  assert.deepEqual(iconColours({ ...base, name: "wisteria-light", builtin: true }), dark);
  assert.equal(iconColours({ ...base, name: "yinmn", builtin: true }).tile, "#2e4fa0");
});

test("any other theme gets its own colours", () => {
  assert.deepEqual(iconColours({ ...base, name: "ember", builtin: true }), { tile: "#101010", mark: "#eeeeee", dot: "#ff8800" });
  // A file theme that reuses a palette's name is the user's own, not the palette.
  assert.equal(iconColours({ ...base, name: "wisteria", builtin: false }).tile, "#101010");
});
