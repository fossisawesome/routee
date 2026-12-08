<!-- The window: the sidebar, the active view (chat, design or settings), the command palette and
     approval prompts. -->
<script lang="ts">
  import Approval from "./components/Approval.svelte";
  import Button from "./components/Button.svelte";
  import Palette from "./components/Palette.svelte";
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

{#if shell.palette}<Palette />{/if}
{#if shell.approval}
  {#key shell.approval.request_id}
    <Approval request={shell.approval} more={shell.queue.length - 1} />
  {/key}
{/if}
