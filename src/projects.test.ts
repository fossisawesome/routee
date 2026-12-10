// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { folderKey, foldersFound, groupByProject, recentFolders, showContext, statusNotices, urgent, visibleChats, sections } from "./projects.ts";

const chat = (id: string, cwd: string, updated: number, status = "") => ({ id, title: id, cwd, updated, status, open_tasks: 0 });

test("two spellings of one folder are one project", () => {
  assert.equal(folderKey("C:\\Work\\Shop\\"), folderKey("c:/work/shop"));
  assert.notEqual(folderKey("/home/a/Shop"), folderKey("/home/a/shop"));
  const g = groupByProject([chat("a", "C:\\Work\\Shop", 2), chat("b", "c:/work/shop/", 1)] as any);
  assert.equal(g.length, 1);
  assert.deepEqual(g[0].chats.map((c) => c.id), ["a", "b"]);
  assert.equal(g[0].name, "Shop");
});

test("projects go newest first, chats without a folder last", () => {
  const g = groupByProject([chat("none", "", 99), chat("old", "/x/old", 1), chat("new", "/x/new", 5)] as any);
  assert.deepEqual(g.map((p) => p.name), ["new", "old", "No folder"]);
});

test("folders with the same name are told apart by their parent", () => {
  const g = groupByProject([chat("a", "/work/api", 2), chat("b", "/home/api", 1)] as any);
  assert.deepEqual(g.map((p) => p.name), ["api · work", "api · home"]);
});

test("five chats show, and always the open one", () => {
  const [p] = groupByProject(Array.from({ length: 9 }, (_, i) => chat(`c${i}`, "/x", 100 - i)) as any);
  assert.equal(visibleChats(p, null, false).length, 5);
  assert.deepEqual(visibleChats(p, "c7", false).map((c) => c.id), ["c0", "c1", "c2", "c3", "c4", "c7"]);
  assert.equal(visibleChats(p, null, true).length, 9);
});

test("recent folders are unique, newest first and capped", () => {
  const list = [chat("a", "/x/one", 1), chat("b", "/x/two", 3), chat("c", "/x/one/", 2), chat("d", "", 9)];
  assert.deepEqual(recentFolders(list as any).map((f) => f.name), ["two", "one"]);
  assert.equal(recentFolders(list as any, 1).length, 1);
});

test("a folder search looks past the few that are listed", () => {
  const all = Array.from({ length: 20 }, (_, i) => ({ cwd: `C:/Work/p${i}` }));
  assert.equal(foldersFound(all, "").length, 8);
  assert.deepEqual(foldersFound(all, " WORK/P19 "), [{ cwd: "C:/Work/p19" }]);
});

test("the most urgent status wins", () => {
  assert.equal(urgent([chat("a", "", 1, "running"), chat("b", "", 1, "error"), chat("c", "", 1, "waiting")] as any), "waiting");
  assert.equal(urgent([chat("a", "", 1)] as any), "");
});

test("context size shows from 70% of the compact threshold", () => {
  assert.equal(showContext(69_000, 100_000), false);
  assert.equal(showContext(70_000, 100_000), true);
});

const config = { opencode: { enabled: true }, codex: { enabled: false }, optimize: { enabled: false } };
const tools = { claude_path: "claude", opencode_path: "opencode", codex_path: null };
const account = (over = {}) => ({ account: { name: "work", enabled: true }, signed_in: true, active: true, limited_until: null, pct: 10, ...over });
const notices = (c: any = config, t: any = tools, a: any = [account()]) => statusNotices(c, t, a).map((n) => n.text);

test("a healthy setup says nothing", () => {
  assert.deepEqual(notices(), []);
  assert.deepEqual(notices(config, null), []);
});

test("only what needs the user is listed", () => {
  assert.deepEqual(notices(config, { ...tools, claude_path: null }), ["Claude Code not found"]);
  assert.deepEqual(notices(config, { ...tools, opencode_path: null }), ["opencode not found"]);
  assert.deepEqual(notices({ ...config, codex: { enabled: true } }), ["Codex not found"]);
  assert.deepEqual(notices(config, tools, [account({ signed_in: false })]), ["work: sign in needed"]);
  assert.deepEqual(notices(config, tools, [account({ pct: 80 })]), ["work: 80% used"]);
  assert.deepEqual(notices(config, tools, [account({ limited_until: 5 })]), ["work is limited"]);
  assert.deepEqual(notices({ ...config, optimize: { enabled: true } }), ["Token saver on"]);
});

test("pinned chats come first and archived ones last, out of their folders", () => {
  const chat = (id: string, more: object = {}) => ({ id, title: id, cwd: "/p", updated: 1, open_tasks: 0, status: "", ...more });
  const got = sections([chat("a"), chat("b", { pinned: true }), chat("c", { archived: true })]);
  assert.deepEqual(got.map((s) => [s.name, s.chats.map((c) => c.id)]), [["Pinned", ["b"]], ["p", ["a"]], ["Archived", ["c"]]]);
});
