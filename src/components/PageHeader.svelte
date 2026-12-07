<!-- A view's page header: large title, optional trailing controls. -->
<script lang="ts">
  import type { Snippet } from "svelte";

  let { title, children }: { title: string; children?: Snippet } = $props();
</script>

<header class="page-head">
  <h1 class="t-title">{title}</h1>
  <span class="spacer"></span>
  {@render children?.()}
</header>
