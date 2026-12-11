// Run with `npm test`. Token lint for styles.css: values that must come from :root tokens.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

/** styles.css is a list of @imports; the tests read the parts joined in that order. */
function loadCss(): string {
  const index = readFileSync(new URL("./styles.css", import.meta.url), "utf8");
  return [...index.matchAll(/@import "\.\/(styles\/[\w-]+\.css)";/g)]
    .map((m) => readFileSync(new URL("./" + m[1], import.meta.url), "utf8"))
    .join("\n");
}
const css = loadCss();
const rootStart = css.indexOf(":root {");
const rootEnd = rootStart + css.slice(rootStart).search(/\r?\n\}\r?\n/);
const root = css.slice(rootStart, rootEnd);
const rest = css.slice(rootEnd);

const TOKENS = [
  "--s-1", "--s-2", "--s-3", "--s-4", "--s-6", "--s-8",
  "--fs-xs", "--fs-sm", "--fs-md", "--fs-lg", "--fs-xl", "--fs-2xl",
  "--r-lg", "--r-pill",
  "--dur-fast", "--dur-base", "--dur-slow",
  "--shadow-sm", "--shadow-md",
  "--scrim", "--scrim-light", "--thumb", "--danger-strong",
  "--z-popover", "--z-sheet", "--z-titlebar", "--z-toast", "--z-menu",
];

test("root defines every design token", () => {
  assert.ok(rootStart >= 0 && rootEnd > rootStart, "could not find :root block");
  for (const t of TOKENS) assert.match(root, new RegExp(`${t}:`), `missing ${t}`);
});

test("z-index is only set from --z-* tokens", () => {
  const bad = [...rest.matchAll(/z-index:\s*([^;}]+)/g)].map((m) => m[1].trim()).filter((v) => !/^var\(--z-/.test(v));
  assert.deepEqual(bad, []);
});

test("no raw close-red or scrim colours outside :root", () => {
  assert.doesNotMatch(rest, /#e81123/);
  assert.doesNotMatch(rest, /rgb\(0 0 0 \/ 0\.(45|3)\)\s*;/);
});

test("transition durations come from tokens", () => {
  // The reduced-motion override (`!important`) is the one place a literal is wanted.
  const bad = [...rest.matchAll(/transition(?:-duration)?:\s*([^;}]+)/g)].map((m) => m[1]).filter((v) => /\b\d+ms\b/.test(v) && !v.includes("!important"));
  assert.deepEqual(bad, []);
});

// Values that sit on the scale must use the token. Off-scale values are listed so new ones are noticed.
const OFF_SCALE_FONT = new Set(["10px", "12.5px", "14px", "17px", "18px"]);

test("on-scale font sizes use --fs-* tokens", () => {
  const bad = [...rest.matchAll(/font-size:\s*([\d.]+px)/g)].map((m) => m[1]).filter((v) => !OFF_SCALE_FONT.has(v));
  assert.deepEqual(bad, []);
});

test("on-scale spacing uses --s-* tokens", () => {
  const bad: string[] = [];
  for (const m of rest.matchAll(/(?:^|[;{\s])(gap|row-gap|column-gap|padding(?:-[a-z]+)?|margin(?:-[a-z]+)?):\s*([^;}]+)/g)) {
    if (/(?<![\w.\-])(4|8|12|16|24|32)px\b/.test(m[2])) bad.push(`${m[1]}: ${m[2].trim()}`);
  }
  assert.deepEqual(bad, []);
});

test("the focus ring is one token, solid, and fields show it too", () => {
  assert.match(root, /--focus-ring:\s*var\(--accent\)/);
  assert.match(rest, /:focus-visible\s*\{[^}]*outline:[^;}]*var\(--focus-ring\)/);
  assert.match(rest, /\.field:focus-visible\s*\{[^}]*outline:[^;}]*var\(--focus-ring\)/);
});

test("touch screens get 44px targets for buttons, segments and fields", () => {
  const m = rest.match(/@media \(hover: none\) and \(pointer: coarse\)\s*\{([\s\S]*?)\n\}/);
  assert.ok(m, "missing coarse-pointer block");
  for (const sel of [".btn", ".seg button", ".field"]) {
    const re = new RegExp(String.raw`${sel.replace(".", String.raw`\.`)}[^{]*\{[^}]*min-height:\s*44px`);
    assert.match(m[1], re, `${sel} needs min-height: 44px`);
  }
});

