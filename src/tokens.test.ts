import { test } from "node:test";
import assert from "node:assert/strict";
import { bars, daily, sources, total, type OutputLog } from "./tokens.ts";

const log: OutputLog = {
  a: { "2026-12-12": 100, "2026-12-08": 50, "2026-11-20": 30, "2026-10-02": 7 },
  b: { "2026-12-12": 5 },
};
const today = new Date(2026, 11, 12);

test("daily sums one source or all", () => {
  assert.equal(daily(log, "a").get("2026-12-12"), 100);
  assert.equal(daily(log, null).get("2026-12-12"), 105);
  assert.equal(daily(log, "zzz").size, 0);
});

test("week is 7 daily bars ending today", () => {
  const b = bars(log, null, "week", today);
  assert.equal(b.length, 7);
  assert.equal(b[6].key, "2026-12-12");
  assert.equal(b[6].tokens, 105);
  assert.equal(total(b), 155);
  assert.equal(total(bars(log, "b", "week", today)), 5);
});

test("month is 30 daily bars and leaves out older days", () => {
  const b = bars(log, "a", "month", today);
  assert.equal(b.length, 30);
  assert.equal(b[0].key, "2026-11-13");
  assert.equal(total(b), 180);
});

test("all time is one bar per month with gaps filled, to this month", () => {
  const b = bars(log, "a", "all", today);
  assert.deepEqual(b.map((x) => x.key), ["2026-10-01", "2026-11-01", "2026-12-01"]);
  assert.deepEqual(b.map((x) => x.tokens), [7, 30, 150]);
});

test("all time with no tokens is one empty bar", () => {
  const b = bars({}, null, "all", today);
  assert.equal(b.length, 1);
  assert.equal(total(b), 0);
});

test("sources are ordered by tokens", () => {
  assert.deepEqual(sources(log), ["a", "b"]);
});
