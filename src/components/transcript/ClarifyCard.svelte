<!-- The judge's questions with a box for each answer. Blank ones are skipped; "Skip, use defaults"
     runs the request as it is. -->
<script lang="ts">
  import type { SessionView } from "../../chat.svelte";
  import Button from "../Button.svelte";

  let { prompt, questions, view }: { prompt: string; questions: string[]; view: SessionView } = $props();
  let answers = $state<string[]>([]);
  const any = $derived(answers.some((a) => (a ?? "").trim() !== ""));

  function send() {
    if (any) view.sendAnswers(prompt, questions, answers);
  }
</script>

<div class="clarify">
  <div class="bold">A few questions first</div>
  <div class="dim">For the best result, answer what you can. Blank ones are left out.</div>
  {#each questions as q, i}
    <label class="clarify-q">
      <span dir="auto">{q}</span>
      <input type="text" dir="auto" bind:value={answers[i]} onkeydown={(e) => { if (e.key === "Enter") send(); }} />
    </label>
  {/each}
  <div class="hstack">
    <Button kind="primary" disabled={!any} onclick={send}>Send answers</Button>
    <Button onclick={() => view.runAnyway(prompt)}>Skip, use defaults</Button>
  </div>
</div>