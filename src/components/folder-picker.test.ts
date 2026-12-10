// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import "../dev/runes.mjs";
import { draw } from "../dev/page.mjs";

test("Esc on the folder button closes its menu and goes no further", async () => {
  const source = { current: () => "C:/p", recent: () => [], pick() {}, browse() {}, scratch() {} };
  const { root, flush } = await draw("components/FolderPicker.svelte", { source });
  const button = root.all("button").at(-1);
  button.click();
  flush();
  assert.equal(button.attrs["aria-expanded"], "true");
  const reachedTheShell = button.fire("keydown", { key: "Escape" });
  flush();
  assert.equal(button.attrs["aria-expanded"], "false");
  assert.equal(reachedTheShell, false);
});
