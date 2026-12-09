<!-- A dev server running on this machine, beside the chat. The frame keeps its own origin (dev
     servers need it) but can't open windows or move the app, and the CSP keeps it local. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { previewUrl } from "../preview";
  import Button from "./Button.svelte";

  let { cwd, close }: { cwd: string; close: () => void } = $props();
  // Remembered per folder.
  const key = untrack(() => `routee.preview.${cwd}`);
  let typed = $state(localStorage.getItem(key) ?? "");
  let url = $state(untrack(() => previewUrl(typed, location.host) ?? ""));
  let why = $state("");
  let loads = $state(0);

  function go(e: SubmitEvent) {
    e.preventDefault();
    const to = previewUrl(typed, location.host);
    why = to ? "" : "Only a server on this computer: a port, or localhost:port.";
    url = to ?? "";
    if (!to) return;
    localStorage.setItem(key, typed.trim());
    loads++;
  }

  function keydown(e: KeyboardEvent) {
    if (e.key !== "Escape") return;
    // Here Esc is about the panel: it must not stop the turn.
    e.preventDefault();
    e.stopPropagation();
    close();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<aside class="changes artifact" aria-label="Preview" onkeydown={keydown}>
  <header class="changes-head">
    <span class="bold">Preview</span>
    <span class="spacer"></span>
    <Button kind="plain" title="Close preview" icon="close" onclick={close} />
  </header>
  <form class="artifact-bar" onsubmit={go}>
    <input class="field preview-address" bind:value={typed} placeholder="Port, e.g. 5173" aria-label="Server address" />
    <button class="btn plain" type="submit">{url ? "Reload" : "Open"}</button>
  </form>
  <div class="artifact-body">
    {#if url}
      {#key loads}
        <iframe class="artifact-frame" sandbox="allow-scripts allow-same-origin allow-forms" src={url} title="Preview of {url}"></iframe>
      {/key}
    {:else}
      <div class="changes-why dim">{why || "Start your dev server, then enter its port."}</div>
    {/if}
  </div>
</aside>
