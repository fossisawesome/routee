<!-- A switch with its label and an optional hint, as one clickable line. `on` is where it starts. -->
<script lang="ts">
  import { untrack } from "svelte";

  let { label, on, onchange, hint }: { label: string; on: boolean; onchange: (v: boolean) => void; hint?: string } = $props();
  let checked = $state(untrack(() => on));
  let button = $state<HTMLButtonElement>();

  function line(e: MouseEvent) {
    if (e.target === button) return;
    e.preventDefault();
    button?.click();
  }

  function flip() {
    checked = !checked;
    onchange(checked);
  }
</script>

<!-- The switch itself takes the keyboard; the line is only a bigger target for the pointer. -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<label class="switch-row" onclick={line}>
  <span class="switch-text">
    <span>{label}</span>
    {#if hint}<div class="dim t-small">{hint}</div>{/if}
  </span>
  <button bind:this={button} class="switch" type="button" role="switch" aria-checked={checked} aria-label={label} onclick={flip}></button>
</label>
