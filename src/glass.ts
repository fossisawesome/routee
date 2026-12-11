// Liquid glass: real refraction, not just blur. Each glass surface gets an SVG filter whose
// displacement map is computed from Snell's law across a convex bezel, applied with
// `backdrop-filter: url(#…)`. Red, green and blue are displaced by slightly different amounts, so
// the rim disperses light like thick glass. The maths is pure (tested); the DOM part is below.

export const UI_THEMES = ["routee", "glass"] as const;
export type UiTheme = (typeof UI_THEMES)[number];

/** Unknown or missing names fall back to the default UI. */
export function uiThemeName(v: string | undefined | null): UiTheme {
  return (UI_THEMES as readonly string[]).includes(v ?? "") ? (v as UiTheme) : "routee";
}

const EDGE = 0.0005;

function rawBend(x: number, ior: number): number {
  const u = Math.max(EDGE, x);
  const slope = (1 - u) / Math.sqrt(1 - (1 - u) * (1 - u));
  const a1 = Math.atan(slope);
  return Math.tan(a1 - Math.asin(Math.sin(a1) / ior));
}

/**
 * How far a ray is bent at `t` across the bezel (0 = outer edge, 1 = where the surface goes flat),
 * 0..1 relative to the strongest bend. The surface is a convex circle arc; the ray enters
 * vertically and refracts by Snell's law with refractive index `ior`.
 */
export function bend(t: number, ior = 1.5): number {
  const x = Math.min(1, Math.max(0, t));
  if (x >= 1) return 0;
  const peak = rawBend(0, ior);
  return peak === 0 ? 0 : Math.min(1, rawBend(x, ior) / peak);
}

/** Distance inside a rounded rectangle's edge (>= 0 inside) and the outward normal there. */
export function roundedRectEdge(x: number, y: number, w: number, h: number, r: number): { depth: number; nx: number; ny: number } {
  const rad = Math.min(r, w / 2, h / 2);
  const px = x - w / 2, py = y - h / 2;
  const qx = Math.abs(px) - (w / 2 - rad), qy = Math.abs(py) - (h / 2 - rad);
  const sx = px < 0 ? -1 : 1, sy = py < 0 ? -1 : 1;
  if (qx > 0 && qy > 0) {
    const len = Math.hypot(qx, qy) || 1;
    return { depth: rad - len, nx: (sx * qx) / len, ny: (sy * qy) / len };
  }
  return qx > qy
    ? { depth: rad - qx, nx: sx, ny: 0 }
    : { depth: rad - qy, nx: 0, ny: sy };
}

/**
 * RGBA displacement map for `feDisplacementMap` (R = x, G = y, 128 = no shift). Inside the bezel,
 * pixels are pulled from toward the middle by `bend`, which is what makes the edge look like a lens.
 */
export function displacementMap(w: number, h: number, radius: number, bezel: number, ior = 1.5): Uint8ClampedArray {
  const out = new Uint8ClampedArray(w * h * 4);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const e = roundedRectEdge(x + 0.5, y + 0.5, w, h, radius);
      const m = e.depth >= 0 && e.depth < bezel ? bend(e.depth / bezel, ior) : 0;
      const i = (y * w + x) * 4;
      out[i] = 128 + 127 * -e.nx * m;
      out[i + 1] = 128 + 127 * -e.ny * m;
      out[i + 2] = 128;
      out[i + 3] = 255;
    }
  }
  return out;
}

/** Where the light comes from: the top left, so the rim catches it there and, dimmer, opposite. */
const LIGHT = [-Math.SQRT1_2, -Math.SQRT1_2] as const;

/**
 * RGBA rim light for the same shape: white, with alpha strongest where the edge faces the light
 * (or directly away from it) and fading within a few pixels of the edge.
 */
export function specularMap(w: number, h: number, radius: number, width = 2): Uint8ClampedArray {
  const out = new Uint8ClampedArray(w * h * 4);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const e = roundedRectEdge(x + 0.5, y + 0.5, w, h, radius);
      const i = (y * w + x) * 4;
      out[i] = out[i + 1] = out[i + 2] = 255;
      if (e.depth < 0 || e.depth > width * 4) continue;
      const facing = Math.abs(e.nx * LIGHT[0] + e.ny * LIGHT[1]);
      const lit = (e.nx * LIGHT[0] + e.ny * LIGHT[1]) > 0 ? 1 : 0.55;
      out[i + 3] = 255 * Math.min(1, facing ** 3 * lit * Math.exp(-e.depth / width) * 0.9);
    }
  }
  return out;
}

/** Filter parameters for an element of this size. */
export function glassParams(w: number, h: number): { bezel: number; scale: number } {
  const bezel = Math.max(4, Math.min(28, Math.min(w, h) * 0.35));
  return { bezel, scale: Math.round(bezel * 1.6) };
}

