<!-- The chat view: header, trust notice, transcript, and the prompt with its tasks. What it shows
     and what its buttons do live in chat.svelte.ts. The chat list is the sidebar's. -->
<script lang="ts">
  import { untrack } from "svelte";
  import type { SessionView } from "../chat.svelte";
  import ArtifactPane from "../components/ArtifactPane.svelte";
  import Attachments from "../components/Attachments.svelte";
  import Button from "../components/Button.svelte";
  import Dot from "../components/Dot.svelte";
  import SidePanel from "../components/SidePanel.svelte";
  import GitPane from "../components/GitPane.svelte";
  import FindBar from "../components/FindBar.svelte";
  import PreviewPane from "../components/PreviewPane.svelte";
  import FolderPicker from "../components/FolderPicker.svelte";
  import ModelPicker from "../components/ModelPicker.svelte";
  import RouteRuleControl from "../components/RouteRuleControl.svelte";
  import UsageRing from "../components/UsageRing.svelte";
  import ReplyPop from "../components/ReplyPop.svelte";
  import QueueBar from "../components/QueueBar.svelte";
  import SlashMenu from "../components/SlashMenu.svelte";
  import Entry from "../components/transcript/Entry.svelte";
  import LiveThinking from "../components/transcript/LiveThinking.svelte";
  import Thinking from "../components/transcript/Thinking.svelte";
  import Disclosure from "../components/Disclosure.svelte";
  import Tool from "../components/transcript/Tool.svelte";
  import { composerAction } from "../composer-action";
  import { renderMarkdown } from "../markdown";
  import { PREVIEW_HINT } from "../route-preview";
  import { MODES, store } from "../state.svelte";

  let { view: given }: { view: SessionView } = $props();
  const view = untrack(() => given);
  const log = view.log;
  const done = $derived(view.tasks.filter((t) => t.status === "completed").length);
  // The view's element makes room for the panel.
  $effect(() => {
    view.el.classList.toggle("with-changes", view.changes || view.side.open || !!view.artifact || view.preview);
  });
</script>

