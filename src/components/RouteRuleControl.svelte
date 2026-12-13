<!-- This chat's own routing rule (audit 4.12): a level floor and free-only. It stacks with the folder's rule. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { api, type Level, type RouteRule } from "../api";
  import { toast } from "../toasts.svelte";
  import Select from "./Select.svelte";

  let { sessionId, rule }: { sessionId: string; rule: RouteRule | null | undefined } = $props();

  const LEVELS: Level[] = ["light", "mid", "strong", "frontier"];
  let floor = $state(untrack(() => rule?.floor ?? ""));
  let freeOnly = $state(untrack(() => rule?.free_only ?? false));

  async function save() {
    const next: RouteRule | null = floor || freeOnly ? { floor: (floor || null) as Level | null, free_only: freeOnly } : null;
    try {
      await api.setSessionRouteRule(sessionId, next);
    } catch (e) {
      toast(String(e), "err");
    }
  }
</script>

<span class="route-rule" title="Routing rule for this chat. It stacks with the folder rule; the stricter one applies.">
  <Select id="chat-floor" value={floor} onchange={(v) => { floor = v as Level | ""; save(); }}
    options={[{ value: "", label: "Any level" }, ...LEVELS.map((l) => ({ value: l, label: `At least ${l}` }))]} />
  <label class="hstack"><input type="checkbox" checked={freeOnly} onchange={(e) => { freeOnly = e.currentTarget.checked; save(); }} /> Free only</label>
</span>
