// Run with `npm test`. The panel that shows what an agent made.
import { test } from "node:test";
import assert from "node:assert/strict";
import { backend, called, settle } from "../dev/runes.mjs";
import { draw } from "../dev/page.mjs";

const { SvelteMap } = await import("svelte/reactivity");

test("the page is sent again when the folder's trust changes, not on each tool result", async () => {
  backend({ artifact_publish: () => "http://127.0.0.1/x" });
  const now = new SvelteMap<string, any>([["tick", 1], ["trusted", false]]);
  const artifact = { name: "page", kind: "html", versions: ["<p>hi</p>"], at: 0 };
  const { flush } = await draw("components/ArtifactPane.svelte", {
    artifact, session: "a", pick() {}, close() {},
    get tick() { return now.get("tick"); },
    get trusted() { return now.get("trusted"); },
  });
  await settle();
  assert.equal(called("artifact_publish").length, 1);
  for (const tick of [2, 3]) {
    now.set("tick", tick);
    flush();
  }
  assert.equal(called("artifact_publish").length, 1);
  now.set("trusted", true);
  flush();
  assert.equal(called("artifact_publish").length, 2);
});
