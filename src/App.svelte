<!-- The window: the sidebar and the active view (chat, design or settings). Dialogs are in
     Layers.svelte. -->
<script lang="ts">
  import Button from "./components/Button.svelte";
  import { newChat, openChat, setHidden, shell, show, showSettings, toggleSide } from "./shell.svelte";
  import { sidebar } from "./sidebar-state.svelte";
  import Sidebar from "./views/Sidebar.svelte";

  const act = {
    open: openChat,
    newChat,
    design: () => show("design"),
    settings: showSettings,
    hide: () => setHidden(true),
  };
</script>

<Sidebar {act} />
<!-- Esc closes the sheet for the keyboard. -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="side-scrim" onclick={() => (sidebar.open = false)}></div>
<div class="side-strip"><Button kind="plain" icon="sidebar" title="Show sidebar" onclick={toggleSide} /></div>
<main bind:this={shell.main}></main>
