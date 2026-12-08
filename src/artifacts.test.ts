// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { blocksIn, filesIn, versionsOf } from "./artifacts.ts";

const page = (title: string, lines = 15) =>
  ["```html", `<title>${title}</title>`, ...Array.from({ length: lines - 1 }, (_, i) => `<p>${i}</p>`), "```"].join("\n");

test("a long html or svg block is an artifact, named by its title", () => {
  const [b] = blocksIn(`Here:\n\n${page("Report")}`);
  assert.equal(b.kind, "html");
  assert.equal(b.name, "Report");
  assert.ok(b.code.startsWith("<title>"));
  const svg = ["```svg", ...Array(15).fill("<g/>"), "```"].join("\n");
  assert.deepEqual(blocksIn(svg).map((x) => [x.kind, x.name]), [["svg", "Drawing"]]);
});

test("short blocks and other languages are not", () => {
  assert.equal(blocksIn(page("x", 14)).length, 0);
  assert.equal(blocksIn(["```ts", ...Array(30).fill("a"), "```"].join("\n")).length, 0);
  assert.equal(blocksIn("<p>no fence</p>".repeat(30)).length, 0);
});

test("written documents are artifacts, other files and tools are not", () => {
  assert.deepEqual(filesIn("Write", { file_path: "/p/a.html" }), ["/p/a.html"]);
  assert.deepEqual(filesIn("Edit", { file_path: "a.MD, b.rs, c.svg" }), ["a.MD", "c.svg"]);
  assert.deepEqual(filesIn("Read", { file_path: "a.html" }), []);
  assert.deepEqual(filesIn("Write", {}), []);
  assert.deepEqual(filesIn("Write", null), []);
});

test("versions are the same page over the chat, repeats once", () => {
  const texts = [page("A", 15), page("B"), page("A", 16), page("A", 16)];
  const v = versionsOf(texts, "html", "A");
  assert.equal(v.length, 2);
  assert.ok(v[1].includes("<p>14</p>"));
});
