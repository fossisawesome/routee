<!-- A "Reply" button that appears above text selected in the transcript once the selection settles. -->
<script lang="ts">
  let { root, reply }: { root: () => HTMLElement | undefined; reply: (text: string) => void } = $props();
  let pos = $state<{ x: number; y: number } | null>(null);
  let text = "";
  let timer: ReturnType<typeof setTimeout> | undefined;

  function settle() {
    const sel = window.getSelection();
    const range = sel && !sel.isCollapsed && sel.rangeCount ? sel.getRangeAt(0) : null;
    if (!range || !sel!.toString().trim() || !root()?.contains(range.commonAncestorContainer)) {
      pos = null;
      return;
    }
    const r = range.getBoundingClientRect();
    text = sel!.toString();
    pos = { x: Math.max(40, Math.min(window.innerWidth - 40, r.left + r.width / 2)), y: Math.max(8, r.top - 38) };
  }

  function changed() {
    pos = null;
    clearTimeout(timer);
    timer = setTimeout(settle, 250);
  }

  $effect(() => {
    document.addEventListener("selectionchange", changed);
    return () => {
      document.removeEventListener("selectionchange", changed);
      clearTimeout(timer);
    };
  });

  function go() {
    const t = text;
    pos = null;
    window.getSelection()?.removeAllRanges();
    reply(t);
  }
</script>

{#if pos}
  <div class="ctx reply-pop" style="left: {pos.x}px; top: {pos.y}px;">
    <!-- mousedown would clear the selection before click fires -->
    <button class="reply-btn" onmousedown={(e) => e.preventDefault()} onclick={go}>Reply</button>
  </div>
{/if}

<style>
  /* Looks like the right-click menu (.ctx in floating-layers.css), centred over the selection. */
  .reply-pop { transform: translateX(-50%); min-width: 0; }
  .reply-btn { cursor: pointer; padding: 4px 12px; }
  .reply-btn:hover { background: var(--fill); }
</style>
