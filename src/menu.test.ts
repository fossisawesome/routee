// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { menuItems } from "./menu.ts";

const field = { selected: true, secret: false, readOnly: false, empty: false };
const shape = (t: Parameters<typeof menuItems>[0]) => menuItems(t).map((i) => (i.disabled ? `-${i.id}` : i.id));

test("a field with a selection offers everything", () => {
  assert.deepEqual(shape({ field }), ["cut", "copy", "paste", "all"]);
});

test("with nothing selected there is nothing to cut or copy", () => {
  assert.deepEqual(shape({ field: { ...field, selected: false } }), ["-cut", "-copy", "paste", "all"]);
});

test("a secret can't be cut or copied out", () => {
  assert.deepEqual(shape({ field: { ...field, secret: true } }), ["-cut", "-copy", "paste", "all"]);
});

test("a read-only field can't be changed", () => {
  assert.deepEqual(shape({ field: { ...field, readOnly: true } }), ["-cut", "copy", "-paste", "all"]);
});

test("an empty field still takes a paste: the clipboard isn't read to find out", () => {
  assert.deepEqual(shape({ field: { ...field, selected: false, empty: true } }), ["-cut", "-copy", "paste", "-all"]);
});

test("a chat offers rename and delete, selected text offers copy", () => {
  assert.deepEqual(shape({ chat: { pinned: false, archived: false } }), ["pin", "rename", "archive", "delete"]);
  assert.deepEqual(shape({ chat: { pinned: false, archived: true } }), ["rename", "archive", "delete"]);
  assert.deepEqual(shape({ selection: true }), ["copy"]);
  // A chat's row wins over a stray selection.
  assert.deepEqual(shape({ chat: { pinned: true, archived: false }, selection: true }), ["pin", "rename", "archive", "delete"]);
});

test("anywhere else there is no menu", () => {
  assert.deepEqual(menuItems({}), []);
});
