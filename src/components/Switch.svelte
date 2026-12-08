<!-- A pill switch. It flips at once, and follows `on` whenever that changes. -->
<script lang="ts">
  let { on, onchange, label, el = $bindable() }: { on: boolean; onchange: (v: boolean) => void; label: string; el?: HTMLButtonElement } = $props();
  let checked = $derived(on);

  function flip() {
    checked = !checked;
    onchange(checked);
  }
</script>

<button bind:this={el} class="switch" type="button" role="switch" aria-checked={checked} aria-label={label} onclick={flip}></button>
