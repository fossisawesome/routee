<!-- The folder button under the prompt, and its menu: recent folders, the system dialog, or a new
     empty folder. -->
<script lang="ts">
  import { flushSync } from "svelte";
  import type { FolderSource } from "../composer-types";
  import type { IconName } from "../icons";
  import { folderKey } from "../projects";
  import Icon from "./Icon.svelte";

  let { source }: { source: FolderSource } = $props();

  const SHOWN = 8;
  interface Option { icon: IconName; label: string; title: string; tick: boolean; run: () => void }

  /** The chat's folder, once it has been read. */
  let cwd = $state<string | null>(null);
  let shown = $state(false);
  let query = $state("");
  let sel = $state(0);
  let recent = $state.raw<Option[]>([]);
  let actions = $state.raw<Option[]>([]);
  let list = $state<HTMLElement>();
  let search = $state<HTMLInputElement>();
  let button = $state<HTMLButtonElement>();

  const name = $derived((cwd ?? "").replace(/[\\/]+$/, "").split(/[\\/]/).pop() || cwd);

  export function render() {
    cwd = source.current();
  }

  function build() {
    const q = query.toLowerCase().trim();
    const current = source.current();
    const here = current ? folderKey(current) : "";
    const all = source.recent();
    // The latest few until a search, which looks through them all.
    recent = (q ? all.filter((f) => f.cwd.toLowerCase().includes(q)) : all.slice(0, SHOWN)).map((f) => {
      const tick = folderKey(f.cwd) === here;
      return { icon: "folder", label: f.name, title: f.cwd, tick, run: () => { if (!tick) source.pick(f.cwd); } };
    });
    actions = [
      { icon: "search", label: "Open a folder…", title: "Choose with the system dialog", tick: false, run: () => source.browse() },
      { icon: "plus", label: "Start from scratch", title: "A new empty folder in routee-scratch", tick: false, run: () => source.scratch() },
    ];
  }

  function open() {
    query = "";
    sel = 0;
    build();
    shown = true;
    flushSync();
    search?.focus();
  }

  function close() {
    shown = false;
  }

  function run(i: number) {
    const picked = [...recent, ...actions][i];
    close();
    button?.focus();
    picked?.run();
  }

  // On the whole picker: focus can be back on the button with the menu still open.
  function keys(el: HTMLElement) {
    const keydown = (e: KeyboardEvent) => {
      if (!shown) return;
      const n = recent.length + actions.length;
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        sel = (sel + (e.key === "ArrowDown" ? 1 : n - 1)) % n;
        search?.focus();
      } else if (e.key === "Enter" && e.target === search) {
        run(sel);
      } else if (e.key === "Escape") {
        close();
        button?.focus();
      } else return;
      // Esc here must not reach the shell, where it stops the turn.
      e.preventDefault();
      e.stopPropagation();
    };
    const focusout = (e: FocusEvent) => {
      if (!el.contains(e.relatedTarget as Node | null)) close();
    };
    el.addEventListener("keydown", keydown);
    el.addEventListener("focusout", focusout);
    return () => {
      el.removeEventListener("keydown", keydown);
      el.removeEventListener("focusout", focusout);
    };
  }

  $effect(() => {
    sel;
    recent;
    if (shown) list?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  });
</script>

{#snippet option(o: Option, i: number)}
  <button class="folder-opt" type="button" role="option" title={o.title} aria-selected={i === sel} onclick={() => run(i)}>
    <Icon name={o.icon} size={14} /><span class="ellipsis" dir="auto">{o.label}</span>{#if o.tick}<span class="tick">✓</span>{/if}
  </button>
{/snippet}

<span class="folder-pick" {@attach keys}>
  <!-- tabindex: a click on the menu's own padding must keep focus inside it. -->
  <div class="folder-pop popover" tabindex="-1" hidden={!shown}>
    <input bind:this={search} bind:value={query} class="field" type="search" placeholder="Search folders" aria-label="Search folders" oninput={() => { sel = 0; build(); }} />
    <div bind:this={list} class="folder-list" role="listbox">
      {#if recent.length}<div class="folder-label">Recent</div>{/if}
      {#each recent as o, i}{@render option(o, i)}{/each}
      {#if recent.length}<hr />{/if}
      {#each actions as o, i}{@render option(o, recent.length + i)}{/each}
    </div>
  </div>
  <button bind:this={button} class="folder-chip" type="button" aria-haspopup="listbox" aria-expanded={shown} title={cwd === null ? undefined : cwd || "Choose the folder this chat works in"} onclick={() => (shown ? close() : open())}>
    {#if cwd !== null}<Icon name="folder" size={14} /><span class="ellipsis">{name || "Choose folder"}</span>{/if}
  </button>
</span>
