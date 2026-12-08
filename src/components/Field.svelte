<!-- A labelled text or number field that saves on change. `value` is what it starts with: a save
     must not overwrite what is being typed. -->
<script lang="ts">
  import { untrack } from "svelte";
  import type { Config } from "../api";
  import { store } from "../state.svelte";

  let { id, label, value, save, type = "text", placeholder, width }: {
    id: string;
    label: string;
    value: string | number;
    /** Puts `v` into the config; for a number field, returns the number it put there. */
    save: (c: Config, v: string) => unknown;
    type?: string;
    placeholder?: string;
    width?: string;
  } = $props();
  const initial = untrack(() => String(value ?? ""));

  async function change(e: Event & { currentTarget: HTMLInputElement }) {
    // Read now: saveConfig waits before it calls back, and the event is over by then.
    const el = e.currentTarget;
    const v = el.value;
    let kept: unknown;
    if (!(await store.saveConfig((c) => (kept = save(c, v))))) return;
    // A clamped number shows as the limit it was saved at, unless more has been typed since.
    if (type === "number" && typeof kept === "number" && el.value === v) el.value = String(kept);
  }
</script>

<label for={id}>{label}</label>
<input {id} class="field" {type} value={initial} {placeholder} style:width onchange={change} />
