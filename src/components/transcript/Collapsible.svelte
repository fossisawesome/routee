<!-- Output text: all of it when short, else two lines and a button for the rest. -->
<script lang="ts">
  let { text, cls = "tool-body mono" }: { text: string; cls?: string } = $props();
  let open = $state(false);

  function toggle(e: MouseEvent) {
    open = !open;
    (e.currentTarget as HTMLElement).parentElement?.parentElement?.animate([{ opacity: 0.4 }, { opacity: 1 }], 150);
  }
  const lines = $derived(text.replace(/\s+$/, "").split("\n"));
</script>

<!-- The box keeps whitespace as written, so nothing may be added between its parts. -->
{#if text.trim()}
  <div class={cls}>{#if lines.length <= 3}{lines.join("\n")}{:else}{open ? lines.join("\n") : lines.slice(0, 2).join("\n")}<div><button class="toggle-out" onclick={toggle}>{open ? "Show less" : `Show ${lines.length - 2} more lines`}</button></div>{/if}</div>
{/if}
