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
    save: (c: Config, v: string) => void;
    type?: string;
    placeholder?: string;
    width?: string;
  } = $props();
  const initial = untrack(() => String(value ?? ""));

  function change(e: Event & { currentTarget: HTMLInputElement }) {
    // Read now: saveConfig waits before it calls back, and the event is over by then.
    const v = e.currentTarget.value;
    store.saveConfig((c) => save(c, v));
  }
</script>

<label for={id}>{label}</label>
<input {id} class="field" {type} value={initial} {placeholder} style:width onchange={change} />