// ---------- DOM ----------

// The titlebar and sidebar run into the window edge, so refracting their rim would show nothing: blur only.
const SELECTOR = "dialog, .popover, .ctx, .toast, .card-body, .group, .prompt";
const NS = "http://www.w3.org/2000/svg";
let host: SVGDefsElement | null = null;
let mo: MutationObserver | null = null;
/** The frame callbacks the queue needs: real `requestAnimationFrame` in the page, fakes in tests. */
export type Frames = { request(cb: () => void): number; cancel(id: number): void };

/**
 * One filter rebuild per element per frame, so dragging the window edge doesn't redraw maps every event.
 * `clear()` drops whatever is queued and cancels the pending frame, so nothing runs after teardown.
 */
export function makeFitQueue(run: (el: HTMLElement) => void, frames: Frames) {
  const dirty = new Set<HTMLElement>();
  let frame = 0;
  return {
    later(el: HTMLElement) {
      dirty.add(el);
      if (!frame) frame = frames.request(() => { frame = 0; const todo = [...dirty]; dirty.clear(); for (const e of todo) run(e); });
    },
    clear() {
      if (frame) frames.cancel(frame);
      frame = 0;
      dirty.clear();
    },
  };
}

/** How long a resize must stop changing before the map is rebuilt. */
export const REFIT_QUIET_MS = 120;

/** True once the last resize event is at least `quietMs` old: the size has settled, so rebuild the map. */
export function refitDue(lastResizeAt: number, now: number, quietMs = REFIT_QUIET_MS): boolean {
  return now - lastResizeAt >= quietMs;
}

const queue = makeFitQueue((el) => { if (el.isConnected) fit(el); }, {
  request: (cb) => requestAnimationFrame(cb),
  cancel: (id) => cancelAnimationFrame(id),
});
// Resizes are debounced: a window drag rebuilds each map once, when it stops. The first fit is not delayed.
const lastResize = new WeakMap<HTMLElement, number>();
const settling = new Set<HTMLElement>();
function settle(el: HTMLElement) {
  if (!settling.has(el)) return;
  const now = performance.now();
  const last = lastResize.get(el) ?? 0;
  if (!refitDue(last, now)) { setTimeout(() => settle(el), REFIT_QUIET_MS - (now - last)); return; }
  settling.delete(el);
  queue.later(el);
}
function later(el: HTMLElement) {
  lastResize.set(el, performance.now());
  if (!ids.has(el)) { queue.later(el); return; }
  if (settling.has(el)) return;
  settling.add(el);
  settle(el);
}
const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver((es) => { for (const e of es) later(e.target as HTMLElement); });
const seen = new WeakSet<Element>();
let nextId = 0;
const ids = new WeakMap<Element, string>();

function ensureHost(): SVGDefsElement {
  if (host) return host;
  const svg = document.createElementNS(NS, "svg");
  svg.setAttribute("width", "0"); svg.setAttribute("height", "0");
  svg.setAttribute("aria-hidden", "true");
  svg.style.cssText = "position:absolute;pointer-events:none";
  host = document.createElementNS(NS, "defs");
  svg.appendChild(host);
  document.body.appendChild(svg);
  return host;
}

const urls = new Map<string, string>();

function mapUrl(kind: "d" | "s", w: number, h: number, radius: number, bezel: number): string {
  const key = `${kind} ${w} ${h} ${radius} ${bezel}`;
  const hit = urls.get(key);
  if (hit) return hit;
  if (urls.size > 64) urls.clear();
  // Big panels get a half-size map; the filter stretches it, and a bezel is smooth anyway.
  const k = w * h > 160_000 ? 0.5 : 1;
  const mw = Math.max(1, Math.round(w * k)), mh = Math.max(1, Math.round(h * k));
  const c = document.createElement("canvas");
  c.width = mw; c.height = mh;
  const ctx = c.getContext("2d");
  if (!ctx) return "";
  const img = ctx.createImageData(mw, mh);
  img.data.set(kind === "d" ? displacementMap(mw, mh, radius * k, bezel * k) : specularMap(mw, mh, radius * k, 1.5 * k));
  ctx.putImageData(img, 0, 0);
  const url = c.toDataURL("image/png");
  urls.set(key, url);
  return url;
}

/** One colour channel, displaced by its own amount. */
function channel(scale: number, keep: string, out: string): string {
  return `<feDisplacementMap in="SourceGraphic" in2="m" scale="${scale}" xChannelSelector="R" yChannelSelector="G" result="d${out}"/>` +
    `<feColorMatrix in="d${out}" type="matrix" values="${keep}" result="${out}"/>`;
}

