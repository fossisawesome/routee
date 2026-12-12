// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { baseName, crumbs, toggled, visible, type DirEntry } from "./pathpick.ts";

test("a Windows path is broken at each folder, from the drive", () => {
  assert.deepEqual(crumbs("C:\\Users\\kirk"), [
    { name: "C:", path: "C:\\" },
    { name: "Users", path: "C:\\Users" },
    { name: "kirk", path: "C:\\Users\\kirk" },
  ]);
  assert.deepEqual(crumbs("D:\\"), [{ name: "D:", path: "D:\\" }]);
  assert.deepEqual(crumbs("D:/a/b").map((c) => c.path), ["D:\\", "D:\\a", "D:\\a\\b"]);
});

test("a Unix path is broken at each folder, from the root", () => {
  assert.deepEqual(crumbs("/home/kirk"), [
    { name: "/", path: "/" },
    { name: "home", path: "/home" },
    { name: "kirk", path: "/home/kirk" },
  ]);
  assert.deepEqual(crumbs("/"), [{ name: "/", path: "/" }]);
});

test("nothing to break gives nothing", () => {
  assert.deepEqual(crumbs(""), []);
});

const e = (name: string, dir: boolean, hidden = false): DirEntry => ({ name, path: `/x/${name}`, dir, hidden });
const list = [e("src", true), e(".git", true, true), e("a.txt", false), e("Notes.md", false), e(".env", false, true)];

test("folder mode shows folders only, files mode shows both", () => {
  assert.deepEqual(visible(list, { mode: "folder", showHidden: false, query: "" }).map((x) => x.name), ["src"]);
  assert.deepEqual(visible(list, { mode: "files", showHidden: false, query: "" }).map((x) => x.name), ["src", "a.txt", "Notes.md"]);
});

test("hidden items show only when asked for", () => {
  assert.deepEqual(visible(list, { mode: "files", showHidden: true, query: "" }).map((x) => x.name), ["src", ".git", "a.txt", "Notes.md", ".env"]);
});

test("the search matches names anywhere, ignoring case", () => {
  assert.deepEqual(visible(list, { mode: "files", showHidden: false, query: " NOTE " }).map((x) => x.name), ["Notes.md"]);
  assert.deepEqual(visible(list, { mode: "files", showHidden: false, query: "zzz" }), []);
});

test("toggling adds a path at the end and a second time takes it away", () => {
  assert.deepEqual(toggled(["a"], "b"), ["a", "b"]);
  assert.deepEqual(toggled(["a", "b"], "a"), ["b"]);
});

test("baseName is the last part, with or without a trailing slash", () => {
  assert.equal(baseName("C:\\a\\b.txt"), "b.txt");
  assert.equal(baseName("/a/b/"), "b");
  assert.equal(baseName("/"), "/");
});
