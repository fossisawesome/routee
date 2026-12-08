<!-- The prompts waiting behind a running turn, each with a way to take it off. -->
<script lang="ts">
  import { flushSync } from "svelte";
  import Icon from "./Icon.svelte";

  let { remove }: { remove: (index: number) => void } = $props();
  let items = $state.raw<string[]>([]);

  export function render(next: string[]) {
    items = next;
    // The transcript above is measured right after, to stay at its end.
    flushSync();
  }
</script>

<div class="queue-bar" aria-live="polite">
  {#each items as t, i}
    <div class="queue-item">
      <span class="dim t-small">Queued {i + 1}</span>
      <span class="queue-text ellipsis" title={t} dir="auto">{t.split("\n")[0]}</span>
      <button class="chip-x" type="button" title="Take this prompt off the queue" aria-label="Remove from queue" onclick={() => remove(i)}><Icon name="close" size={14} /></button>
    </div>
  {/each}
</div>
