// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { quoteText, withQuote } from "./reply.ts";

test("quoteText quotes each line", () => {
  assert.equal(quoteText("a\nb"), "> a\n> b\n\n");
});
test("quoteText keeps blank lines inside the quote", () => {
  assert.equal(quoteText("a\n\nb"), "> a\n>\n> b\n\n");
});
test("quoteText ignores empty selections", () => {
  assert.equal(quoteText("  \n "), "");
});
test("withQuote puts the quote after existing text", () => {
  assert.equal(withQuote("hi", "x"), "hi\n\n> x\n\n");
});
test("withQuote starts with the quote in an empty box", () => {
  assert.equal(withQuote("", "x"), "> x\n\n");
});
test("withQuote leaves the text alone for an empty selection", () => {
  assert.equal(withQuote("hi", " "), "hi");
});
