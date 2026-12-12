<!-- One agent's questions. Built again for each request (QuestionPopup keys it). -->
<script lang="ts">
  import { untrack } from "svelte";
  import { api, type Asked } from "../api";
  import { openModal } from "../modal";
  import { choose, complete, emptyDrafts, questionKey, replies, step, type, type Draft, type Where } from "../question";
  import { questions } from "../questions.svelte";
  import Button from "./Button.svelte";

  let { asked, more }: { asked: Asked; more: number } = $props();
  const a = untrack(() => asked);
  const id = `q-${a.request_id.slice(0, 8)}`;
  let drafts = $state<Draft[]>(emptyDrafts(a.questions));
  let sending = $state(false);
  let error = $state("");
  const ready = $derived(complete(drafts));
  const until = new Date(a.expires * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

  const pick = (qi: number, label: string) => (drafts[qi] = choose(a.questions[qi], drafts[qi], label));
  const typed = (qi: number, text: string) => (drafts[qi] = type(a.questions[qi], drafts[qi], text));

  async function submit() {
    if (!ready || sending) return;
    sending = true;
    error = "";
    try {
      await api.answerQuestion(a.request_id, replies(drafts));
      questions.remove(a.request_id);
    } catch (e) {
      error = String(e);
      sending = false;
    }
  }

  function dismiss() {
    questions.remove(a.request_id);
    // Already answered elsewhere or timed out: nothing is waiting, so nothing to tell.
    api.answerQuestion(a.request_id, null).catch(() => {});
  }

  // Listeners on the dialog itself: a key handled here must never reach the window's shortcuts
  // (Esc there stops the turn).
  function open(d: HTMLDialogElement) {
    const keydown = (e: KeyboardEvent) => {
      e.stopPropagation();
      const t = e.target as HTMLElement;
      const where: Where = t.classList.contains("q-opt") ? "option" : t.classList.contains("q-free") ? "text" : "other";
      const act = questionKey(e, where);
      if (!act) return;
      e.preventDefault();
      if (act === "dismiss") dismiss();
      else if (act === "submit") submit();
      else if (act === "pick") t.click();
      else {
        const all = Array.from(d.querySelectorAll<HTMLElement>(".q-opt"));
        all[step(all.indexOf(t), all.length, act)]?.focus();
      }
    };
    d.addEventListener("keydown", keydown);
    const close = openModal(d);
    d.querySelector<HTMLElement>(".q-opt")?.focus();
    return () => {
      d.removeEventListener("keydown", keydown);
      close();
    };
  }
</script>

<dialog class="question" aria-modal="true" aria-labelledby="{id}-title" {@attach open}>
  <div class="dlg-head q-head">
    <div class="q-title">
      <div class="label" style="margin: 0">Question from the agent</div>
      <h2 id="{id}-title" class="t-head">{a.questions.length === 1 ? "It needs a decision" : `It needs ${a.questions.length} decisions`}</h2>
    </div>
    <Button kind="plain" icon="close" title="Dismiss (Esc)" onclick={dismiss} />
  </div>
  <div class="q-list">
    {#each a.questions as q, qi (q.question)}
      <section class="q-item" aria-labelledby="{id}-{qi}">
        <div class="q-top">
          <span class="badge acc">{q.header}</span>
          {#if q.multiSelect}<span class="dim t-small">Pick any</span>{/if}
        </div>
        <h3 id="{id}-{qi}" class="q-ask">{q.question}</h3>
        <div class="q-opts" role={q.multiSelect ? "group" : "radiogroup"} aria-labelledby="{id}-{qi}">
          {#each q.options as o (o.label)}
            {@const on = drafts[qi].selected.includes(o.label)}
            <button type="button" class="q-opt" role={q.multiSelect ? "checkbox" : "radio"} aria-checked={on} onclick={() => pick(qi, o.label)}>
              <span class={["q-mark", q.multiSelect && "box"]} aria-hidden="true"></span>
              <span class="q-body">
                <span class="q-label">{o.label}</span>
                {#if o.description}<span class="q-desc dim t-small">{o.description}</span>{/if}
              </span>
            </button>
          {/each}
        </div>
        <input
          class="field q-free"
          type="text"
          maxlength="2000"
          placeholder={q.multiSelect ? "Add your own answer" : "Or type your own answer"}
          aria-label="Your own answer to: {q.question}"
          value={drafts[qi].text}
          oninput={(e) => typed(qi, e.currentTarget.value)}
        />
      </section>
    {/each}
  </div>
  <div class="dlg-actions">
    <span class="dim t-small">{more > 0 ? `${more} more waiting · ` : ""}times out at {until}</span>
    <span class="spacer"></span>
    {#if error}<span class="q-error t-small" role="alert">{error}</span>{/if}
    <Button onclick={dismiss}>Dismiss<kbd class="kbd">Esc</kbd></Button>
    <Button kind="primary" disabled={!ready} loading={sending} onclick={submit}>Submit<kbd class="kbd">Ctrl Enter</kbd></Button>
  </div>
</dialog>
