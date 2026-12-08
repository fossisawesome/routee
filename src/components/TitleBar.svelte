<!-- routee's own title bar. It sits outside #app, so no dialog makes it inert, and it never takes
     focus. Dragging needs the attribute on the very element under the pointer. -->
<script lang="ts">
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { toggleSide } from "../shell.svelte";
  import { sidebar } from "../sidebar-state.svelte";
  import { toast } from "../toasts.svelte";
  import Icon from "./Icon.svelte";

  // macOS keeps its own traffic lights, over the left end of this bar.
  const mac = navigator.userAgent.includes("Mac OS");
  let maximised = $state(false);

  const title = $derived.by(() => {
    sidebar.tick;
    if (sidebar.view === "design") return "Design";
    if (sidebar.view === "settings") return "Settings";
    const chat = sidebar.chats.find((c) => c.id === sidebar.current);
    return chat ? chat.title || "Untitled" : "";
  });

  const act = (what: "minimize" | "toggleMaximize" | "close") => getCurrentWindow()[what]().catch((e) => toast(String(e), "err"));

  /** Keeps the maximise button in step with the window. */
  export async function watch() {
    const w = getCurrentWindow();
    const check = async () => (maximised = await w.isMaximized());
    await w.onResized(check);
    await check();
  }

  // A press on the bar leaves focus where it is: dragging must not save a rename or close a menu.
  function still(node: HTMLElement) {
    const down = (e: Event) => e.preventDefault();
    node.addEventListener("mousedown", down);
    return () => node.removeEventListener("mousedown", down);
  }
</script>

<header class={["titlebar", mac && "mac"]} data-tauri-drag-region {@attach still}>
  <button class="tb-btn" tabindex="-1" title="Toggle sidebar" aria-label="Toggle sidebar" onclick={toggleSide}><Icon name="sidebar" /></button>
  <span class="brand display" data-tauri-drag-region>routee</span>
  <span class="tb-title ellipsis" dir="auto" data-tauri-drag-region>{title}</span>
  {#if !mac}
    <button class="tb-btn tb-win" tabindex="-1" title="Minimise" aria-label="Minimise" onclick={() => act("minimize")}><Icon name="minimise" size={14} /></button>
    <button class="tb-btn tb-win" tabindex="-1" title={maximised ? "Restore" : "Maximise"} aria-label={maximised ? "Restore" : "Maximise"} onclick={() => act("toggleMaximize")}><Icon name={maximised ? "restore" : "maximise"} size={14} /></button>
    <button class="tb-btn tb-win tb-close" tabindex="-1" title="Close" aria-label="Close" onclick={() => act("close")}><Icon name="close" size={14} /></button>
  {/if}
</header>
