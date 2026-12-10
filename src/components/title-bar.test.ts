// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import "../dev/runes.mjs";
import { draw } from "../dev/page.mjs";

const { sidebar } = await import("../sidebar-state.svelte.ts");

test("the title bar leaves the chat's name to the chat's own header", async () => {
  Object.assign(sidebar, { view: "chat", chats: [{ id: "a", title: "My chat" }], current: "a" });
  const { root, flush } = await draw("components/TitleBar.svelte");
  const text = (n: any): string => (n.type === "text" ? n.text : n.children.map(text).join(""));
  assert.equal(text(root).includes("My chat"), false);
  sidebar.view = "design";
  flush();
  assert.equal(text(root).includes("Design"), true);
});
