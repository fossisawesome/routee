import assert from "node:assert/strict";
import { test } from "node:test";
import type { Decision, RouteEstimate } from "./api.ts";
import { estimateLabel, previewKey, RoutePreview, type PreviewAsk } from "./route-preview.ts";

const est = (alias: string, effort: string, cost_usd: number | null) => ({ decision: { alias, effort } as Decision, cost_usd }) as RouteEstimate;
const ask = (text: string, extra: Partial<PreviewAsk> = {}): PreviewAsk => ({ text, mode: "auto", sessionId: "s1", ...extra });

test("the label says estimate and matches the phone's words", () => {
  // The same strings are pinned in router.rs (the_estimate_label_says_estimate_and_matches_the_app).
  assert.equal(estimateLabel(est("Opus", "high", 0.0123)), "Estimate: Opus · high · ~$0.012");
  assert.equal(estimateLabel(est("Opus", "high", 1.5)), "Estimate: Opus · high · ~$1.50");
  assert.equal(estimateLabel(est("Opus", "high", 0)), "Estimate: Opus · high · ~$0");
  assert.equal(estimateLabel(est("Sonnet", "low", 0.0001)), "Estimate: Sonnet · low · ~<$0.001");
  assert.equal(estimateLabel(est("Sonnet", "low", null)), "Estimate: Sonnet · low");
});

test("a blank draft has nothing to preview and the same ask has the same key", () => {
  assert.equal(previewKey(ask("   ")), null);
  assert.equal(previewKey(ask("fix it ")), previewKey(ask(" fix it")));
  assert.notEqual(previewKey(ask("fix it")), previewKey(ask("fix it", { model: "opus" })));
  assert.notEqual(previewKey(ask("fix it")), previewKey(ask("fix it", { sessionId: null })));
});

function rig() {
  const timers: { fn: () => void; ms: number; id: number }[] = [];
  let next = 1;
  const shown: string[] = [];
  const asked: PreviewAsk[] = [];
  const answers: ((e: RouteEstimate) => void)[] = [];
  const rejects: ((e: unknown) => void)[] = [];
  const p = new RoutePreview(
    (a) => { asked.push(a); return new Promise<RouteEstimate>((res, rej) => { answers.push(res); rejects.push(rej); }); },
    (l) => shown.push(l),
    500,
    { set: (fn, ms) => { const id = next++; timers.push({ fn, ms, id }); return id; }, clear: (id) => { const i = timers.findIndex((t) => t.id === id); if (i >= 0) timers.splice(i, 1); } },
  );
  const fire = () => timers.shift()!.fn();
  return { p, timers, shown, asked, answers, rejects, fire };
}
const tick = () => new Promise((r) => setImmediate(r));

test("typing keeps pushing the ask back, and only the last draft is asked, once", async () => {
  const r = rig();
  r.p.update(ask("f"));
  r.p.update(ask("fi"));
  r.p.update(ask("fix "));
  assert.equal(r.timers.length, 1);
  assert.equal(r.timers[0].ms, 500);
  assert.equal(r.asked.length, 0, "nothing is asked while typing");
  r.fire();
  assert.deepEqual(r.asked.map((a) => a.text), ["fix"]);
  r.answers[0](est("Haiku", "low", null));
  await tick();
  assert.deepEqual(r.shown, ["Estimate: Haiku · low"]);
  // The same draft again asks nothing.
  r.p.update(ask("fix"));
  assert.equal(r.timers.length, 0);
});

test("an answer that comes back after the draft changed is dropped", async () => {
  const r = rig();
  r.p.update(ask("one"));
  r.fire();
  r.p.update(ask("one two"));
  r.answers[0](est("Old", "low", null));
  await tick();
  assert.deepEqual(r.shown, []);
});

test("an empty draft clears the label at once, and a failed ask leaves none", async () => {
  const r = rig();
  r.p.update(ask("go"));
  r.fire();
  r.rejects[0](new Error("no"));
  await tick();
  assert.deepEqual(r.shown, [""]);
  r.p.update(ask(" "));
  assert.deepEqual(r.shown, ["", ""]);
  assert.equal(r.timers.length, 0);
  r.p.clear();
  assert.equal(r.timers.length, 0);
});
