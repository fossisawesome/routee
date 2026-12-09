<!-- Ctrl+F: finds text in the open chat. Matches are painted over the transcript as it is, so
     nothing in it is redrawn. -->
<script lang="ts">
  import { onMount } from "svelte";

  let { root, close }: { root: HTMLElement; close: () => void } = $props();
  let query = $state("");
  let count = $state(0);
  let at = $state(0);
  let ranges: Range[] = [];
  let box: HTMLInputElement;

  const paint = (name: string, list: Range[]) => {
    if (!("highlights" in CSS)) return;
    if (list.length) CSS.highlights.set(name, new Highlight(...list));
    else CSS.highlights.delete(name);
  };

  function find() {
    const needle = query.toLowerCase();
    ranges = [];
    if (needle) {
      const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
      for (let node = walk.nextNode(); node; node = walk.nextNode()) {
        const text = node.nodeValue!.toLowerCase();
        for (let i = text.indexOf(needle); i >= 0; i = text.indexOf(needle, i + needle.length)) {
          const r = document.createRange();
          r.setStart(node, i);
          r.setEnd(node, Math.min(i + needle.length, node.nodeValue!.length));
          ranges.push(r);
        }
      }
    }
    count = ranges.length;
    paint("find", ranges);
    // The newest match first: that is usually the one wanted.
    show(count - 1);
  }

  function show(i: number) {
    at = count ? (i + count) % count : 0;
    const r = ranges[at];
    paint("find-now", r ? [r] : []);
    if (!r) return;
    const el = r.startContainer.parentElement!;
    for (let d = el.closest("details"); d; d = d.parentElement!.closest("details")) d.open = true;
    el.scrollIntoView({ block: "center" });
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === "Enter") {
      e.preventDefault();
      // Enter goes to the match before (older), Shift+Enter to the one after.
      show(at + (e.shiftKey ? 1 : -1));
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close();
    }
  }

  onMount(() => {
    box.focus();
    return () => {
      paint("find", []);
      paint("find-now", []);
    };
  });

  export function focus() {
    box.select();
  }
</script>

<div class="find-bar" role="search">
  <input bind:this={box} bind:value={query} class="field" placeholder="Find in this chat" aria-label="Find in this chat" oninput={find} onkeydown={keydown} />
  <span class="dim t-small find-count" aria-live="polite">{query ? (count ? `${at + 1}/${count}` : "No matches") : ""}</span>
  <button class="btn plain" type="button" onclick={close}>Done</button>
</div>
