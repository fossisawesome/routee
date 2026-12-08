<!-- The side chat's panel, in the same spot as Changes. -->
<script lang="ts">
  import { writeText } from "@tauri-apps/plugin-clipboard-manager";
  import { tick, untrack } from "svelte";
  import { renderMarkdown } from "../markdown";
  import type { SideChat } from "../side-chat.svelte";
  import { toast } from "../toasts.svelte";
  import Button from "./Button.svelte";
  import Dot from "./Dot.svelte";
  import Tool from "./transcript/Tool.svelte";

  let { side: given, parent, cwd, close }: { side: SideChat; parent: string | null; cwd: string; close: () => void } = $props();
  const side = untrack(() => given);
  const log = side.log;
  let box: HTMLTextAreaElement;
  let scroller: HTMLElement;

  $effect(() => {
    const id = parent;
    untrack(() => side.follow(id));
  });
  $effect(() => {
    side.grown;
    tick().then(() => {
      if (scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight < 200) scroller.scrollTop = scroller.scrollHeight;
    });
  });
  $effect(() => box.focus());

  function keydown(e: KeyboardEvent) {
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      side.ask(parent, side.draft);
    } else if (e.key === "Escape") {
      // Here Esc is about the side chat: it must not stop the main turn.
      e.preventDefault();
      e.stopPropagation();
      if (side.busy) side.stop();
      else close();
    }
  }

  const copy = (text: string) => writeText(text).then(() => toast("Copied", "ok"), (e) => toast(String(e), "err"));
</script>

<aside class="changes sidechat" aria-label="Side chat">
  <header class="changes-head">
    <span class="bold">Side chat</span>
    <span class="dim t-small ellipsis">read-only, not saved</span>
    <span class="spacer"></span>
    <Button kind="plain" title="Start over" onclick={() => side.clear()}>Clear</Button>
    <Button kind="plain" icon="close" title="Close side chat" onclick={close} />
  </header>
  <div bind:this={scroller} class="changes-list thread side-thread" aria-live="polite">
    {#each log.items as item (item.id)}
      {#if item.kind === "entry" && item.entry.kind === "user"}
        <div class="msg-user"><div class="bubble" dir="auto">{item.entry.text}</div></div>
      {:else if item.kind === "entry" && item.entry.kind === "assistant"}
        {@const text = item.entry.text}
        <div class="msg-ai md" dir="auto">{@html renderMarkdown(text)}</div>
        <div><Button kind="plain" title="Copy this answer" onclick={() => copy(text)}>Copy</Button></div>
      {:else if item.kind === "entry" && item.entry.kind === "notice" && (item.entry.level === "err" || item.entry.level === "warn")}
        <div class="notice {item.entry.level}" dir="auto">{item.entry.text}</div>
      {:else if item.kind === "reply"}
        <div class="msg-ai live md" dir="auto">{@html renderMarkdown(item.text)}</div>
      {:else if item.kind === "tool"}
        <Tool call={item} />
      {/if}
    {:else}
      <div class="changes-why dim">Ask about this chat, or anything else. It can read the project's files, changes nothing, and stays out of the main chat.</div>
    {/each}
    {#if side.busy}<div class="busy"><Dot state="run" />Working<kbd class="kbd">Esc</kbd></div>{/if}
  </div>
  <div class="side-ask">
    {#if !cwd}<div class="dim t-small">Choose a folder for this chat first.</div>{/if}
    <textarea bind:this={box} bind:value={side.draft} class="field" rows="2" placeholder="By the way…" aria-label="Side question" disabled={!parent} onkeydown={keydown}></textarea>
  </div>
</aside>
