// Run with `npm test`. The window's shell, without what it looks like.
import { test } from "node:test";
import assert from "node:assert/strict";
import "./dev/runes.mjs";

const { closePalette, initShell, onEvent, shell } = await import("./shell.svelte.ts");

initShell({ session: { refreshSoon() {}, focus() {} }, design: {} } as any);

test("an approval that arrives while the palette is open shows once it closes", () => {
  shell.palette = true;
  onEvent({ type: "permission", request_id: "1", session_id: "a", tool_name: "Bash", input: {} } as any);
  assert.equal(shell.approval, null);
  closePalette();
  assert.equal(shell.approval?.request_id, "1");
});
