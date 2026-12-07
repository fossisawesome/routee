<!-- A section with an optional small uppercase label above a rounded surface. -->
<script lang="ts">
  import type { Snippet } from "svelte";

  let { title = null, children }: { title?: string | null; children: Snippet } = $props();
</script>

<section class="card">
  {#if title}<h3 class="label">{title}</h3>{/if}
  <div class="card-body">{@render children()}</div>
</section>
