<!-- A finished thinking block: folded to one line until opened. Hidden with the rest when thinking
     is off. -->
<script lang="ts">
  let { text, open = false }: { text: string; open?: boolean } = $props();
  const lines = $derived(text.trim().split("\n").length);
</script>

<details class="msg-thinking" {open}>
  <summary><span>Thinking</span><span class="dim">{` · ${lines} line${lines === 1 ? "" : "s"}`}</span></summary>
  <div class="thinking-body" dir="auto">{text.trim()}</div>
</details>