test("forced-colors mode keeps the focus ring, switches and borders visible", () => {
  const m = rest.match(/@media \(forced-colors: active\)\s*\{([\s\S]*?)\n\}/);
  assert.ok(m, "missing forced-colors block");
  assert.match(m[1], /:focus-visible/);
  assert.match(m[1], /\.switch/);
  assert.match(m[1], /\.btn/);
});

test("popover and context menu share one menu shell", () => {
  assert.match(rest, /\.menu-shell,[^{]*\{[^}]*box-shadow:\s*var\(--shadow\)/);
  const ctx = rest.match(/\n\.ctx\s*\{([^}]*)\}/)?.[1] ?? "";
  const pop = rest.match(/\n\.popover\s*\{([^}]*)\}/)?.[1] ?? "";
  for (const own of [ctx, pop]) assert.doesNotMatch(own, /box-shadow|background:/);
});

test("fields have disabled, read-only and invalid states", () => {
  assert.match(rest, /\.field:disabled/);
  assert.match(rest, /\.field:read-only/);
  assert.match(rest, /\.field\[aria-invalid="true"\][^{]*\{[^}]*var\(--err\)/);
});

test("buttons have a small size", () => {
  assert.match(rest, /\.btn\.sm\s*\{[^}]*min-height:/);
});

test("buttons have a loading state that spins and is skipped under reduced motion", () => {
  assert.match(rest, /\.btn\.loading::before\s*\{[^}]*animation:\s*spin/);
  assert.match(rest, /\.btn\.loading\s*\{[^}]*pointer-events:\s*none/);
  assert.match(rest, /@keyframes spin/);
  const reduce = rest.match(/@media \(prefers-reduced-motion: reduce\)\s*\{([\s\S]*?)\n\}/)?.[1] ?? "";
  assert.match(reduce, /\.btn\.loading::before/);
});

test("tooltips come from data-tip, on hover with a pointer and on keyboard focus", () => {
  assert.match(rest, /\[data-tip\]::after\s*\{[^}]*content:\s*attr\(data-tip\)/);
  assert.match(rest, /\[data-tip\]:focus-visible::after/);
  assert.match(rest, /@media \(hover: hover\) and \(pointer: fine\)\s*\{[^}]*\[data-tip\]:hover::after/);
  assert.match(rest, /\[data-tip\]::after\s*\{[^}]*z-index:\s*var\(--z-popover\)/);
});

test("badges have a tone for each status colour", () => {
  for (const tone of ["ok", "warn", "err", "acc"]) assert.match(rest, new RegExp(String.raw`\.badge\.${tone}\s*\{`));
});

test("the gallery is only reachable in dev builds", () => {
  const main = readFileSync(new URL("./main.ts", import.meta.url), "utf8");
  assert.match(main, /import\.meta\.env\.DEV && devParams\?\.get\("view"\) === "gallery"[\s\S]{0,120}import\("\.\/dev\/Gallery\.svelte"\)/);
  assert.equal((main.match(/import\("[^"]*Gallery\.svelte"\)/g) ?? []).length, 1);
});

test("the glass fallback query accepts Safari's -webkit- prefixed backdrop-filter too", () => {
  // Safari and WKWebView before 18 support only -webkit-backdrop-filter; without it every glass surface goes opaque.
  assert.match(rest, /@supports not \(\(backdrop-filter: blur\(1px\)\) or \(-webkit-backdrop-filter: blur\(1px\)\)\)/);
});

test("the glass selected segment takes its fill from the theme, not a fixed white", () => {
  // White reads as nothing on a light theme; the fill must follow --fg like the selected session row does.
  const rule = rest.match(/\[data-ui="glass"\] \.seg button\[aria-pressed="true"\]\s*\{([^}]*)\}/)?.[1] ?? "";
  assert.ok(rule, "missing glass selected-segment rule");
  assert.doesNotMatch(rule, /rgb\(255 255 255/);
  assert.match(rule, /background:\s*color-mix\(in srgb, var\(--fg\)/);
});

test("layout helpers use their current names (.hstack, .list-item), not the old ones", () => {
  assert.match(css, /\.hstack\s*\{/);
  assert.match(css, /\.list-item\s*\{/);
  assert.doesNotMatch(css, /\.row-flex\b/);
  assert.doesNotMatch(css, /(^|[\s,>])\.li[\s\[{.,:]/m);
});

test("the UI theme does not change the radius tokens (design tokens are fixed across themes)", () => {
  const glass = readFileSync(new URL("./styles/glass.css", import.meta.url), "utf8");
  assert.doesNotMatch(glass, /--r(-sm|-lg)?\s*:/);
});
