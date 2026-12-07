<!-- An inset grouped list: rows on one surface with hairline separators. -->
<script lang="ts">
  import type { Snippet } from "svelte";

  let { children }: { children: Snippet } = $props();
</script>

<div class="group">{@render children()}</div>
