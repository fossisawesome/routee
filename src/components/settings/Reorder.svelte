<!-- Small up/down reorder buttons. -->
<script lang="ts">
  import Icon from "../Icon.svelte";

  let { name, up, down }: { name: string; up: () => void; down: () => void } = $props();
</script>

<span class="reorder">
  <button class="btn plain icon" type="button" title="Move {name} up" onclick={up}><Icon name="chevron" size={14} style="transform: rotate(-90deg)" /></button>
  <button class="btn plain icon" type="button" title="Move {name} down" onclick={down}><Icon name="chevron" size={14} style="transform: rotate(90deg)" /></button>
</span>
