import type { Theme } from "./api";
import { derived } from "./colour";
import { setWindowIcon } from "./appicon";

const KEYS: (keyof Theme)[] = ["bg", "panel", "border", "fg", "dim", "accent", "accent2", "ok", "warn", "err", "surface", "font", "mono", "display"];

/** Writes a theme into the CSS variables every style reads. */
export function applyTheme(t: Theme | undefined) {
  if (!t) return;
  const root = document.documentElement.style;
  for (const k of KEYS) root.setProperty(`--${k}`, String(t[k]));
  for (const [k, v] of Object.entries(derived(t))) root.setProperty(k, v);
  document.documentElement.style.colorScheme = isLight(t.bg) ? "light" : "dark";
  void setWindowIcon(t);
}

function isLight(hex: string) {
  const m = /^#([0-9a-f]{6})$/i.exec(hex.trim());
  if (!m) return false;
  const n = parseInt(m[1], 16);
  const r = (n >> 16) & 255, g = (n >> 8) & 255, b = n & 255;
  return 0.2126 * r + 0.7152 * g + 0.0722 * b > 140;
}
