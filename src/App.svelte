<!-- Under the title bar: the sidebar and the active view (chat, design or settings). Dialogs are in
     Layers.svelte. -->
<script lang="ts">
  import { newChat, openChat, shell, show, showSettings } from "./shell.svelte";
  import { sidebar } from "./sidebar-state.svelte";
  import Sidebar from "./views/Sidebar.svelte";

  const act = {
    open: openChat,
    newChat,
    design: () => show("design"),
    settings: showSettings,
  };
</script>

<Sidebar {act} />
<!-- Esc closes the sheet for the keyboard. -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="side-scrim" onclick={() => (sidebar.open = false)}></div>
<main bind:this={shell.main}></main>
