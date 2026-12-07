<!-- A pill switch. `on` is where it starts. -->
<script lang="ts">
  import { untrack } from "svelte";

  let { on, onchange, label, el = $bindable() }: { on: boolean; onchange: (v: boolean) => void; label: string; el?: HTMLButtonElement } = $props();
  let checked = $state(untrack(() => on));

  function flip() {
    checked = !checked;
    onchange(checked);
  }
</script>

<button bind:this={el} class="switch" type="button" role="switch" aria-checked={checked} aria-label={label} onclick={flip}></button>
