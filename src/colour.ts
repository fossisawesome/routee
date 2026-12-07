// Colour maths for the CSS variables derived from a theme. Kept free of DOM imports so
// `node --test` can load it.

function rgb(hex: string): [number, number, number] | null {
  const m = /^#([0-9a-f]{6})$/i.exec(hex.trim());
  if (!m) return null;
  const n = parseInt(m[1], 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

/** WCAG relative luminance, or null for a colour that isn't #rrggbb. */
export function luminance(hex: string): number | null {
  const c = rgb(hex);
  if (!c) return null;
  const [r, g, b] = c.map((v) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** WCAG contrast ratio between two #rrggbb colours (1 when either can't be read). */
export function contrast(a: string, b: string): number {
  const la = luminance(a), lb = luminance(b);
  if (la === null || lb === null) return 1;
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}

/** Variables worked out from a theme's colours:
 * - `--on-accent`: black or white, whichever reads better on the accent.
 * - `--switch-ring`: an outline for off switches on light backgrounds, where the white thumb and
 *   faint track would otherwise vanish into the surface. */
export function derived(t: { bg: string; dim: string; accent: string }): Record<"--on-accent" | "--switch-ring", string> {
  const onAccent = luminance(t.accent) !== null && contrast("#000000", t.accent) > contrast("#ffffff", t.accent) ? "#000000" : "#ffffff";
  const light = (luminance(t.bg) ?? 0) > 0.4;
  return { "--on-accent": onAccent, "--switch-ring": light ? t.dim : "transparent" };
}
