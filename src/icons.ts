// Line icons drawn for routee: 24-unit grid, 1.5 stroke, currentColor.

export type IconName =
  | "session" | "accounts" | "router" | "extensions" | "design" | "themes" | "phone"
  | "plus" | "search" | "close" | "chevron" | "folder" | "stop" | "send" | "attach" | "sidebar" | "trash" | "rewind" | "settings" | "minimise" | "maximise" | "restore";

export const PATHS: Record<IconName, string[]> = {
  session: ["M6 4.5h12A2 2 0 0 1 20 6.5v9a2 2 0 0 1-2 2h-7l-4.5 3v-3H6a2 2 0 0 1-2-2v-9a2 2 0 0 1 2-2Z"],
  accounts: ["M12 12a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7Z", "M5 19.5c1.2-3 3.9-4.5 7-4.5s5.8 1.5 7 4.5"],
  router: ["M5 6h3l8 12h3", "M5 18h3l2.5-3.75", "M13.5 9.75 16 6h3", "M17 4l2 2-2 2", "M17 16l2 2-2 2"],
  extensions: ["M9 4h6v4h4v6h-4v6H9v-6H5V8h4Z"],
  design: ["M4 4h7v7H4Z", "M13 4h7v4h-7Z", "M13 10h7v10h-7Z", "M4 13h7v7H4Z"],
  themes: ["M12 20a8 8 0 1 1 0-16c4.4 0 8 3.1 8 7 0 2.2-1.8 3.5-3.6 3.5h-2.1a1.8 1.8 0 0 0-1.3 3.1c.5.5.3 2.4-1 2.4Z", "M8 11h.01", "M11 7.5h.01", "M15.5 8.5h.01"],
  phone: ["M8 3h8a1.5 1.5 0 0 1 1.5 1.5v15A1.5 1.5 0 0 1 16 21H8a1.5 1.5 0 0 1-1.5-1.5v-15A1.5 1.5 0 0 1 8 3Z", "M11 18h2"],
  plus: ["M12 5v14", "M5 12h14"],
  search: ["M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14Z", "M20 20l-4-4"],
  close: ["M6 6l12 12", "M18 6 6 18"],
  minimise: ["M5 12h14"],
  maximise: ["M5 5h14v14H5Z"],
  restore: ["M5 8h11v11H5Z", "M8 8V5h11v11h-3"],
  chevron: ["M9 6l6 6-6 6"],
  folder: ["M3.5 7A1.5 1.5 0 0 1 5 5.5h4l2 2h8A1.5 1.5 0 0 1 20.5 9v8.5A1.5 1.5 0 0 1 19 19H5a1.5 1.5 0 0 1-1.5-1.5Z"],
  stop: ["M7 7h10v10H7Z"],
  send: ["M12 19V5", "M6 11l6-6 6 6"],
  attach: ["M19 11.5 12.5 18a4.2 4.2 0 0 1-6-6l7-7a2.8 2.8 0 0 1 4 4l-7 7a1.4 1.4 0 0 1-2-2l6.5-6.5"],
  rewind: ["M9 14 4 9l5-5", "M4 9h10.5a5.5 5.5 0 0 1 0 11H11"],
  settings: ["M4 7h9", "M17 7h3", "M15 9.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5Z", "M4 17h3", "M11 17h9", "M9 19.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5Z"],
  trash: ["M5 7h14", "M10 7V4.5h4V7", "M7 7l1 12.5h8L17 7"],
  sidebar: ["M4.5 5h15A1.5 1.5 0 0 1 21 6.5v11a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 17.5v-11A1.5 1.5 0 0 1 4.5 5Z", "M9 5v14"],
};

const NS = "http://www.w3.org/2000/svg";

export function icon(name: IconName, size = 16): SVGSVGElement {
  const svg = document.createElementNS(NS, "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("width", String(size));
  svg.setAttribute("height", String(size));
  svg.setAttribute("fill", "none");
  svg.setAttribute("stroke", "currentColor");
  svg.setAttribute("stroke-width", "1.5");
  svg.setAttribute("stroke-linecap", "round");
  svg.setAttribute("stroke-linejoin", "round");
  svg.setAttribute("aria-hidden", "true");
  svg.classList.add("icon");
  for (const d of PATHS[name]) {
    const p = document.createElementNS(NS, "path");
    p.setAttribute("d", d);
    svg.appendChild(p);
  }
  return svg;
}
