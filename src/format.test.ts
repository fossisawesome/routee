// Run with `npm test` (node's built-in runner; excluded from tsc).
import { test } from "node:test";
import assert from "node:assert/strict";
import { ago, cost, duration, kfmt, meterCells, until } from "./format.ts";

const NOW = Date.UTC(2026, 11, 6, 12, 0, 0) / 1000;

test("ago says just now, then minutes, hours and days ago", () => {
  assert.equal(ago(NOW - 10, NOW), "just now");
  assert.equal(ago(NOW - 5 * 60, NOW), "5m ago");
  assert.equal(ago(NOW - 3 * 3600, NOW), "3h ago");
  assert.equal(ago(NOW - 2 * 86400, NOW), "2d ago");
});

test("ago rolls up to a short date after 30 days", () => {
  assert.equal(ago(Date.UTC(2026, 2, 12, 12) / 1000, NOW), "12 Mar");
  assert.equal(ago(Date.UTC(2025, 2, 12, 12) / 1000, NOW), "12 Mar 2025");
});

test("ago never goes negative for future timestamps", () => {
  assert.equal(ago(NOW + 100, NOW), "just now");
});

test("duration rolls up", () => {
  assert.equal(duration(850), "850ms");
  assert.equal(duration(12_000), "12s");
  assert.equal(duration(412_000), "6m 52s");
  assert.equal(duration(3_840_000), "1h 04m");
});

test("kfmt rolls 999.5k into millions", () => {
  assert.equal(kfmt(999), "999");
  assert.equal(kfmt(1000), "1k");
  assert.equal(kfmt(999_000), "999k");
  assert.equal(kfmt(999_500), "1.0M");
  assert.equal(kfmt(12_300_000), "12.3M");
});

test("cost shows sub-cent values instead of $0.000", () => {
  assert.equal(cost(0), "$0");
  assert.equal(cost(0.0004), "<$0.001");
  assert.equal(cost(0.0123), "$0.012");
  assert.equal(cost(1.5), "$1.50");
});

test("until is unchanged", () => {
  assert.equal(until(NOW + 2 * 3600 + 5 * 60, NOW), "in 2h 05m");
  assert.equal(until(NOW + 7 * 60, NOW), "in 7m");
});

test("meterCells shows at least one cell for any value above zero, capped at full", () => {
  assert.equal(meterCells(0), 0);
  assert.equal(meterCells(1), 1);
  assert.equal(meterCells(50), 5);
  assert.equal(meterCells(100), 10);
  assert.equal(meterCells(150), 10);
  assert.equal(meterCells(-5), 0);
  assert.equal(meterCells(99.9, 20), 20);
});
