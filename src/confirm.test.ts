// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { calls, onMount } from "./dev/runes.mjs";

const { confirm } = await import("./confirm.ts");

test("a yes/no question is asked in routee's own dialog, never the system's", async () => {
  for (const ok of [true, false]) {
    onMount("ConfirmDialog.svelte", ({ message, answer }: any) => {
      assert.equal(message, "Delete it?");
      queueMicrotask(() => answer(ok));
    });
    assert.equal(await confirm("Delete it?"), ok);
  }
  assert.deepEqual(calls, []);
});
