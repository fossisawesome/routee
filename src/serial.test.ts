// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { serial } from "./serial.ts";

const later = () => new Promise((r) => setTimeout(r, 1));

test("two read-change-write saves keep both changes", async () => {
  let saved: Record<string, boolean> = {};
  const write = serial();
  const save = (key: string) =>
    write(async () => {
      const copy = { ...saved };
      await later();
      copy[key] = true;
      saved = copy;
    });
  await Promise.all([save("field"), save("switch")]);
  assert.deepEqual(saved, { field: true, switch: true });
});

test("a failed job is reported to its caller and the next still runs", async () => {
  const write = serial();
  const bad = write(async () => {
    throw new Error("refused");
  });
  const good = write(async () => "ran");
  await assert.rejects(bad, /refused/);
  assert.equal(await good, "ran");
});
