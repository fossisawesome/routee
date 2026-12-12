<!-- The model and effort pickers under a prompt box. The effort list follows the chosen model:
     only the levels it offers (with "auto", the levels any model offers). -->
<script lang="ts">
  import { api, type Effort, type ModelEntry } from "../api";
  import { ALL_EFFORTS, effortOptions } from "../chat-status";
  import type { SlashItem } from "../composer-types";
  import { sessionKey, store } from "../state.svelte";
  import Select from "./Select.svelte";

  /** The enabled models, grouped by who runs them, as of the last render. */
  let groups = $state.raw<{ label: string; models: ModelEntry[] }[] | null>(null);
  let efforts = $state.raw<Effort[]>([]);
  let model = $state("");
  let effort = $state("");
  /** Ids the engine says can run now: enabled, and signed in / installed / keyed. */
  let usable = $state.raw(new Set<string>());
  let renders = 0;

  /** Only the models the user has enabled and that can run (not signed in: not listed). */
  const enabled = () => store.config.router.catalog.filter((m) => m.enabled && usable.has(m.id));

  function save(what: "model" | "effort", v: string) {
    if (v) localStorage.setItem(sessionKey(what), v);
    else localStorage.removeItem(sessionKey(what));
  }

  export function render() {
    const seq = ++renders;
    apply();
    api.usableModels().then((ids) => {
      if (seq !== renders) return;
      usable = new Set(ids);
      apply();
    }).catch(() => {});
  }

  function apply() {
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

<Select quiet ariaLabel="Model" title="Model" value={model}
  options={[{ value: "", label: "Auto model" }, ...(groups ?? []).flatMap((g) => g.models.map((m) => ({ value: m.id, label: `${m.alias} · ${m.level}${m.free ? " · free" : ""}`, group: g.label })))]}
  onchange={(v) => { model = v; save("model", model); renderEffort(); }} />
<Select quiet ariaLabel="Effort" title="Effort" value={effort}
  options={[{ value: "", label: "Auto effort" }, ...(groups ? efforts : []).map((e) => ({ value: e, label: e }))]}
  onchange={(v) => { effort = v; save("effort", effort); }} />
