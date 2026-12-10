// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import "./dev/runes.mjs";

const { Transcript } = await import("./transcript.svelte.ts");

/** A chat long enough that its first entries load later. */
function long() {
  const entries: any[] = [];
  for (let i = 0; i < 150; i++) entries.push({ kind: "thinking", text: `thought ${i}` }, { kind: "assistant", text: `reply ${i}`, provider: "claude" });
  const t = new Transcript();
  t.load({ entries } as any);
  return t;
}

test("loading older messages leaves the reply being written alone", () => {
  const t = long();
  t.thinkingDelta("hmm");
  t.delta("so far");
  assert.equal(t.earlier(), true);
  assert.deepEqual(t.items.slice(-2).map((x: any) => [x.kind, x.text]), [["live-thinking", "hmm"], ["reply", "so far"]]);
  t.delta(", and more");
  assert.equal((t.items.at(-1) as any).text, "so far, and more");
});

test("the finished reply takes the place of the one being written", () => {
  const t = long();
  t.delta("so far");
  t.append({ kind: "assistant", text: "so far so good", provider: "claude" });
  assert.equal(t.items.filter((x: any) => x.kind === "reply").length, 0);
  assert.equal((t.items.at(-1) as any).entry.text, "so far so good");
});