{#if view.changes}<GitPane cwd={view.head.session?.cwd ?? ""} tick={view.changed} close={() => view.toggleChanges()} />{/if}
{#if view.side.open}<SidePanel side={view.side} parent={view.head.session ? (view.current?.id ?? null) : null} cwd={view.head.session?.cwd ?? ""} close={() => { view.openSide(false); view.focus(); }} />{/if}

{#if view.preview && view.head.session}
  {#key view.head.session.cwd}
    <PreviewPane cwd={view.head.session.cwd} close={() => { view.preview = false; view.focus(); }} />
  {/key}
{/if}

{#if view.artifact && view.head.session}
  {#key `${view.artifact.path ?? ""}|${view.artifact.kind}|${view.artifact.name}`}
    <ArtifactPane artifact={view.artifact} session={view.current!.id} tick={view.changed} trusted={!!view.head.trust} pick={(a) => (view.artifact = a)} close={() => { view.artifact = null; view.focus(); }} />
  {/key}
{/if}

<div class="chat-head">
  {#if view.head.session}
    {@const s = view.head.session}
    {#if view.renaming}
      <input bind:this={view.titleBox} class="field title-input" value={view.renaming.title} maxlength="120" aria-label="Chat name" dir="auto" />
    {:else}
      <button class="folder-btn title-btn" title={`${s.title}\nClick to rename`} onclick={() => view.rename()}><span class="ellipsis" dir="auto">{s.title || "Untitled"}</span></button>
    {/if}
    {#if view.head.trust}
      {@const by = view.head.trust.by}
      <button class="trust-pill" title={`Trusted${by && by !== s.cwd ? ` through ${by}` : ""}. Click to revoke.`} onclick={() => view.untrust(s.cwd, by)}><Dot state="ok" />Trusted</button>
    {/if}
  {/if}
  <span class="spacer"></span>
  {#if view.head.busy}
    <span class="busy"><Dot state={view.head.stopping ? "wait" : "run"} />{view.head.stopping ? "Stopping…" : "Working"}{#if !view.head.stopping}<kbd class="kbd">Esc</kbd>{/if}</span>
  {/if}
  {#if view.head.session}<Button kind="plain" title="Ask on the side (/btw)" onclick={() => view.openSide()}>Side chat</Button>{/if}
  {#if view.head.session}<Button kind="plain" title="Preview a dev server (/preview)" onclick={() => view.togglePreview()}>Preview</Button>{/if}
  {#if view.head.session}<Button kind="plain" title={view.changes ? "Hide changes" : "Show changes"} onclick={() => view.toggleChanges()}>Changes</Button>{/if}
  {#if view.head.session}<Button kind="plain" icon="trash" title="Delete chat" onclick={() => view.remove()} />{/if}
</div>

<div class="trust-bar">
  {#if view.untrusted !== null}
    <div class="trust-note">
      <div class="trust-line">
        <Dot state="wait" /><span class="ellipsis">This folder isn't trusted, so turns run read-only.</span>
        <span class="spacer"></span>
        <Button kind="plain" onclick={() => (view.details = !view.details)}>{view.details ? "Hide" : "Details"}</Button>
        <Button kind="primary" onclick={() => view.trust(view.untrusted!)}>Trust…</Button>
      </div>
      <div class="trust-details" hidden={!view.details}>
        <p>
          routee hasn't been told to trust this folder, so every turn runs in plan mode: models can read and plan,
          but nothing edits files or runs commands, and the folder's own hooks, MCP servers, plugins and
          AGENTS.md / CLAUDE.md instructions are not loaded. Codex is skipped here.
        </p>
        <p class="dim">Only trust folders whose contents you trust: a repo can carry settings that run code as soon as an agent starts in it.</p>
      </div>
    </div>
  {/if}
</div>

{#if view.finding && view.head.session}
  {#key view.current?.id}
    <FindBar bind:this={view.findBar} root={view.thread} close={() => { view.finding = false; view.focus(); }} />
  {/key}
{/if}

<ReplyPop root={() => view.thread} reply={(t) => view.quote(t)} />

<div bind:this={view.scroller} class="transcript">
  <!-- The observer holds this very element: it must never be recreated. -->
  <div bind:this={view.sentinel} class="sentinel"></div>
  <div bind:this={view.thread} class="thread" aria-live="polite">
    {#if log.empty}
      <div class="empty session-empty">
        <div class="brand display">routee</div>
        <div class="empty-title">Start a chat</div>
        <div>Then choose the folder it works in. If you don't choose one, it starts from a scratch folder.</div>
        <div style="margin-top: var(--s-3);"><Button kind="primary" onclick={() => view.newSession()}>New chat<kbd class="kbd">Ctrl N</kbd></Button></div>
        {#if store.tools && !store.tools.claude_path}<div class="notice err" style="margin-top: var(--s-4);">Claude Code CLI not found. Install it, or set its path in Settings, under Tools.</div>{/if}
      </div>
    {/if}
    {#each log.items as item (item.id)}
      {#if item.kind === "entry"}
        <Entry {item} {view} />
      {:else if item.kind === "tool"}
        <Tool call={item} open={(path) => view.openFile(path)} />
      {:else if item.kind === "reply"}
        <div class="msg-ai live md" dir="auto">{@html renderMarkdown(item.text)}</div>
      {:else if item.kind === "live-thinking"}
        <LiveThinking think={item} />
      {:else if item.kind === "thinking"}
        <Thinking text={item.text} open={item.open} />
      {:else}
        <div class="rewind"><Button kind="plain" onclick={() => view.undoRewind(item.entry)}>Undo file rewind</Button></div>
      {/if}
    {/each}
  </div>
</div>

<div class="composer">
  <div class="composer-inner">
    <!-- Hidden rather than removed: a panel the user opened stays open. -->
    <Disclosure class="tasks" hidden={!view.tasks.length}>
      {#snippet summary()}{`Tasks ${done}/${view.tasks.length}`}{/snippet}
      <div class="task-list">
        {#each view.tasks as t}
          {@const state = t.status === "completed" ? "done" : t.status === "in_progress" ? "doing" : "todo"}
          <div class="task {state}" dir="auto"><span class="task-mark" aria-label={state === "done" ? "Done" : state === "doing" ? "In progress" : "To do"}></span><span class="wrap-any">{t.content}</span></div>
        {/each}
      </div>
    </Disclosure>
    <QueueBar bind:this={view.queueBar} remove={(i: number) => view.unqueue(i)} />
    <Attachments bind:this={view.attachments} onchange={() => view.saveDraft()} />
    <div class="prompt">
      {#if view.input}<SlashMenu bind:this={view.slashMenu} input={view.input} source={() => view.commands()} />{/if}
      <textarea bind:this={view.input} class="prompt-input" id="prompt" rows="1" placeholder="Ask anything · / for commands" aria-label="Prompt" dir="auto"></textarea>
      <div class="prompt-actions">
        <Button kind="plain" icon="attach" title="Attach files (or drop them on the window). Text files go into the prompt; images go to models that support them." onclick={() => view.attachments.pick()} />
        <span class="spacer"></span>
        {#if composerAction(view.head.busy, view.typed) === "stop"}
          <Button kind="primary" icon="stop" class="send-btn" title="Stop · Esc" onclick={() => view.stop()} />
        {:else}
          <Button kind="primary" icon="send" class="send-btn" title="Send · Enter" onclick={() => view.submit()} />
        {/if}
      </div>
    </div>
    <div class="composer-meta">
      <FolderPicker bind:this={view.folder} source={view.folderSource} />
      <span class="mode-slot">
        <div class="seg" role="group">
          {#each MODES as m}
            <button type="button" title="Shift+Tab cycles the mode" aria-pressed={store.mode === m.id} onclick={() => store.setMode(m.id)}>{m.label[0].toUpperCase() + m.label.slice(1)}</button>
          {/each}
        </div>
      </span>
      <ModelPicker bind:this={view.picker} onchange={() => view.refreshEstimate()} />
      {#if view.head.session}{#key view.head.session.id}<RouteRuleControl sessionId={view.head.session.id} rule={view.head.session.route_rule} />{/key}{/if}
      {#if view.routeEstimate}<span class="dim t-small route-estimate" title={PREVIEW_HINT} aria-live="polite">{view.routeEstimate}</span>{/if}
      <span class="spacer"></span>
      <UsageRing />
      <span class="dim t-small">{view.context}</span>
    </div>
  </div>
</div>
