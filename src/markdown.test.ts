// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { renderMarkdown } from "./markdown.ts";

test("headings, lists, code and tables render", () => {
  const html = renderMarkdown("# Title\n\n- one\n\n```ts\nconst a = 1;\n```\n\n| a |\n|---|\n| b |");
  for (const tag of ["<h1>", "<li>", "<pre><code", "<table>"]) assert.ok(html.includes(tag), tag);
});

test("a single newline stays a line break", () => {
  assert.ok(renderMarkdown("one\ntwo").includes("<br>"));
});

test("raw HTML stays text", () => {
  const html = renderMarkdown('<img src=x onerror="alert(1)"> <script>x</script>');
  assert.ok(!html.includes("<img") && !html.includes("<script"), html);
});

test("script links and images are not made", () => {
  assert.ok(!renderMarkdown("[x](javascript:alert(1))").includes("href"));
  assert.ok(!renderMarkdown("![x](https://example.com/p.png)").includes("<img"));
});
