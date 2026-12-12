// Boots routee: loads the saved state, puts the window together and listens to the backend.
import { flushSync, mount } from "svelte";
import App from "./App.svelte";
import { api, onEvent as subscribe } from "./api";
import ContextMenu from "./components/ContextMenu.svelte";
import TitleBar from "./components/TitleBar.svelte";
import Tooltip from "./components/Tooltip.svelte";
import Toasts from "./components/Toasts.svelte";
import Layers from "./Layers.svelte";
import { layer } from "./modal";
import { installNative } from "./native";
import type { SettingsPage } from "./projects";
import { activeView, initShell, onEvent, renderChrome, restoreSide, show, showSettings } from "./shell.svelte";
import { sidebar } from "./sidebar-state.svelte";
import { store } from "./state.svelte";
import { questions } from "./questions.svelte";
import { applyTheme } from "./theme";
import { toast } from "./toasts.svelte";
import { DesignView } from "./views/design";
import { SessionView } from "./chat.svelte";

const app = document.getElementById("app")!;
installNative(import.meta.env.DEV);
// Apart from the app: a failure while starting still has somewhere to say so, and a window that
// can be moved and closed.
const bar = mount(TitleBar, { target: document.body }) as unknown as { watch(): Promise<void> };
mount(ContextMenu, { target: document.body });
mount(Toasts, { target: document.body });
mount(Tooltip, { target: document.body });

const session = new SessionView(
  (to) => (to === "design" ? show("design") : showSettings(to)),
  (list, current) => sidebar.render(list, current),
);
const design = new DesignView(session, () => show("chat"));
initShell({ session, design });

async function boot() {
  // `npm run dev` in a plain browser: fixture data and a worst-case switch (src/dev/mock.ts).
  // Never in a production build, never in the app window.
  if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window)) (await import("./dev/mock")).install();
  bar.watch().catch((e) => console.warn("routee: window state:", e));
  try {
    await store.init();
  } catch (e) {
    app.textContent = `routee failed to start: ${e}`;
    app.style.userSelect = "text";
    return;
  }
  // Dev only: ?view=chat|design|settings&page=<settings page>&theme=<name>, for screenshots.
  const devParams = import.meta.env.DEV ? new URLSearchParams(location.search) : null;
  const devTheme = devParams?.get("theme");
  applyTheme(store.themes.find((t) => t.name === (devTheme || store.config.theme)) ?? store.themes[0]);
  // Dev only: ?view=gallery shows every shared component (src/dev/Gallery.svelte).
  if (import.meta.env.DEV && devParams?.get("view") === "gallery") {
    mount((await import("./dev/Gallery.svelte")).default, { target: app });
    return;
  }
  mount(App, { target: app });
  mount(Layers, { target: layer() });
  api.configWarning().then((w) => w && toast(w, "err")).catch(() => {});
  flushSync();
  restoreSide();
  store.on(renderChrome);
  await session.refreshSessions().catch(() => {});
  renderChrome();
  const devView = devParams?.get("view");
  show(devView === "design" || devView === "settings" ? devView : "chat", (devParams?.get("page") as SettingsPage | null) ?? undefined);
  await subscribe(onEvent);
  // A question asked before this window opened (or before it reloaded) shows again.
  await questions.load();
  // Prompts handed back from a queue while this window was in the background come back on focus.
  window.addEventListener("focus", () => {
    if (activeView() === "chat") session.takeReturned();
  });
  // Files dropped on the window attach to the next prompt of the view that's showing.
  // (Not in the browser dev mock, which has no real window.)
  if ((window as any).__TAURI_INTERNALS__?.metadata?.currentWindow) {
    const { getCurrentWebview } = await import("@tauri-apps/api/webview");
    await getCurrentWebview().onDragDropEvent((ev) => {
      if (ev.payload.type !== "drop" || !ev.payload.paths.length) return;
      if (activeView() === "chat") session.attach(ev.payload.paths);
    }).catch((e) => console.warn("routee: no drag and drop:", e));
  }
}

boot().catch((e) => toast(String(e), "err"));
