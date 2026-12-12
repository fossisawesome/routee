<!-- A folding panel, in place of <details>. Its heading is a button, so it is reached and worked the same
     way as any other button. The body is only in the page while it is open. -->
<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";

  let { open = $bindable(false), class: cls, hidden = false, ontoggle, summary, children }: {
    open?: boolean;
    class?: string;
    hidden?: boolean;
    /** Fires on the user's own clicks, not when `open` is set from outside. */
    ontoggle?: (open: boolean) => void;
    summary: Snippet;
    children?: Snippet;
  } = $props();

  function toggle() {
    open = !open;
    ontoggle?.(open);
  }
</script>

<div class={[cls, "disclosure", open && "open"]} {hidden}>
  <button type="button" class="disc-head" aria-expanded={open} onclick={toggle}>
    {@render summary()}
    <span class="disc-caret"><Icon name="chevron" size={12} /></span>
  </button>
  {#if open}<div class="disc-body">{@render children?.()}</div>{/if}
</div>
