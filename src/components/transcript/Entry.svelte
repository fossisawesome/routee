<!-- A transcript entry that never changes once shown, so it is read once, not followed. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { api } from "../../api";
  import { blocksIn } from "../../artifacts";
  import { toast } from "../../toasts.svelte";
  import type { SessionView } from "../../chat.svelte";
  import { duration, kfmt } from "../../format";
  import { renderMarkdown } from "../../markdown";
  import { useDefaultsPrompt } from "../../results";
  import { store } from "../../state.svelte";
  import { designRequest } from "../../tools";
  import { traceLines } from "../../trace";
  import type { Item } from "../../transcript.svelte";
  import ArtifactCard from "../ArtifactCard.svelte";
  import Button from "../Button.svelte";
  import Dot from "../Dot.svelte";
  import Collapsible from "./Collapsible.svelte";

  let { item, view }: { item: Extract<Item, { kind: "entry" }>; view: SessionView } = $props();

  const { entry: e, rewind } = untrack(() => item);

  function routeTip(r: Extract<typeof e, { kind: "route" }>) {
    const d = r.decision;
    const src = d.source === "judge" ? `judge ${(d.judged_by ?? store.config.router.judge_model).split("/").pop()}` : d.source;
    return [`${src} · ${d.level}`, d.why, d.elapsed_ms ? `decided in ${duration(d.elapsed_ms)}` : "", ...traceLines(d.trace)].filter(Boolean).join("\n");
  }
  const tip = e.kind === "route" ? routeTip(e) : "";
  let voted = $state<"higher" | "lower" | null>(null);
  function vote(direction: "higher" | "lower") {
    if (e.kind !== "route" || !e.decision.log_id || !view.head.session) return;
    api.routeFeedback(view.head.session.id, e.decision.log_id, direction).then(() => (voted = direction)).catch((err) => toast(String(err), "err"));
  }
  const blocks = e.kind === "assistant" ? blocksIn(e.text) : [];
</script>

{#if e.kind === "user"}
  <!-- Design-tab prompts carry a long brief; show only what the user asked. -->
  {@const req = designRequest(e.text)}
  <div class="msg-user">
    {#if rewind !== undefined}<Button kind="plain" icon="rewind" class="rewind-btn" title="Rewind to before this message" onclick={() => view.chooseRewind(rewind, e.ts)} />{/if}
    <div class="bubble md" dir="auto">{#if req !== null}<span class="bubble-tag">Design</span>{/if}{@html renderMarkdown(req ?? e.text)}</div>
  </div>
{:else if e.kind === "route"}
  <div class="msg-route" title={tip}>
    <span>{e.decision.alias}</span><span>{e.decision.effort}</span>{#if e.account}<span>{e.account}</span>{/if}
    {#if e.decision.log_id && view.head.session}
      <Button kind="plain" title="This should have been a stronger route" onclick={() => vote("higher")}>{voted === "higher" ? "Voted higher" : "Higher"}</Button>
      <Button kind="plain" title="This could have been a lighter route" onclick={() => vote("lower")}>{voted === "lower" ? "Voted lower" : "Lower"}</Button>
    {/if}
  </div>
{:else if e.kind === "assistant"}
  <div class="msg-ai md" dir="auto">{@html renderMarkdown(e.text)}</div>
  {#if view.isLatestResult(e)}<Button kind="plain" onclick={() => view.sendFrom("/stronger").catch((err) => toast(String(err), "err"))}>Retry with a stronger model</Button>{/if}
  {#each blocks as b}<ArtifactCard name={b.name} kind={b.kind} open={() => view.openBlock(b)} />{/each}
{:else if e.kind === "tool_result"}
  <Collapsible text={e.content} />
{:else if e.kind === "subagent"}
  {@const first = e.prompt.split("\n")[0]}
  <div class="tool">
    <div class="tool-head">
      <Dot state={e.ok ? "ok" : "err"} /><span class="tool-name">Subagent</span><span class="tool-sum mono ellipsis" title={first}>{`${e.model} · ${duration(e.elapsed_ms)} · ${first}`}</span>
    </div>
    <Collapsible text={e.output} />
  </div>
{:else if e.kind === "notice"}
  {#if e.level === "attach"}
    <div class="notice dim t-small">{`Attached ${e.text.split("\n").join(" · ")}`}</div>
  {:else}
    <div class="notice {e.level}" dir="auto">{e.text}</div>
  {/if}
{:else if e.kind === "clarify"}
  <div class="clarify">
    <div class="bold">A few questions first</div>
    <div class="dim">Answer these in your next message for the best result.</div>
    <ul>{#each e.questions as q}<li dir="auto">{q}</li>{/each}</ul>
    {#if view.isLatestResult(e) && e.questions.some(q => q.includes("(default: "))}
      <Button onclick={() => view.sendFrom(useDefaultsPrompt(e.prompt, e.questions) ?? "/go " + e.prompt).catch((err) => toast(String(err), "err"))}>Use defaults</Button>
    {/if}
  </div>
{:else if e.kind === "file"}
  <div class="file-card">
    <div class="file-name" dir="auto">{e.name}</div>
    <div class="dim t-small">{kfmt(e.bytes)} B</div>
    <Button onclick={() => api.fileSave(e.path).catch((err) => toast(String(err), "err"))}>Download</Button>
  </div>
{:else if e.kind === "turn_done"}
  <div class="turn-done">{[e.account, e.input_tokens || e.output_tokens ? `${kfmt(e.input_tokens)} in · ${kfmt(e.output_tokens)} out` : ""].filter(Boolean).join(" · ")}</div>
{/if}
