// Run with `npm test`. The pure maths behind the liquid-glass UI (src/glass.ts).
import { test } from "node:test";
import assert from "node:assert/strict";
import { bend, displacementMap, specularMap, glassParams, roundedRectEdge, uiThemeName, refractsBackdrop, makeFitQueue, refitDue, REFIT_QUIET_MS } from "./glass.ts";

test("ui theme names: routee is the default, unknown names fall back to it", () => {
  assert.equal(uiThemeName(undefined), "routee");
  assert.equal(uiThemeName(""), "routee");
  assert.equal(uiThemeName("nope"), "routee");
  assert.equal(uiThemeName("glass"), "glass");
  assert.equal(uiThemeName("routee"), "routee");
});

test("bend: strongest at the edge, none where the surface is flat, never rising inward", () => {
  assert.equal(bend(0), 1);
  assert.equal(bend(1), 0);
  assert.equal(bend(2), 0);
  let prev = 1;
  for (let t = 0.05; t < 1; t += 0.05) {
    const b = bend(t);
    assert.ok(b <= prev + 1e-9 && b >= 0, `bend(${t.toFixed(2)}) = ${b}`);
    prev = b;
  }
});

test("a higher refractive index bends more at mid-bezel", () => {
  assert.ok(bend(0.5, 1.2) !== bend(0.5, 1.8));
});

test("roundedRectEdge: depth and outward normal", () => {
  const left = roundedRectEdge(2, 50, 100, 100, 10);
  assert.equal(left.depth, 2);
  assert.deepEqual([left.nx, left.ny], [-1, 0]);
  const centre = roundedRectEdge(50, 50, 100, 100, 10);
  assert.equal(centre.depth, 50);
  const corner = roundedRectEdge(1, 1, 100, 100, 20);
  assert.ok(corner.depth < 2 && corner.nx < 0 && corner.ny < 0);
});

test("displacementMap: neutral in the middle, pulls inward at the edges", () => {
  const w = 60, h = 40;
  const m = displacementMap(w, h, 12, 10);
  const px = (x: number, y: number) => { const i = (y * w + x) * 4; return [m[i], m[i + 1], m[i + 3]]; };
  assert.deepEqual(px(30, 20), [128, 128, 255]);
  const left = px(0, 20), right = px(w - 1, 20), top = px(30, 0), bottom = px(30, h - 1);
  assert.ok(left[0] > 200 && left[1] === 128, `left ${left}`);
  assert.ok(right[0] < 56, `right ${right}`);
  assert.ok(top[1] > 200 && bottom[1] < 56, `top/bottom ${top} ${bottom}`);
});

test("glassParams: bezel stays within bounds and scales the displacement", () => {
  assert.equal(glassParams(1000, 1000).bezel, 28);
  assert.equal(glassParams(20, 20).bezel, 7);
  assert.equal(glassParams(10, 10).bezel, 4);
  const a = glassParams(100, 100), b = glassParams(20, 20);
  assert.ok(a.scale > b.scale);
});

test("specularMap: only a thin rim, brightest facing the light", () => {
  const w = 80, h = 60;
  const m = specularMap(w, h, 14);
  const a = (x: number, y: number) => m[(y * w + x) * 4 + 3];
  assert.equal(a(40, 30), 0);
  assert.equal(a(40, 20), 0);
  assert.ok(a(40, 0) > 40, "top edge is lit");
  assert.ok(a(0, 30) > 40, "left edge is lit");
  assert.ok(a(40, 0) > a(40, h - 1), "far side is dimmer than the lit side");
  assert.ok(a(40, h - 1) > 0, "far side still catches some light");
  assert.ok(a(40, 0) > a(40, 3), "fades inward");
});

test("refraction only on Chromium engines; WebKit keeps the blur", () => {
  // WebView2 (Windows) and Chrome/Edge paint backdrop-filter url(#…).
  assert.equal(refractsBackdrop("Mozilla/5.0 (Windows NT 10.0) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0 Safari/537.36 Edg/120.0"), true);
  assert.equal(refractsBackdrop("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36"), true);
  // macOS Tauri (WKWebView) and Safari parse the declaration and paint nothing.
  assert.equal(refractsBackdrop("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Safari/605.1.15"), false);
  assert.equal(refractsBackdrop(""), false);
});

test("fit queue: one run per element per frame, and clear() stops anything still queued", () => {
  const frames: Array<() => void> = [];
  const ran: string[] = [];
  const q = makeFitQueue((el) => ran.push(el), {
    request: (cb) => (frames.push(cb), frames.length),
    cancel: (id) => { frames[id - 1] = () => {}; },
  });
  q.later("a"); q.later("a"); q.later("b");
  frames.splice(0).forEach((f) => f());
  assert.deepEqual(ran, ["a", "b"]);

  // Teardown while a frame is queued: the queued fit must not run afterwards.
  q.later("c");
  q.clear();
  frames.splice(0).forEach((f) => f());
  assert.deepEqual(ran, ["a", "b"]);
});

test("refit waits until a resize has been quiet for the settle time", () => {
  // During a window drag every frame changes the size; the map is rebuilt once it stops changing.
  assert.equal(refitDue(0, 0), false);
  assert.equal(refitDue(0, REFIT_QUIET_MS - 1), false);
  assert.equal(refitDue(0, REFIT_QUIET_MS), true);
  assert.equal(refitDue(1000, 1016), false, "a frame ago is still resizing");
});
