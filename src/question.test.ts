// Run with `npm test`. The question popup's answer and keys, without what it looks like.
import { test } from "node:test";
import assert from "node:assert/strict";
import { answered, choose, complete, emptyDrafts, questionKey, replies, step, type, type Question } from "./question.ts";

const one: Question = {
  question: "Which database should we use?", header: "Database", multiSelect: false,
  options: [{ label: "Postgres", description: "Relational" }, { label: "SQLite" }],
};
const many: Question = {
  question: "Which platforms matter?", header: "Platforms", multiSelect: true,
  options: [{ label: "Windows" }, { label: "macOS" }, { label: "Linux" }],
};
const key = (k: string, m: Partial<{ ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean; isComposing: boolean }> = {}) =>
  ({ key: k, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...m });

test("single-select keeps one pick, and picking again keeps it", () => {
  let d = emptyDrafts([one])[0];
  d = choose(one, d, "Postgres");
  assert.deepEqual(d.selected, ["Postgres"]);
  d = choose(one, d, "SQLite");
  assert.deepEqual(d.selected, ["SQLite"]);
  d = choose(one, d, "SQLite");
  assert.deepEqual(d.selected, ["SQLite"]);
  assert.equal(choose(one, d, "Mongo"), d, "an unknown label changes nothing");
});

test("multi-select toggles and keeps the options' order", () => {
  let d = emptyDrafts([many])[0];
  d = choose(many, d, "Linux");
  d = choose(many, d, "Windows");
  assert.deepEqual(d.selected, ["Windows", "Linux"]);
  d = choose(many, d, "Linux");
  assert.deepEqual(d.selected, ["Windows"]);
});

test("typing overrides a single pick, and a pick clears typed text", () => {
  let d = choose(one, emptyDrafts([one])[0], "Postgres");
  d = type(one, d, "DuckDB");
  assert.deepEqual(d, { selected: [], text: "DuckDB" });
  d = choose(one, d, "SQLite");
  assert.deepEqual(d, { selected: ["SQLite"], text: "" });
  // Whitespace alone isn't an answer and doesn't clear the pick.
  assert.deepEqual(type(one, d, "  "), { selected: ["SQLite"], text: "  " });
});

test("multi-select keeps its picks beside typed text", () => {
  const d = type(many, choose(many, emptyDrafts([many])[0], "macOS"), "FreeBSD");
  assert.deepEqual(d, { selected: ["macOS"], text: "FreeBSD" });
  assert.deepEqual(replies([{ ...d, text: "  FreeBSD " }]), [{ selected: ["macOS"], text: "FreeBSD" }]);
});

test("submit waits for every question", () => {
  const ds = emptyDrafts([one, many]);
  assert.equal(complete(ds), false);
  ds[0] = choose(one, ds[0], "SQLite");
  assert.equal(complete(ds), false);
  ds[1] = type(many, ds[1], "  ");
  assert.equal(answered(ds[1]), false);
  ds[1] = type(many, ds[1], "BSD");
  assert.equal(complete(ds), true);
  assert.equal(complete([]), false);
});

test("keys: arrows move, Space and Enter pick, Enter in the box submits, Esc dismisses", () => {
  assert.equal(questionKey(key("ArrowDown"), "option"), "next");
  assert.equal(questionKey(key("ArrowRight"), "option"), "next");
  assert.equal(questionKey(key("ArrowUp"), "option"), "prev");
  assert.equal(questionKey(key(" "), "option"), "pick");
  assert.equal(questionKey(key("Enter"), "option"), "pick");
  assert.equal(questionKey(key("Enter"), "text"), "submit");
  assert.equal(questionKey(key("Enter", { shiftKey: true }), "text"), null);
  assert.equal(questionKey(key("Enter", { ctrlKey: true }), "option"), "submit");
  assert.equal(questionKey(key("Escape"), "text"), "dismiss");
  // Arrows and Space in the text box are for typing.
  assert.equal(questionKey(key("ArrowDown"), "text"), null);
  assert.equal(questionKey(key(" "), "text"), null);
  // An IME composing, or a shortcut, is left alone.
  assert.equal(questionKey(key("Enter", { isComposing: true }), "text"), null);
  assert.equal(questionKey(key("a", { ctrlKey: true }), "option"), null);
});

test("arrows go round every option", () => {
  assert.equal(step(0, 5, "next"), 1);
  assert.equal(step(4, 5, "next"), 0);
  assert.equal(step(0, 5, "prev"), 4);
  assert.equal(step(0, 0, "next"), -1);
});
