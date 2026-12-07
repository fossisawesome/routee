<!-- A quiet empty state. -->
<script lang="ts">
  let { title, hint }: { title: string; hint?: string } = $props();
</script>

<div class="empty">
  <div class="empty-title">{title}</div>
  {#if hint}<div>{hint}</div>{/if}
</div>
