<!-- A thin bar, or a ten-dot matrix with `dots`. Any value above zero shows. -->
<script lang="ts">
  import { meterCells } from "../format";

  let { pct, dots = false, tone, label }: { pct: number; dots?: boolean; tone?: "ok" | "warn" | "err"; label?: string } = $props();
  const now = $derived(Math.round(Math.max(0, Math.min(100, pct))));
</script>

{#if dots}
  <span class="dots {tone ?? ''}" role="meter" aria-valuemin="0" aria-valuemax="100" aria-valuenow={now} aria-label={label}>
    {#each { length: 10 } as _, i}<i class={i < meterCells(pct, 10) ? "on" : ""}></i>{/each}
  </span>
{:else}
  <span class="meter {tone ?? ''}" role="meter" aria-valuemin="0" aria-valuemax="100" aria-valuenow={now} aria-label={label}>
    <i style:width="{pct > 0 ? Math.max(4, Math.min(100, pct)) : 0}%"></i>
  </span>
{/if}
