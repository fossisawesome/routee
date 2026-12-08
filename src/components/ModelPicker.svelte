<!-- The model and effort pickers under a prompt box. The effort list follows the chosen model:
     only the levels it offers (with "auto", the levels any model offers). -->
<script lang="ts">
  import type { Effort, ModelEntry } from "../api";
  import { ALL_EFFORTS, effortOptions } from "../chat-status";
  import type { SlashItem } from "../composer-types";
  import { sessionKey, store } from "../state.svelte";

  /** The enabled models, grouped by who runs them, as of the last render. */
  let groups = $state.raw<{ label: string; models: ModelEntry[] }[] | null>(null);
  let efforts = $state.raw<Effort[]>([]);
  let model = $state("");
  let effort = $state("");

  const enabled = () => store.config.router.catalog.filter((m) => m.enabled);

  function save(what: "model" | "effort", v: string) {
    if (v) localStorage.setItem(sessionKey(what), v);
    else localStorage.removeItem(sessionKey(what));
  }

  export function render() {
    const models = enabled();
    const want = localStorage.getItem(sessionKey("model")) ?? "";
    // Grouped by who runs them, so Codex's and opencode's models are listed like Claude's.
    const byProvider = new Map<string, ModelEntry[]>();
    for (const m of models) byProvider.set(m.provider, [...(byProvider.get(m.provider) ?? []), m]);
    groups = Array.from(byProvider, ([provider, list]) => ({ label: store.config.providers.find((x) => x.id === provider)?.name ?? provider, models: list }));
    // A model that was turned off since it was picked falls back to the router.
    model = models.some((m) => m.id === want) ? want : "";
    renderEffort();
  }

  function renderEffort() {
    const picked = enabled().find((m) => m.id === model);
    efforts = picked ? effortOptions(picked) : ALL_EFFORTS.filter((e) => enabled().some((m) => effortOptions(m).includes(e)));
    const want = localStorage.getItem(sessionKey("effort")) ?? "";
    effort = (efforts as string[]).includes(want) ? want : "";
  }

  export function value(): { model?: string; effort?: Effort } {
    return { model: model || undefined, effort: (effort || undefined) as Effort | undefined };
  }

  export function overrides(extra: { free: boolean }): SlashItem[] {
    const models = enabled();
    const picked = models.find((m) => m.id === model);
    const items: SlashItem[] = [
      ...models.map((m) => ({ name: m.alias, hint: `use ${m.alias} for this message`, override: true })),
      ...(picked ? effortOptions(picked) : ALL_EFFORTS).map((e) => ({ name: e, hint: `${e} effort for this message`, override: true })),
      ...["light", "mid", "strong", "frontier"].map((l) => ({ name: l, hint: `a ${l}-level model`, override: true })),
      { name: "go", hint: "skip the clarifying questions", override: true },
    ];
    if (extra.free) items.push({ name: "free", hint: "free models only", override: true });
    return items;
  }
</script>

<select class="field quiet" aria-label="Model" title="Model" value={model} onchange={(e) => { model = e.currentTarget.value; save("model", model); renderEffort(); }}>
  {#if groups}
    <option value="">Auto model</option>
    {#each groups as g}
      <optgroup label={g.label}>
        {#each g.models as m}<option value={m.id}>{m.alias} · {m.level}{m.free ? " · free" : ""}</option>{/each}
      </optgroup>
    {/each}
  {/if}
</select>
<select class="field quiet" aria-label="Effort" title="Effort" value={effort} onchange={(e) => { effort = e.currentTarget.value; save("effort", effort); }}>
  {#if groups}
    <option value="">Auto effort</option>
    {#each efforts as e}<option value={e}>{e}</option>{/each}
  {/if}
</select>
