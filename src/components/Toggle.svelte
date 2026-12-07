<!-- A switch bound to a config value. -->
<script lang="ts">
  import { untrack } from "svelte";
  import type { Config } from "../api";
  import { store } from "../state.svelte";
  import SwitchRow from "./SwitchRow.svelte";

  let { label, get, set, hint }: { label: string; get: (c: Config) => boolean; set: (c: Config, v: boolean) => void; hint?: string } = $props();
</script>

<SwitchRow {label} {hint} on={untrack(() => get(store.config))} onchange={(v) => store.saveConfig((c) => set(c, v))} />
