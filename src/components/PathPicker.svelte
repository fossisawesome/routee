<!-- routee's own file and folder chooser, in place of the system's open dialog (see pick.ts). It lists
     folders through the backend (browse.rs), so it looks the same on every OS and theme. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { api, type DirListing } from "../api";
  import { openModal } from "../modal";
  import { baseName, crumbs, toggled, visible } from "../pathpick";
  import Button from "./Button.svelte";
  import Icon from "./Icon.svelte";
  import Switch from "./Switch.svelte";

  let { mode, title, start, answer }: {
    mode: "folder" | "files";
    title: string;
    start?: string;
    answer: (paths: string[] | null) => void;
  } = $props();

  let dialog: HTMLDialogElement;
  let search = $state<HTMLInputElement>();
  let listing = $state.raw<DirListing | null>(null);
  let picked = $state.raw<string[]>([]);
  let query = $state("");
  let showHidden = $state(false);
  let error = $state("");
  let loading = $state(true);
  let close = () => {};
  let settled = false;
  /** Only the latest folder asked for may show: a slow one must not land over a newer one. */
  let asked = 0;

  const shown = $derived(listing ? visible(listing.entries, { mode, showHidden, query }) : []);
  const here = $derived(listing?.path ?? "");

  const finish = (paths: string[] | null) => {
    if (settled) return;
    settled = true;
    close();
    answer(paths);
  };

  async function go(path?: string): Promise<boolean> {
    const mine = ++asked;
    loading = true;
    try {
      const next = await api.listDir(path);
      if (mine !== asked) return false;
      listing = next;
      query = "";
      error = "";
      return true;
    } catch (e) {
      if (mine === asked) error = String(e);
      return false;
    } finally {
      if (mine === asked) loading = false;
    }
  }

  function open(e: { path: string; dir: boolean }) {
    if (e.dir) go(e.path);
    else if (mode === "files") picked = toggled(picked, e.path);
  }

  const looksLikePath = (s: string) => /^([A-Za-z]:[\\/]|\/|\\\\)/.test(s.trim());

  function keydown(e: KeyboardEvent) {
    if (e.key !== "Enter") return;
    e.preventDefault();
    if (looksLikePath(query)) go(query.trim());
    else if (shown.length === 1) open(shown[0]);
  }

  onMount(() => {
    close = openModal(dialog, { escape: () => finish(null), backdrop: () => finish(null) });
    // The folder asked for, else home: a folder that has gone since must not leave an empty box.
    (start ? go(start).then((ok) => ok || go()) : go()).then(() => search?.focus());
    return () => close();
  });
</script>

<dialog bind:this={dialog} class="path-dialog" aria-label={title}>
  <h2 class="t-head">{title}</h2>
  <div class="path-body">
    <nav class="path-roots" aria-label="Places">
      {#each listing?.roots ?? [] as r (r.path)}
        <button type="button" class={["path-root", r.path === here && "on"]} onclick={() => go(r.path)}>{r.name}</button>
      {/each}
    </nav>
    <div class="path-main">
      <div class="path-bar">
        <button type="button" class="btn plain icon" title="Up one folder" aria-label="Up one folder" disabled={!listing?.parent} onclick={() => listing?.parent && go(listing.parent)}>
          <Icon name="chevron" style="transform: rotate(-90deg)" />
        </button>
        <div class="path-crumbs" aria-label="Location">
          {#each crumbs(here) as c, i (c.path)}
            {#if i > 0}<span class="dim" aria-hidden="true">›</span>{/if}
            <button type="button" class="path-crumb" onclick={() => go(c.path)}>{c.name}</button>
          {/each}
        </div>
        <label class="path-hidden"><span class="dim t-small">Hidden</span><Switch on={showHidden} onchange={(v) => (showHidden = v)} label="Show hidden items" /></label>
      </div>
      <input bind:this={search} bind:value={query} class="field" type="search" placeholder="Search this folder, or paste a path and press Enter" aria-label="Search this folder" onkeydown={keydown} />
      {#if error}<div class="path-error err t-small" role="alert">{error}</div>{/if}
      <div class="path-list" role="listbox" aria-label={mode === "folder" ? "Folders" : "Files"} aria-multiselectable={mode === "files"} aria-busy={loading}>
        {#each shown as e (e.path)}
          {@const on = picked.includes(e.path)}
          <button type="button" role="option" class={["path-row", on && "on"]} aria-selected={on} onclick={() => open(e)}>
            <Icon name={e.dir ? "folder" : "attach"} size={14} /><span class="ellipsis" dir="auto">{e.name}</span>
            {#if on}<span class="tick">✓</span>{:else if e.dir}<span class="dim path-go"><Icon name="chevron" size={12} /></span>{/if}
          </button>
        {:else}
          {#if !loading}<div class="dim path-empty">{query.trim() ? "Nothing matches" : mode === "folder" ? "No folders here" : "Nothing here"}</div>{/if}
        {/each}
        {#if listing?.truncated}<div class="dim t-small path-empty">Only the first part of this folder is listed. Search to narrow it down.</div>{/if}
      </div>
    </div>
  </div>
  <div class="hstack path-actions">
    <span class="dim t-small ellipsis path-note" dir="auto">
      {#if mode === "files"}{picked.length ? `${picked.length} selected · ${picked.map(baseName).join(", ")}` : "Click files to select them"}{:else}{here}{/if}
    </span>
    <span class="spacer"></span>
    <Button onclick={() => finish(null)}>Cancel</Button>
    {#if mode === "folder"}
      <Button kind="primary" disabled={!here} onclick={() => finish([here])}>Choose this folder</Button>
    {:else}
      <Button kind="primary" disabled={!picked.length} onclick={() => finish(picked)}>{picked.length > 1 ? `Attach ${picked.length} files` : "Attach"}</Button>
    {/if}
  </div>
</dialog>
