<!-- The shell's dialogs: the command palette and approval prompts. Drawn outside #app, which is
     inert while they are up (modal.ts). -->
<script lang="ts">
  import Approval from "./components/Approval.svelte";
  import Palette from "./components/Palette.svelte";
  import { shell } from "./shell.svelte";
</script>

{#if shell.palette}<Palette />{/if}
{#if shell.approval}
  {#key shell.approval.request_id}
    <Approval request={shell.approval} more={shell.queue.length - 1} />
  {/key}
{/if}
