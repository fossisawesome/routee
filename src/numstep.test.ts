// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { stepNumber } from "./numstep.ts";

test("steps up and down by one", () => {
  assert.equal(stepNumber("5", 1), "6");
  assert.equal(stepNumber("5", -1), "4");
});

test("decimals don't pick up float noise", () => {
  assert.equal(stepNumber("0.7", 1, { step: 0.1 }), "0.8");
  assert.equal(stepNumber("0.2", 1, { step: 0.1 }), "0.3");
  assert.equal(stepNumber("0.65", 1, { step: 0.05 }), "0.7");
});

test("stays within min and max", () => {
  assert.equal(stepNumber("100", 1, { max: 100 }), "100");
  assert.equal(stepNumber("0", -1, { min: 0 }), "0");
  assert.equal(stepNumber("", 1, { min: 5 }), "5");
});

test("an empty or unreadable box counts as zero", () => {
  assert.equal(stepNumber("", 1), "1");
  assert.equal(stepNumber("abc", -1), "-1");
});

test("a custom step is used", () => {
  assert.equal(stepNumber("1000", 1, { step: 500 }), "1500");
});
