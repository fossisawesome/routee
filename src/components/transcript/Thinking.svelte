<!-- A finished thinking block: folded to one line until opened. Hidden with the rest when thinking
     is off. -->
<script lang="ts">
  import Disclosure from "../Disclosure.svelte";

  let { text, open = false }: { text: string; open?: boolean } = $props();
  const lines = $derived(text.trim().split("\n").length);
</script>

<Disclosure class="msg-thinking" {open}>
  {#snippet summary()}<span>Thinking</span><span class="dim">{` · ${lines} line${lines === 1 ? "" : "s"}`}</span>{/snippet}
  <div class="thinking-body" dir="auto">{text.trim()}</div>
</Disclosure>
