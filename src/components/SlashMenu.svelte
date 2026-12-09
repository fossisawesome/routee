<!-- A menu of slash commands that opens above a prompt box while its text is a "/word". -->
<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import type { SlashItem } from "../composer-types";

  let { input, source }: { input: HTMLTextAreaElement; source: () => Promise<SlashItem[]> } = $props();

  let items = $state.raw<SlashItem[]>([]);
  let sel = $state(0);
  let shown = $state(false);
  let el = $state<HTMLElement>();
  /** Overrides already typed before the word being completed ("/opus /high "). */
  let prefix = "";

  /** The word being typed, or null when the text isn't a run of "/word"s. Earlier words in the run
   * (overrides like "/opus ") stay in front of the one being completed. */
  function query(): string | null {
    const m = /^((?:\/\S+\s+)*)\/(\S*)$/.exec(box.value);
    return m ? m[2].toLowerCase() : null;
  }

  async function update() {
    const q = query();
    if (q === null) return close();
    const all = await source();
    if (query() !== q) return; // typed on while the list loaded
    prefix = /^((?:\/\S+\s+)*)/.exec(box.value)?.[1] ?? "";
    const name = (c: SlashItem) => c.name.toLowerCase();
    const starts = all.filter((c) => name(c).startsWith(q));
    const inside = all.filter((c) => !name(c).startsWith(q) && name(c).includes(q));
    items = [...starts, ...inside].slice(0, 14);
    sel = 0;
    shown = items.length > 0;
  }

  export function close() {
    shown = false;
  }

  function pick(i: number) {
    const c = items[i];
    if (!c) return;
    box.value = `${prefix}/${c.name} `;
    // Told as typing is, so the box resizes and the draft is saved.
    box.dispatchEvent(new Event("input"));
    close();
    box.focus();
  }

  /** True when the key was the menu's. Enter on a command that's already typed out in full falls
   * through, so it runs. */
  export function key(e: KeyboardEvent): boolean {
    if (!shown) return false;
    const n = items.length;
    if (e.key === "ArrowDown") sel = (sel + 1) % n;
    else if (e.key === "ArrowUp") sel = (sel - 1 + n) % n;
    else if (e.key === "Escape") close();
    else if (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey)) {
      const it = items[sel];
      if (e.key === "Enter" && !it?.override && box.value.trim().toLowerCase() === `${prefix}/${it?.name.toLowerCase()}`.trim()) {
        close();
        return false;
      }
      pick(sel);
    } else return false;
    e.preventDefault();
    e.stopPropagation();
    return true;
  }

  const box = untrack(() => input);
  box.addEventListener("input", update);
  // A click on an item lands before the blur closes the menu (items use mousedown).
  box.addEventListener("blur", close);
  onDestroy(() => {
    box.removeEventListener("input", update);
    box.removeEventListener("blur", close);
  });

  $effect(() => {
    sel;
    items;
    if (shown) el?.querySelector<HTMLElement>('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  });
</script>

<div bind:this={el} class="slash-menu popover" role="listbox" aria-label="Commands" hidden={!shown}>
  {#each items as c, i}
    <button type="button" class="slash-item" role="option" tabindex="-1" aria-selected={i === sel} onmousedown={(e) => { e.preventDefault(); pick(i); }}>
      <span class="slash-name mono">/{c.name}</span><span class="dim ellipsis">{c.hint}</span>
    </button>
  {/each}
</div>
