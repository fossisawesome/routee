<!-- Thinking as it streams in: open, but foldable like a finished block. `open` is written once, so
     a token never reopens what the user folded. -->
<script lang="ts">
  import Disclosure from "../Disclosure.svelte";
  import type { LiveThinking } from "../../transcript.svelte";

  let { think }: { think: LiveThinking } = $props();

  // Only the user's own clicks count.
  const touched = (open: boolean) => (think.touched = open ? "open" : "closed");
</script>

<Disclosure class="msg-thinking live" open ontoggle={touched}>
  {#snippet summary()}<span class="dot run"></span><span>Thinking…</span>{/snippet}
  <div class="thinking-body" dir="auto">{think.text}</div>
</Disclosure>
