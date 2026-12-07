// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { Drafts } from "./drafts.ts";

const draft = (text: string, ...attachments: string[]) => ({ text, attachments });

test("each session keeps its own unsent prompt and files", () => {
  const d = new Drafts();
  assert.deepEqual(d.swap("a", "b", draft("for a", "a.png")), draft(""));
  assert.deepEqual(d.swap("b", "a", draft("for b")), draft("for a", "a.png"));
  assert.deepEqual(d.swap("a", "b", draft("")), draft("for b"));
});

test("reopening the same session leaves the box alone", () => {
  assert.deepEqual(new Drafts().swap("a", "a", draft("typing")), draft("typing"));
});

test("what was typed before there was a session goes into the first one", () => {
  assert.deepEqual(new Drafts().swap(undefined, "a", draft("hi", "x")), draft("hi", "x"));
});

test("a prompt handed back to a session that isn't open joins its draft", () => {
  const d = new Drafts();
  d.swap("a", "b", draft("half typed"));
  d.add("a", { text: "queued" });
  assert.equal(d.swap("b", "a", draft("")).text, "queued\n\nhalf typed");
});

test("files from a failed send go back to the session that sent them", () => {
  const d = new Drafts();
  d.add("a", { attachments: ["x"] });
  assert.deepEqual(d.swap("b", "a", draft("")), draft("", "x"));
});

test("a command that moved to another session isn't kept as the old one's draft", () => {
  const d = new Drafts();
  d.swap("a", "b", draft("/new", "keep.txt"));
  d.clearText("a");
  assert.deepEqual(d.swap("b", "a", draft("")), draft("", "keep.txt"));
});
