<!-- A small status pill. Tone follows the theme's status colours. -->
<script lang="ts">
  import type { Snippet } from "svelte";

  let { tone = "dim", children }: { tone?: "dim" | "ok" | "warn" | "err" | "acc"; children?: Snippet } = $props();
</script>

<span class={["badge", tone !== "dim" && tone]}>{@render children?.()}</span>
