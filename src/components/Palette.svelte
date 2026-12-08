<!-- The command palette (Ctrl+K). -->
<script lang="ts">
  import { chatCommands, closePalette, commands, shell, type Command } from "../shell.svelte";

  const actions = commands();
  let chats = $state.raw<Command[]>([]);
  // Chats arrive a moment later.
  chatCommands().then((c) => (chats = c)).catch(() => {});

  let query = $state("");
  let sel = $state(0);
  let list = $state<HTMLElement>();

  const found = $derived.by(() => {
    const q = query.toLowerCase().trim();
    return [...actions, ...chats].filter((c) => !q || c.label.toLowerCase().includes(q) || c.group.toLowerCase().startsWith(q));
  });
  const current = $derived(Math.min(sel, Math.max(0, found.length - 1)));

  $effect(() => {
    current;
    found;
    list?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  });

  function run(c: Command) {
    closePalette();
    c.run();
  }

  function open(d: HTMLDialogElement) {
    const input = d.querySelector("input")!;
    const keydown = (e: KeyboardEvent) => {
      e.stopPropagation();
      if (e.key === "ArrowDown") { sel = Math.min(found.length - 1, current + 1); e.preventDefault(); }
      else if (e.key === "ArrowUp") { sel = Math.max(0, current - 1); e.preventDefault(); }
      else if (e.key === "Enter" && found[current]) run(found[current]);
      else if (e.key === "Escape") { e.preventDefault(); closePalette(); }
    };
    const cancel = (e: Event) => { e.preventDefault(); closePalette(); };
    const click = (e: Event) => { if (e.target === d) closePalette(); };
    input.addEventListener("keydown", keydown);
    d.addEventListener("cancel", cancel);
    d.addEventListener("click", click);
    shell.dialog = d;
    d.showModal();
    input.focus();
    return () => {
      if (shell.dialog === d) shell.dialog = null;
    };
  }
</script>

<dialog class="palette" aria-label="Command palette" {@attach open}>
  <input class="pal-input" placeholder="Search commands and chats" aria-label="Command" bind:value={query} oninput={() => (sel = 0)} />
  <div class="pal-list" role="listbox" bind:this={list}>
    {#each found as c, i}
      {#if c.group !== found[i - 1]?.group}<div class="pal-group">{c.group}</div>{/if}
      <button class="pal-item" role="option" aria-selected={i === current} onclick={() => run(c)}>
        <span class="ellipsis" {...c.group === "Chats" ? { dir: "auto" } : {}}>{c.label}</span><span class="spacer"></span>{#if c.hint}<kbd class="kbd">{c.hint}</kbd>{/if}
      </button>
    {:else}
      <div class="pal-none">No matches</div>
    {/each}
  </div>
</dialog>
