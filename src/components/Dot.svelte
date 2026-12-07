<script lang="ts">
  import type { DotState } from "../ui";

  let { state, title }: { state: DotState; title?: string } = $props();
</script>

<span class="dot {state}" {title} role={title ? "img" : undefined} aria-label={title}></span>
