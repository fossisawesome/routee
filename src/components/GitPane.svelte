<!-- The changes panel beside a chat: what its folder has that the remote doesn't. It only reads.
     File names and lines are text, never HTML. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { api, type GitView } from "../api";
  import Button from "./Button.svelte";
  import Icon from "./Icon.svelte";

  let { cwd, tick, close }: {
    cwd: string;
    /** Goes up whenever the folder may have changed. */
    tick: number;
    close: () => void;
  } = $props();

  const WHY: Record<string, string> = {
    no_folder: "This chat has no folder yet.",
    untrusted: "This folder isn't trusted, so git isn't run in it.",
    no_git: "git isn't installed, or isn't on your PATH.",
    not_repo: "This folder isn't in a git repository.",
  };
  const NOTE = { binary: "Binary file.", large: "Too large to show in full.", link: "A link or folder: not read.", unread: "Contents couldn't be read. Refresh to try again." };
  const LETTER = { modified: "M", new: "A", deleted: "D", renamed: "R" };

  let view = $state.raw<GitView | null>(null);
  /** Opened files, by folder and path, so they stay open across refreshes. */
  const open = new SvelteSet<string>();
  let asked = 0;
  let shownFor = "";
  let timer = 0;

  async function load() {
    clearTimeout(timer);
    const mine = ++asked;
    const dir = cwd;
    let next: GitView;
    try {
      next = await api.gitChanges(dir);
    } catch (e) {
      next = { state: "error", message: String(e), base: "", files: [], more: 0 };
    }
    // Answers can arrive out of order: only the latest question counts.
    if (mine === asked) view = next;
  }

  $effect(() => {
    const dir = cwd;
    tick;
    untrack(() => {
      clearTimeout(timer);
      // Another folder is read at once; a busy turn's edits are gathered up.
      if (dir !== shownFor) {
        shownFor = dir;
        view = null;
        load();
      } else timer = window.setTimeout(load, 400);
    });
  });
  $effect(() => () => clearTimeout(timer));

  const total = $derived((view?.files ?? []).reduce((t, f) => ({ add: t.add + f.add, del: t.del + f.del }), { add: 0, del: 0 }));
  const count = $derived((view?.files.length ?? 0) + (view?.more ?? 0));

  function toggle(key: string) {
    if (!open.delete(key)) open.add(key);
  }
</script>

<svelte:window onfocus={load} />

<aside class="changes" aria-label="Changes">
  <header class="changes-head">
    <span class="bold">Changes</span>
    {#if view?.state === "ok" && count}
      <span class="dim t-small">{count} file{count === 1 ? "" : "s"}</span>
      <span class="mono t-small"><span class="diff-add">+{total.add}</span> <span class="diff-del">−{total.del}</span></span>
    {/if}
    <span class="spacer"></span>
    <Button kind="plain" title="Refresh" onclick={load}>Refresh</Button>
    <Button kind="plain" icon="close" title="Close changes" onclick={close} />
  </header>
  {#if view?.state === "ok"}<div class="changes-base dim t-small ellipsis" title={view.base}>Compared with {view.base}</div>{/if}
  <div class="changes-list">
    {#if !view}
      <div class="changes-why dim">Reading…</div>
    {:else if view.state !== "ok"}
      <div class="changes-why dim">{WHY[view.state] ?? view.message}</div>
    {:else if !view.files.length}
      <div class="changes-why dim">No changes.</div>
    {:else}
      {#each view.files as f (f.path)}
        {@const key = `${cwd}\n${f.path}`}
        {@const shown = open.has(key)}
        <button class="change-row" aria-expanded={shown} title={f.from ? `${f.from} → ${f.path}` : f.path} onclick={() => toggle(key)}>
          <Icon name="chevron" size={12} />
          <span class="change-kind {f.kind}" title={f.kind}>{LETTER[f.kind]}</span>
          <!-- Right to left, so a long path loses its start and keeps the file's name. -->
          <span class="change-path ellipsis"><bdi>{f.path}</bdi></span>
          <span class="mono t-small">{#if f.add}<span class="diff-add">+{f.add}</span>{/if}{#if f.del}<span class="diff-del"> −{f.del}</span>{/if}</span>
        </button>
        {#if shown}
          <div class="change-diff mono">
            {#each f.hunks as hunk, i}
              {#if i}<hr />{/if}
              {#each hunk as l}<div class={l.add ? "diff-add" : "diff-del"}><span class="change-n">{l.n}</span><span class="change-sign">{l.add ? "+" : "−"}</span><span class="change-text">{l.text}</span></div>{/each}
            {/each}
            {#if f.note}<div class="dim">{NOTE[f.note]}</div>{:else if !f.hunks.length}<div class="dim">{f.from ? "Renamed, contents unchanged." : "No changed lines."}</div>{/if}
          </div>
        {/if}
      {/each}
      {#if view.more}<div class="changes-why dim">{view.more} more files not listed.</div>{/if}
    {/if}
  </div>
</aside>
