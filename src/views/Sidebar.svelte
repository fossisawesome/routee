<!-- The one sidebar: new chat, search, chats grouped by project folder, Design and Settings, and
     whatever needs the user. -->
<script lang="ts">
  import { SvelteSet } from "svelte/reactivity";
  import { api } from "../api";
  import { chatStatus } from "../chat-status";
  import Dot from "../components/Dot.svelte";
  import Icon from "../components/Icon.svelte";
  import Meter from "../components/Meter.svelte";
  import { ago } from "../format";
  import { ARCHIVED, PINNED, sections, statusNotices, urgent, visibleChats, type SettingsPage } from "../projects";
  import { sidebar } from "../sidebar-state.svelte";
  import { store } from "../state.svelte";

  let { act }: {
    act: {
      open(id: string): void;
      newChat(cwd?: string): void;
      design(): void;
      settings(page?: SettingsPage): void;
    };
  } = $props();

  const COLLAPSED_KEY = "routee.collapsed";

  function savedCollapsed(): string[] {
    try {
      return JSON.parse(localStorage.getItem(COLLAPSED_KEY) ?? "[]");
    } catch {
      return [];
    }
  }

  const collapsed = new SvelteSet<string>(savedCollapsed());
  /** Projects showing all their chats, not just the first few. */
  const all = new SvelteSet<string>();
  let query = $state("");
  /** Chats whose messages match the search, not only their name. */
  let found = $state.raw(new Set<string>());
  let asked = 0;
  $effect(() => {
    const q = query.trim();
    const n = ++asked;
    found = new Set();
    // Reading every chat isn't free: not for one or two letters, and not on every key.
    if (q.length < 3) return;
    const wait = setTimeout(() => {
      api.searchChats(q).then((ids) => n === asked && (found = new Set(ids)), () => {});
    }, 250);
    return () => clearTimeout(wait);
  });

  function toggle(key: string) {
    if (!collapsed.delete(key)) collapsed.add(key);
    localStorage.setItem(COLLAPSED_KEY, JSON.stringify([...collapsed]));
  }

  const projects = $derived.by(() => {
    sidebar.tick;
    const q = query.toLowerCase().trim();
    const current = sidebar.current;
    return sections(sidebar.chats).flatMap((p) => {
      const chats = q ? p.chats.filter((c) => c.title.toLowerCase().includes(q) || c.cwd.toLowerCase().includes(q) || found.has(c.id)) : p.chats;
      if (!chats.length) return [];
      // "Archived" starts closed; what is remembered for it is that it was opened.
      const closed = !q && collapsed.has(p.key) !== (p.key === ARCHIVED);
      const status = closed ? urgent(chats) : "";
      const worst = status ? chats.find((c) => c.status === status) : undefined;
      // A closed project still shows the chat that's open.
      const shown = closed ? chats.filter((c) => c.id === current) : visibleChats({ ...p, chats }, current, !!q || p.key === PINNED || all.has(p.key));
      const hidden = chats.length - shown.length;
      return [{
        key: p.key,
        cwd: p.cwd,
        name: p.name,
        closed,
        worst: worst && chatStatus(worst, false),
        chats: shown.map((c) => ({
          id: c.id,
          title: c.title,
          cwd: c.cwd,
          current: c.id === current,
          status: chatStatus(c, c.id === current),
          when: ago(c.updated).replace(" ago", ""),
        })),
        more: !closed && !q && (hidden > 0 || all.has(p.key)) ? (hidden > 0 ? `Show ${hidden} more` : "Show less") : null,
      }];
    });
  });

  const notices = $derived.by(() => {
    sidebar.tick;
    return statusNotices(store.config, store.tools, store.accounts);
  });

  // Chat events redraw the list often: a keyboard user keeps their place.
  let list = $state<HTMLElement>();
  let focused: string | undefined;
  $effect.pre(() => {
    projects;
    focused = (document.activeElement as HTMLElement | null)?.dataset.k;
  });
  $effect(() => {
    projects;
    if (!focused || !list) return;
    const el = Array.from(list.querySelectorAll<HTMLElement>("[data-k]")).find((el) => el.dataset.k === focused);
    if (el !== document.activeElement) el?.focus();
  });

  let search = $state<HTMLInputElement>();
  $effect(() => {
    if (sidebar.open) search?.focus();
  });

  function escape(node: HTMLElement) {
    const down = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || !sidebar.open) return;
      e.stopPropagation();
      sidebar.open = false;
    };
    node.addEventListener("keydown", down);
    return () => node.removeEventListener("keydown", down);
  }
</script>

<aside class={["side", sidebar.open && "open"]} aria-label="Chats" data-view={sidebar.view} {@attach escape}>
  <button class="side-row" onclick={() => act.newChat()}><Icon name="plus" /><span class="ellipsis">New chat</span><kbd class="kbd">Ctrl N</kbd></button>
  <input bind:this={search} bind:value={query} class="field side-search" type="search" placeholder="Search" aria-label="Search chats" />
  <div class="side-list" bind:this={list}>
    {#each projects as p (p.key)}
      <div class="proj">
        <div class="proj-head">
          <button class="proj-toggle" data-k="p:{p.key}" aria-expanded={!p.closed} title={p.cwd || p.name} onclick={() => toggle(p.key)}>
            <Icon name="chevron" size={12} /><span class="ellipsis" dir="auto">{p.name}</span>{#if p.worst}<Dot {...p.worst} />{/if}
          </button>
          {#if p.cwd}
            <button class="proj-add" data-k="a:{p.key}" title="New chat in {p.name}" aria-label="New chat in {p.name}" onclick={() => act.newChat(p.cwd)}><Icon name="plus" size={14} /></button>
          {/if}
        </div>
        {#each p.chats as c (c.id)}
          <!-- The full title and the folder on hover: the row itself ellipsises. -->
          <button class="sess-item" data-k="c:{c.id}" aria-current={c.current ? "true" : "false"} title={`${c.title}\n${c.cwd || "No folder yet"}`} onclick={() => act.open(c.id)}>
            <Dot {...c.status} /><span class="t" dir="auto">{c.title || "Untitled"}</span><span class="when">{c.when}</span>
          </button>
        {/each}
        {#if p.more}
          <button class="sess-more" data-k="m:{p.key}" onclick={() => { if (!all.delete(p.key)) all.add(p.key); }}>{p.more}</button>
        {/if}
      </div>
    {:else}
      <div class="dim t-small side-none">{query.trim() ? "No matches" : "No chats yet"}</div>
    {/each}
  </div>
  <button class="side-row" aria-current={sidebar.view === "design" ? "page" : "false"} onclick={() => act.design()}><Icon name="design" /><span class="ellipsis">Design</span></button>
  <div class="side-notices">
    {#each notices as n}
      <button class="side-notice {n.tone}" title={n.text} onclick={() => act.settings(n.page)}>
        <span class="row-flex"><Dot state={n.tone === "err" ? "err" : "wait"} /><span class="ellipsis">{n.text}</span></span>
        {#if n.pct !== undefined}<Meter pct={n.pct} dots tone={n.tone} label="Usage" />{/if}
      </button>
    {/each}
  </div>
  <button class="side-row" aria-current={sidebar.view === "settings" ? "page" : "false"} onclick={() => act.settings()}><Icon name="settings" /><span class="ellipsis">Settings</span><kbd class="kbd">Ctrl ,</kbd></button>
</aside>
