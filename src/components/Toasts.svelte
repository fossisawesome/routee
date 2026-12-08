<script lang="ts">
  import { dismiss, pauseFor, toasts } from "../toasts.svelte";

  /** Dragging over an error to copy it ends in a click, which must not take it away. */
  function clicked(e: MouseEvent, id: number) {
    const s = getSelection();
    if (s && !s.isCollapsed && s.containsNode(e.currentTarget as Node, true)) return;
    dismiss(id);
  }
</script>

{#if toasts.used}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="toasts" aria-live="polite" aria-relevant="additions" onpointerenter={() => pauseFor("hover", true)} onpointerleave={() => pauseFor("hover", false)}>
    {#each toasts.list as t (t.id)}
      <!-- Only an error is clickable: it stays until it is. -->
      <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
      <div class="toast {t.level} {t.phase}" role={t.level === "err" ? "alert" : "status"} title={t.level === "err" ? "Click to dismiss" : undefined} onclick={t.level === "err" ? (e) => clicked(e, t.id) : undefined}>{#if t.level !== "dim"}<span class="dot {t.level}"></span>{/if}<span>{t.text}</span></div>
    {/each}
  </div>
{/if}
