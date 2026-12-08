<script lang="ts">
  import { PATHS, type IconName } from "../icons";

  let { name, size = 16, style }: { name: IconName; size?: number; style?: string } = $props();
</script>

<svg viewBox="0 0 24 24" width={size} height={size} fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" class="icon" {style}>
  {#each PATHS[name] as d (d)}<path {d} />{/each}
</svg>
