// What a browser does that a desktop app shouldn't: reload, find, print, history and zoom.

interface Key { key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }

const WITH_CTRL = ["r", "f", "g", "p", "s", "u", "j", "+", "=", "-", "_", "0"];

/** A key the webview would act on by itself. A dev build keeps reload. */
export function browserKey(e: Key, dev: boolean): boolean {
  const k = e.key.toLowerCase();
  const mod = e.ctrlKey || e.metaKey;
  if (e.altKey) return !mod && (k === "arrowleft" || k === "arrowright");
  if (dev && (k === "f5" || (mod && k === "r"))) return false;
  return k === "f3" || k === "f5" || k === "f7" || (mod && WITH_CTRL.includes(k));
}

export function installNative(dev: boolean) {
  // On a Mac, Option+arrows move by word.
  const mac = navigator.userAgent.includes("Mac OS");
  window.addEventListener("keydown", (e) => {
    if (!(mac && e.altKey) && browserKey(e, dev)) e.preventDefault();
  }, true);
  // The mouse's back and forward buttons.
  const side = (e: MouseEvent) => {
    if (e.button === 3 || e.button === 4) e.preventDefault();
  };
  window.addEventListener("mousedown", side, true);
  window.addEventListener("mouseup", side, true);
  // Ctrl+wheel and pinching zoom the page. The design canvas zooms itself and still gets the event.
  window.addEventListener("wheel", (e) => {
    if (e.ctrlKey) e.preventDefault();
  }, { passive: false });
}
