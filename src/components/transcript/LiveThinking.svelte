<!-- Thinking as it streams in: open, but foldable like a finished block. `open` is written once, so
     a token never reopens what the user folded. -->
<script lang="ts">
  import type { LiveThinking } from "../../transcript.svelte";

  let { think }: { think: LiveThinking } = $props();

  // Only the user's own clicks count (the toggle event also fires for the initial open).
  function touch(e: MouseEvent) {
    const details = (e.currentTarget as HTMLElement).parentElement as HTMLDetailsElement;
    setTimeout(() => (think.touched = details.open ? "open" : "closed"));
  }
</script>

<details class="msg-thinking live" open>
  <summary onclick={touch}><span class="dot run"></span><span>Thinking…</span></summary>
  <div class="thinking-body" dir="auto">{think.text}</div>
</details>
