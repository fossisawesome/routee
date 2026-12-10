// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { FakeElement, settle } from "../dev/runes.mjs";
import { draw } from "../dev/page.mjs";

test("picking a command counts as typing, so the box resizes and the draft is saved", async () => {
  const input = new FakeElement();
  const { it, flush } = await draw("components/SlashMenu.svelte", { input, source: async () => [{ name: "compact", hint: "" }] });
  input.value = "/com";
  input.dispatchEvent(new Event("input"));
  await settle();
  flush();
  let saved = "";
  input.addEventListener("input", () => { saved = input.value; });
  assert.equal(it.key(Object.assign(new Event("keydown"), { key: "Enter" })), true);
  assert.equal(saved, "/compact ");
});