function fit(el: HTMLElement) {
  const w = Math.round(el.offsetWidth), h = Math.round(el.offsetHeight);
  if (w < 8 || h < 8) return;
  // Every glass surface has one radius on all four corners (checked for each selector in SELECTOR), so the
  // top-left value stands for them all. An element with uneven corners would need each corner's radius.
  const radius = parseFloat(getComputedStyle(el).borderTopLeftRadius) || 0;
  const { bezel, scale } = glassParams(w, h);
  let id = ids.get(el);
  if (!id) { id = `glass-${nextId++}`; ids.set(el, id); }
  const url = mapUrl("d", w, h, radius, bezel);
  const spec = mapUrl("s", w, h, radius, bezel);
  if (!url || !spec) return;
  let f = document.getElementById(id) as unknown as SVGElement | null;
  if (!f) { f = document.createElementNS(NS, "filter"); f.id = id; ensureHost().appendChild(f); }
  f.setAttribute("filterUnits", "userSpaceOnUse");
  f.setAttribute("primitiveUnits", "userSpaceOnUse");
  f.setAttribute("x", "0"); f.setAttribute("y", "0"); f.setAttribute("width", String(w)); f.setAttribute("height", String(h));
  f.setAttribute("color-interpolation-filters", "sRGB");
  f.innerHTML =
    `<feImage href="${url}" x="0" y="0" width="${w}" height="${h}" preserveAspectRatio="none" result="m"/>` +
    channel(scale, "1 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 1 0", "r") +
    channel(Math.round(scale * 0.93), "0 0 0 0 0  0 1 0 0 0  0 0 0 0 0  0 0 0 1 0", "g") +
    channel(Math.round(scale * 0.86), "0 0 0 0 0  0 0 0 0 0  0 0 1 0 0  0 0 0 1 0", "b") +
    `<feBlend in="r" in2="g" mode="screen" result="rg"/><feBlend in="rg" in2="b" mode="screen" result="rgb"/>` +
    `<feImage href="${spec}" x="0" y="0" width="${w}" height="${h}" preserveAspectRatio="none" result="s"/>` +
    `<feBlend in="s" in2="rgb" mode="normal"/>`;
  el.style.setProperty("--glass-filter", `url(#${id})`);
}

/** Elements that left the page take their filters with them, or toasts would pile them up. */
function release(root: Element) {
  for (const el of [root, ...root.querySelectorAll("*")]) {
    // Every element is forgotten, not only those with a filter: one that never got a filter (too small to fit)
    // stayed in `seen` and kept its resize observation after removal, so the observer kept the detached element alive.
    const id = ids.get(el);
    if (id) {
      document.getElementById(id)?.remove();
      ids.delete(el);
    }
    seen.delete(el);
    ro?.unobserve(el);
  }
}

function adopt(root: ParentNode) {
  const found = root instanceof Element && root.matches(SELECTOR) ? [root, ...root.querySelectorAll(SELECTOR)] : [...root.querySelectorAll(SELECTOR)];
  for (const el of found) {
    if (seen.has(el)) continue;
    seen.add(el);
    ro?.observe(el);
  }
}

/**
 * Only Chromium-based engines (WebView2 on Windows, Chrome, Edge) paint `backdrop-filter: url(#…)`.
 * WebKit (macOS Tauri, Safari) accepts the declaration and paints nothing, so there we keep the blur only.
 */
export function refractsBackdrop(ua: string): boolean {
  return /\bChrome\/|\bEdg\//.test(ua);
}

/** Switches the refraction filters on or off. The look itself is CSS under `[data-ui="glass"]`. */
export function setGlass(on: boolean) {
  if (on && refractsBackdrop(typeof navigator === "undefined" ? "" : navigator.userAgent)) {
    if (mo) return;
    adopt(document.body);
    mo = new MutationObserver((ms) => {
      for (const m of ms) {
        for (const n of m.removedNodes) if (n instanceof Element && !n.isConnected) release(n);
        for (const n of m.addedNodes) if (n instanceof Element) adopt(n);
      }
    });
    mo.observe(document.body, { childList: true, subtree: true });
  } else {
    mo?.disconnect(); mo = null;
    ro?.disconnect();
    queue.clear();
    settling.clear();
    host?.replaceChildren();
    for (const el of document.querySelectorAll<HTMLElement>("[style*='--glass-filter']")) el.style.removeProperty("--glass-filter");
    document.querySelectorAll(SELECTOR).forEach((el) => seen.delete(el));
  }
}

/** Applies the interface style: the attribute the CSS keys on, and the filters when it is glass. */
export function applyUiTheme(name: string | undefined | null) {
  const ui = uiThemeName(name);
  document.documentElement.dataset.ui = ui;
  setGlass(ui === "glass");
}
