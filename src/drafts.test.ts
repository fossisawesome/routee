// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { Drafts } from "./drafts.ts";

const memory = () => {
  const m = new Map<string, string>();
  return {
    getItem: (k: string) => m.get(k) ?? null,
    setItem: (k: string, v: string) => void m.set(k, v),
    removeItem: (k: string) => void m.delete(k),
  };
};
const draft = (text: string, ...attachments: string[]) => ({ text, attachments });

test("each session keeps its own unsent prompt and files", () => {
  const d = new Drafts(memory());
  d.keep("a", draft("for a", "a.png"));
  assert.deepEqual(d.swap("a", "b", draft("for a", "a.png")), draft(""));
  d.keep("b", draft("for b"));
  assert.deepEqual(d.swap("b", "a", draft("for b")), draft("for a", "a.png"));
  assert.deepEqual(d.swap("a", "b", draft("")), draft("for b"));
});

test("reopening the same session leaves the box alone", () => {
  assert.deepEqual(new Drafts(memory()).swap("a", "a", draft("typing")), draft("typing"));
});

test("what was typed before there was a session goes into the first one", () => {
  assert.deepEqual(new Drafts(memory()).swap(undefined, "a", draft("hi", "x")), draft("hi", "x"));
});

test("a prompt handed back to a session that isn't open joins its draft", () => {
  const d = new Drafts(memory());
  d.keep("a", draft("half typed"));
  d.add("a", { text: "queued" });
  assert.equal(d.swap("b", "a", draft("")).text, "queued\n\nhalf typed");
});

test("files from a failed send go back to the session that sent them", () => {
  const d = new Drafts(memory());
  d.add("a", { attachments: ["x"] });
  assert.deepEqual(d.swap("b", "a", draft("")), draft("", "x"));
});

test("a command that moved to another session isn't kept as the old one's draft", () => {
  const d = new Drafts(memory());
  d.keep("a", draft("/new", "keep.txt"));
  d.clearText("a");
  assert.deepEqual(d.swap("b", "a", draft("")), draft("", "keep.txt"));
});

test("drafts are still there after a restart", () => {
  const disk = memory();
  const before = new Drafts(disk);
  before.keep("a", draft("half typed", "a.png"));
  before.keep("", draft("no chat yet"));
  const after = new Drafts(disk);
  assert.deepEqual(after.load("a"), draft("half typed", "a.png"));
  assert.deepEqual(after.load(""), draft("no chat yet"));
});

test("an emptied or deleted draft leaves nothing behind", () => {
  const disk = memory();
  const d = new Drafts(disk);
  d.keep("a", draft("x"));
  d.keep("a", draft(""));
  assert.equal(disk.getItem("routee.draft.a"), null);
  d.keep("b", draft("y"));
  d.drop("b");
  assert.deepEqual(d.load("b"), draft(""));
});

test("what was typed before there was a session isn't kept twice", () => {
  const d = new Drafts(memory());
  d.keep("", draft("hi"));
  d.swap(undefined, "a", draft("hi"));
  assert.deepEqual(d.load(""), draft(""));
});

test("a draft that can't be read or stored doesn't break the box", () => {
  const d = new Drafts({ getItem: () => "{nonsense", setItem: () => { throw new Error("full"); }, removeItem: () => {} });
  d.keep("a", draft("x"));
  assert.deepEqual(d.load("a"), draft(""));
});

test("leaving a session doesn't undo what another window typed there", () => {
  const disk = memory();
  new Drafts(disk).keep("a", draft("typed in the other window"));
  const mine = new Drafts(disk);
  mine.swap("a", "b", draft(""));
  assert.deepEqual(mine.load("a"), draft("typed in the other window"));
});
