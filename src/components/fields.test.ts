// Run with `npm test`. Settings controls follow what is saved, wherever it was changed.
import { test, beforeEach } from "node:test";
import assert from "node:assert/strict";
import { backend, settle } from "../dev/runes.mjs";
import { draw } from "../dev/page.mjs";

const { store } = await import("../state.svelte.ts");

let saved: any;
beforeEach(() => {
  saved = { show_thinking: true, failover: { cooldown_minutes: 10 } };
  store.config = structuredClone(saved);
  store.notify();
  (document as any).activeElement = null;
  backend({ get_config: () => saved, save_config: ({ cfg }: any) => { saved = cfg; } });
});

/** As when another window, or the engine, saves a setting. */
function changedElsewhere(c: any, flush: () => void) {
  saved = structuredClone(c);
  store.config = c;
  store.notify();
  flush();
}

test("a switch shows what is saved after a change elsewhere, and a click flips that", async () => {
  const { root, flush } = await draw("components/Toggle.svelte", { label: "Thinking", get: (c: any) => c.show_thinking, set: (c: any, v: boolean) => (c.show_thinking = v) });
  const [button] = root.all("button");
  assert.equal(button.attrs["aria-checked"], "true");
  changedElsewhere({ ...saved, show_thinking: false }, flush);
  assert.equal(button.attrs["aria-checked"], "false");
  button.click();
  flush();
  assert.equal(button.attrs["aria-checked"], "true");
  await settle();
  assert.equal(saved.show_thinking, true);
});

const cooldown = { id: "cool", label: "Cooldown", type: "number", get: (c: any) => c.failover.cooldown_minutes, save: (c: any, v: string) => (c.failover.cooldown_minutes = Math.min(1440, Number(v))) };

/** Types `text` into the field, as a person would. */
function type(input: any, text: string) {
  input.focus();
  input.value = text;
  input.dispatchEvent(new Event("input"));
}

test("a field shows a change made elsewhere", async () => {
  const { root, flush } = await draw("components/Field.svelte", cooldown);
  const [input] = root.all("input");
  assert.equal(input.value, "10");
  changedElsewhere({ ...saved, failover: { cooldown_minutes: 30 } }, flush);
  assert.equal(input.value, "30");
});

test("a change made elsewhere doesn't replace what is being typed", async () => {
  const { root, flush } = await draw("components/Field.svelte", cooldown);
  const [input] = root.all("input");
  type(input, "45");
  changedElsewhere({ ...saved, failover: { cooldown_minutes: 30 } }, flush);
  assert.equal(input.value, "45");
});

test("a number over its limit shows as the limit once it is saved", async () => {
  const { root } = await draw("components/Field.svelte", cooldown);
  const [input] = root.all("input");
  type(input, "9999");
  input.dispatchEvent(new Event("change"));
  await settle();
  assert.equal(saved.failover.cooldown_minutes, 1440);
  assert.equal(input.value, "1440");
});

test("a number whose save failed stays as it was typed", async () => {
  backend({ save_config: () => { throw "disk full"; } });
  const { root } = await draw("components/Field.svelte", cooldown);
  const [input] = root.all("input");
  type(input, "9999");
  input.dispatchEvent(new Event("change"));
  await settle();
  assert.equal(input.value, "9999");
});
