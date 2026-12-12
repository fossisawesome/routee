<!-- A labelled text or number field that saves on change. It follows the config, but never over
     what is being typed. -->
<script lang="ts">
  import { untrack } from "svelte";
  import type { Config } from "../api";
  import { store } from "../state.svelte";
  import NumberInput from "./NumberInput.svelte";

  let { id, label, get, save, type = "text", placeholder, width, step }: {
    id: string;
    label: string;
    get: (c: Config) => string | number | null | undefined;
    /** Puts `v` into the config; for a number field, returns the number it put there. */
    save: (c: Config, v: string) => unknown;
    type?: string;
    placeholder?: string;
    width?: string;
    /** How far the + and - buttons of a number field move it. */
    step?: number;
  } = $props();
  const current = $derived(String(get(store.config) ?? ""));
  const initial = untrack(() => current);
  let el = $state<HTMLInputElement>();
  /** Typed in and not yet saved. */
  let typed = false;

  function follow() {
    if (el && !typed && el.value !== current) el.value = current;
  }

  // A change made elsewhere shows at once, unless the field is being used.
  $effect(() => {
    current;
    if (document.activeElement !== el) follow();
  });

  async function change(e: Event & { currentTarget: HTMLInputElement }) {
    // Read now: saveConfig waits before it calls back, and the event is over by then.
    const el = e.currentTarget;
    const v = el.value;
    let kept: unknown;
    if (!(await store.saveConfig((c) => (kept = save(c, v))))) return;
    if (el.value === v) typed = false;
    // A clamped number shows as the limit it was saved at, unless more has been typed since.
    if (type === "number" && typeof kept === "number" && el.value === v) el.value = String(kept);
  }
</script>

<label for={id}>{label}</label>
{#if type === "number"}
  <NumberInput bind:el {id} value={initial} {placeholder} {width} {step} oninput={() => (typed = true)} onchange={change} onblur={follow} />
{:else}
  <input bind:this={el} {id} class="field" {type} value={initial} {placeholder} style:width oninput={() => (typed = true)} onchange={change} onblur={follow} />
{/if}
