// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { chunkStart } from "./paging.ts";

const use = (id: string) => ({ kind: "tool_use", id });
const res = (id: string) => ({ kind: "tool_result", tool_use_id: id });
const msg = { kind: "assistant" };

test("a chunk takes the last `page` entries when nothing is split", () => {
  const e = [msg, msg, msg, msg, msg];
  assert.equal(chunkStart(e, 5, 2), 3);
});

test("a chunk never starts on a result whose call is earlier", () => {
  const e = [msg, use("a"), res("a"), msg];
  assert.equal(chunkStart(e, 4, 2), 1);
});

test("parallel calls stay with their results", () => {
  // useA useB resA resB: starting at useB would leave resA without its call.
  const e = [msg, use("a"), use("b"), res("a"), res("b")];
  assert.equal(chunkStart(e, 5, 3), 1);
});

test("a result whose call is missing altogether doesn't move the start", () => {
  const e = [msg, msg, res("gone"), msg];
  assert.equal(chunkStart(e, 4, 2), 2);
});
