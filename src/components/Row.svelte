<!-- One list row. Label and detail ellipsise; trailing controls never shrink. -->
<script lang="ts">
  import type { Snippet } from "svelte";

  let { label, detail, lead, trailing, onclick, title, current = false, dir }: {
    label: string | Snippet;
    detail?: string | Snippet;
    lead?: Snippet;
    trailing?: Snippet;
    onclick?: () => void;
    title?: string;
    current?: boolean;
    dir?: "auto";
  } = $props();

  // Spread: Svelte writes dir="" for an undefined dir.
  const dirAttr = $derived(dir ? { dir } : {});

  function keydown(e: KeyboardEvent) {
    if (!onclick || (e.key !== "Enter" && e.key !== " ") || e.target !== e.currentTarget) return;
    e.preventDefault();
    onclick();
  }
</script>

<!-- Pressable rows are given the button role and the keys to go with it. -->
<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events, a11y_no_noninteractive_tabindex -->
<div class="list-item" role={onclick ? "button" : undefined} tabindex={onclick ? 0 : undefined} {title} aria-current={current ? "true" : undefined} {onclick} onkeydown={onclick ? keydown : undefined}>
  {#if lead}<span class="row-lead">{@render lead()}</span>{/if}
  <span class="row-text">
    <span class="row-label" {...dirAttr}>{#if typeof label === "string"}{label}{:else}{@render label()}{/if}</span>
    {#if detail}<span class="row-detail" {...dirAttr}>{#if typeof detail === "string"}{detail}{:else}{@render detail()}{/if}</span>{/if}
  </span>
  {#if trailing}<span class="row-trail" onclick={(e) => onclick && e.stopPropagation()}>{@render trailing()}</span>{/if}
</div>
