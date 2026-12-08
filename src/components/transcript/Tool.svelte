<!-- One tool call: what it works on, how it went, and its change or output. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { fileArtifact, filesIn } from "../../artifacts";
  import { countDiff, diffRows, toolLabel, toolSummary } from "../../tools";
  import type { ToolCall } from "../../transcript.svelte";
  import ArtifactCard from "../ArtifactCard.svelte";
  import Dot from "../Dot.svelte";
  import Collapsible from "./Collapsible.svelte";

  let { call, open }: { call: ToolCall; open?: (path: string) => void } = $props();

  const e = untrack(() => call.entry);
  const isEdit = ["Edit", "MultiEdit", "Write"].includes(e.name);
  const count = isEdit ? countDiff(e.input) : null;
  const summary = toolSummary(e.name, e.input);
  const rows = isEdit ? diffRows(e.input) : null;
  const changes = !!rows?.some((r) => r.kind !== "dim");
  const last = $derived(call.results[call.results.length - 1]);
  const files = filesIn(e.name, e.input);
</script>

<div class="tool {e.subagent ? 'sub' : ''}">
  <div class="tool-head">
    <Dot state={!last ? "run" : last.is_error ? "err" : "ok"} /><span class="tool-name">{toolLabel(e.name)}</span><span class="tool-sum mono ellipsis" title={summary}>{summary}</span>{#if count && (count.add || count.del)}<span class="tool-diff mono"><span class="ok">+{count.add}</span>{#if count.del}<span class="err">{` −${count.del}`}</span>{/if}</span>{/if}
  </div>
  {#if rows}<div class="tool-body mono">{#each rows as r}<div class={r.kind}>{r.text}</div>{/each}</div>{/if}
  {#each call.results as r}
    <!-- An edit that worked already shows its change. -->
    {#if !changes || r.is_error}<Collapsible text={r.content} cls={r.is_error ? "tool-body mono err" : "tool-body mono"} />{/if}
  {/each}
  <!-- Only once the file is written. -->
  {#if open && last && !last.is_error}
    {#each files as path}<ArtifactCard name={fileArtifact(path).name} kind={fileArtifact(path).kind} open={() => open(path)} />{/each}
  {/if}
</div>
