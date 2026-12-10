// The app's icon follows the theme: the "r" mark on a tile, in the palette's colours. Kept free
// of DOM imports at the top so `node --test` can load it.

export interface IconColours { tile: string; mark: string; dot: string }

/** The five palettes' icons. A light twin ("wisteria-light") shares its dark one's icon. */
const PALETTE_ICONS: Record<string, IconColours> = {
  wisteria: { tile: "#0f3b2e", mark: "#f1f4ea", dot: "#c9a7f0" },
  "caput-mortuum": { tile: "#431c22", mark: "#f7ece6", dot: "#86e3d3" },
  "baker-miller": { tile: "#ff91af", mark: "#4a0d1e", dot: "#fff6f4" },
  eigengrau: { tile: "#16161d", mark: "#f4f0ec", dot: "#f2a20c" },
  yinmn: { tile: "#2e4fa0", mark: "#ffffff", dot: "#f6ee8e" },
};

/** Colours for a theme's icon. Built-in palettes use their own; any other theme gets its
 * background as the tile, its text colour as the mark and its accent as the dot. */
export function iconColours(t: { name: string; builtin?: boolean; bg: string; fg: string; accent: string }): IconColours {
  const own = t.builtin ? PALETTE_ICONS[t.name.replace(/-light$/, "")] : undefined;
  return own ?? { tile: t.bg, mark: t.fg, dot: t.accent };
}

/** The "r" on a 256 grid, and the dot beside it. */
const R_PATH = "M31 35H79V72.31A136 136 0 0 1 151 40.94V89.47A88 88 0 0 0 79 176V222H31Z";

/** Draws the icon filling a `size`-pixel square. */
export function drawIcon(ctx: CanvasRenderingContext2D, size: number, c: IconColours) {
  const u = size / 256;
  ctx.clearRect(0, 0, size, size);
  ctx.fillStyle = c.tile;
  ctx.beginPath();
  ctx.roundRect(0, 0, size, size, 56 * u);
  ctx.fill();
  ctx.save();
  ctx.translate(30.7 * u, 30.4 * u);
  ctx.scale(0.76 * u, 0.76 * u);
  ctx.fillStyle = c.mark;
  ctx.fill(new Path2D(R_PATH));
  ctx.fillStyle = c.dot;
  ctx.beginPath();
  ctx.arc(195, 65, 30, 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();
}

let shown = "";

/** Puts the theme's icon on this window (taskbar and title bar). A no-op outside the app. */
export async function setWindowIcon(t: Parameters<typeof iconColours>[0]) {
  if (typeof window === "undefined" || !("__TAURI_INTERNALS__" in window)) return;
  const c = iconColours(t);
  const key = `${c.tile}${c.mark}${c.dot}`;
  if (key === shown) return;
  shown = key;
  try {
    const cv = document.createElement("canvas");
    cv.width = cv.height = 256;
    const ctx = cv.getContext("2d");
    if (!ctx) return;
    drawIcon(ctx, 256, c);
    const { Image } = await import("@tauri-apps/api/image");
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    const img = await Image.new(new Uint8Array(ctx.getImageData(0, 0, 256, 256).data.buffer), 256, 256);
    await getCurrentWindow().setIcon(img);
    await img.close();
  } catch {
    shown = ""; // try again on the next theme change
  }
}
