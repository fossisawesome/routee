// Run with `npm test`. Saving settings: every window and every control writes through the store.
import { test, beforeEach } from "node:test";
import assert from "node:assert/strict";
import { backend, called, calls, later, settle } from "./dev/runes.mjs";

const { store } = await import("./state.svelte.ts");
const { phone } = await import("./phone-events.svelte.ts");
const { toasts } = await import("./toasts.svelte.ts");

let saved: any;
beforeEach(() => {
  saved = { theme: "wisteria", show_thinking: true, phone: { enabled: false, port: 1 } };
  calls.length = 0;
  toasts.list = [];
  store.config = structuredClone(saved);
  backend({
    get_config: () => saved,
    save_config: ({ cfg }: any) => { saved = structuredClone(cfg); },
    phone_save: ({ settings }: any) => { saved.phone = structuredClone(settings); },
    phone_status: () => ({}),
  });
});

test("two settings changed at once are both kept", async () => {
  await Promise.all([store.saveConfig((c: any) => (c.theme = "yinmn")), store.saveConfig((c: any) => (c.show_thinking = false))]);
  assert.deepEqual([saved.theme, saved.show_thinking], ["yinmn", false]);
});

test("a setting changed in another window isn't put back by this one's older copy", async () => {
  saved.theme = "yinmn";
  await store.saveConfig((c: any) => (c.show_thinking = false));
  assert.equal(saved.theme, "yinmn");
});

test("a phone setting changed in another window isn't put back either", async () => {
  saved.phone.port = 2;
  await phone.save((p: any) => (p.enabled = true));
  assert.deepEqual(saved.phone, { enabled: true, port: 2 });
});

test("a phone setting and another changed at once are both kept", async () => {
  await Promise.all([store.saveConfig((c: any) => (c.theme = "yinmn")), phone.save((p: any) => (p.enabled = true))]);
  assert.deepEqual([saved.theme, saved.phone.enabled], ["yinmn", true]);
});

test("a save that failed is said once and not thrown", async () => {
  backend({ save_config: () => { throw new Error("disk full"); } });
  assert.equal(await store.saveConfig(() => {}), false);
  assert.deepEqual(toasts.list.map((t) => [t.text, t.level]), [["Not saved: Error: disk full", "err"]]);
});

test("a save that worked says so to its caller", async () => {
  assert.equal(await store.saveConfig(() => {}), true);
  assert.equal(toasts.list.length, 0);
});
