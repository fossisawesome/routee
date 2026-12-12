import { test } from "node:test";
import assert from "node:assert/strict";
import { dash, pickAccount, rings, tabAccounts, toneFor, usd, type UsageAccount } from "./usage.ts";

const acct = (v: Partial<UsageAccount> = {}): UsageAccount => ({
  id: "a", name: "a", enabled: true, active: true, pct: 40, window_reset: 2000, week_pct: 10, week_reset: 9000, limited_until: null, ...v,
});

test("usd groups thousands", () => {
  assert.equal(usd(43.44), "$43.44");
  assert.equal(usd(1000, true), "$1,000");
  assert.equal(usd(1234567.5), "$1,234,567.50");
});

test("tone turns warn above 80 and err at 100", () => {
  assert.equal(toneFor(null), "ok");
  assert.equal(toneFor(80), "ok");
  assert.equal(toneFor(81), "warn");
  assert.equal(toneFor(100), "err");
});

test("a subscription gives a 5h and a weekly ring with resets", () => {
  const r = rings(acct(), null, 1000);
  assert.deepEqual(r.map((x) => [x.label, x.text, x.reset]), [["5h", "40%", 2000], ["Week", "10%", 9000]]);
});

test("windows without a budget are left out", () => {
  assert.deepEqual(rings(acct({ pct: null, week_pct: null }), null, 1000), []);
});

test("a limited account fills both rings and resets at the limit", () => {
  const r = rings(acct({ limited_until: 5000 }), null, 1000);
  assert.deepEqual(r.map((x) => [x.pct, x.reset, x.tone]), [[100, 5000, "err"], [100, 5000, "err"]]);
});

test("an expired reset time is not shown", () => {
  assert.equal(rings(acct({ window_reset: 500 }), null, 1000)[0].reset, 0);
});

test("spend shows spent over cap", () => {
  const r = rings(undefined, { spent: 43.44, cap: 1000 });
  assert.equal(r[0].text, "$43.44/$1,000");
  assert.ok(Math.abs(r[0].pct! - 4.344) < 1e-9);
});

test("spend with no cap shows only the amount; no spend and no cap shows nothing", () => {
  assert.deepEqual(rings(undefined, { spent: 2, cap: 0 }).map((x) => [x.text, x.pct]), [["$2.00", null]]);
  assert.deepEqual(rings(undefined, { spent: 0, cap: 0 }), []);
});

test("pickAccount prefers the active enabled account", () => {
  const a = acct({ active: false }), b = acct({ active: true }), c = acct({ enabled: false, active: true });
  assert.equal(pickAccount([a, b]), b);
  assert.equal(pickAccount([c, a]), a);
  assert.equal(pickAccount([c]), undefined);
});

test("a picked tab wins, and a vanished one falls back to the active account", () => {
  const a = acct({ id: "a", active: false }), b = acct({ id: "b", active: true }), off = acct({ id: "c", enabled: false });
  assert.equal(pickAccount([a, b], "a"), a);
  assert.equal(pickAccount([a, b], "gone"), b);
  assert.equal(pickAccount([a, b, off], "c"), b);
  assert.deepEqual(tabAccounts([a, b, off]), [a, b]);
});

test("dash fills a share of the circle and clamps", () => {
  const { c, filled } = dash(50);
  assert.ok(Math.abs(filled - c / 2) < 1e-9);
  assert.equal(dash(null).filled, 0);
  assert.ok(Math.abs(dash(250).filled - dash(100).c) < 1e-9);
});
