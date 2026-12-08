<!-- What the agent made, offered beside the chat. It never opens by itself. -->
<script lang="ts">
  let { name, kind, open }: { name: string; kind: string; open: () => void } = $props();
</script>

<button type="button" class="artifact-card" title={`Open ${name}`} onclick={open}>
  <span class="bold ellipsis" dir="auto">{name}</span><span class="dim t-small">{kind.toUpperCase()}</span>
</button>
