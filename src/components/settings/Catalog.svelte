<!-- The model catalog. Built again after each edit, from what routee saved. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { api, type Level, type ModelEntry } from "../../api";
  import { toast } from "../../toasts.svelte";
  import { store } from "../../state.svelte";
  import Button from "../Button.svelte";
  import Card from "../Card.svelte";
  import Empty from "../Empty.svelte";
  import Group from "../Group.svelte";
  import NumberInput from "../NumberInput.svelte";
  import Combobox from "../Combobox.svelte";
  import Select from "../Select.svelte";
  import Switch from "../Switch.svelte";

  const LIMIT = 50;
  const LEVELS: Level[] = ["light", "mid", "strong", "frontier"];
  const SOURCE: Record<string, string> = { judge: "Judge", metadata: "Estimate", family: "Fixed", codex: "Fixed", benchmark: "Benchmark", unbenchmarked: "Unbenchmarked", "": "Guess" };

  let { showAll, onshowall, refresh }: { showAll: boolean; onshowall: () => void; refresh: () => void } = $props();

  const c = untrack(() => store.config);
  const all = c.router.catalog;
  const shown = untrack(() => showAll) ? all : all.slice(0, LIMIT);

  const suggestions: string[] = [];
  let adding = $state("");
  let ranking = $state(false);

  const save = (mut: (m: ModelEntry[]) => void) => store.saveConfig((x) => mut(x.router.catalog)).then(refresh);
  // Edits find their entry by id, so a re-rank that adds models meanwhile can't misdirect them.
  const upd = (id: string, f: (e: ModelEntry) => void) => save((l) => { const e = l.find((x) => x.id === id); if (e) f(e); });

  /** Providers a catalog model can use: Claude Code, Codex, and each API provider (Zen included). */
  const providerIds = (current: string) => Array.from(new Set(["claude", "codex", ...c.providers.map((p) => p.id), current]));

  function remove(id: string) {
    save((l) => { const i = l.findIndex((x) => x.id === id); if (i >= 0) l.splice(i, 1); });
  }

  // Choosing a level yourself pins it: ranking won't change it again.
  function pin(id: string, level: Level) {
    upd(id, (e) => { e.level = level; e.pinned = true; e.level_by = "you"; e.level_note = ""; });
  }
  const unpin = (id: string) => upd(id, (e) => { e.pinned = false; e.level_by = ""; e.level_note = ""; });

  async function rank() {
    ranking = true;
    try {
      const r = await api.rankModels();
      const parts = [
        r.sync.added.length ? `Added ${r.sync.added.join(", ")}` : "",
        r.sync.turned_off.length ? `turned off ${r.sync.turned_off.join(", ")}` : "",
        r.ranked ? `${r.ranked} ranked by ${r.ranked_by === "judge" ? "the judge" : "metadata"}, ${r.changed} changed` : "nothing to rank",
        ...r.problems,
      ].filter(Boolean);
      toast(parts.join(" · "), r.problems.length ? "err" : "ok");
    } catch (e) {
      toast(String(e), "err");
    }
    store.config = await api.getConfig();
    refresh();
  }

  function add() {
    const id = adding.trim();
    if (!id) return;
    // The part before the first "/" names the provider: claude, codex, or an API provider id (zen included).
    const head = id.includes("/") ? id.split("/")[0] : "claude";
    const provider = ["claude", "codex"].includes(head) || c.providers.some((p) => p.id === head) ? head : "zen";
    save((l) => l.push({ id, alias: id.split("/").pop()!.split("-")[0], provider, level: "mid", enabled: true, pinned: false, level_by: "", level_note: "", unlisted: false, efforts: [] }));
  }
</script>

<Card title="Model catalog">
  <div class="hstack wrap">
    <Button disabled={ranking} onclick={rank}>{ranking ? "Ranking…" : "Rank now"}</Button>
    <span class="dim t-small">Checks Zen for new or retired paid models (new ones start switched off), then the judge ranks every automatic level. Every</span>
    <NumberInput min={0} value={String(c.router.rank_every_hours)} ariaLabel="Re-rank every N hours" width="80px" onchange={(e) => { const v = e.currentTarget.value; store.saveConfig((x) => (x.router.rank_every_hours = Math.max(0, Math.round(Number(v)) || 0))); }} />
    <span class="dim t-small">hours (0 = only by hand)</span>
  </div>
  {#if all.length}
    <div class="scroll-x">
      <Group>
        {#each shown as m}
          <div class={["cat-row", (m.unlisted || !m.enabled) && "off"]}>
            <Switch on={m.enabled} onchange={() => upd(m.id, (e) => (e.enabled = !e.enabled))} label="Use {m.alias}" />
            <input class="field" value={m.alias} aria-label="Alias for {m.id}" onchange={(ev) => { const v = ev.currentTarget.value.trim(); upd(m.id, (e) => (e.alias = v || e.alias)); }} />
            <span class="cat-id">
              <span class="mono ellipsis" title={m.id}>{m.id}</span>
              {#if m.unlisted}<span class="warn t-small">{m.provider === "claude" ? "No longer listed by Claude Code" : "No longer listed by Zen"}</span>{/if}
            </span>
            <Select ariaLabel="Provider for {m.alias}" value={m.provider} onchange={(v) => upd(m.id, (e) => (e.provider = v))}
              options={providerIds(m.provider).map((p) => ({ value: p, label: p }))} />
            <span class="cat-level">
              <Select ariaLabel="Level for {m.alias}" value={m.level} onchange={(v) => pin(m.id, v as Level)}
                options={LEVELS.map((l) => ({ value: l, label: l }))} />
              <!-- Who set the level, with the reason on hover; a pinned one can be handed back. -->
              {#if m.pinned}
                <button class="src-btn" title="You set this level. Click to let ranking decide again." onclick={() => unpin(m.id)}>Pinned</button>
              {:else}
                <span class={["src", ["judge", "benchmark"].includes(m.level_by) ? "" : ["family", "codex"].includes(m.level_by) ? "dim" : "warn"]} title={m.level_note || undefined}>{SOURCE[m.level_by] ?? m.level_by}</span>
              {/if}
            </span>
            {#if m.provider !== "claude" && m.provider !== "codex"}
              <!-- US dollars per million tokens. Zen's come from its list; any other API model needs them typed in, or its turns aren't costed. -->
              <span class="cat-price" title="US dollars per million input and output tokens. Blank: not costed.">
                <input class="field" type="number" min="0" step="0.01" placeholder="in $" aria-label="Input price per million tokens for {m.alias}" value={m.price_in ?? ""}
                  onchange={(ev) => { const v = ev.currentTarget.value.trim(); upd(m.id, (e) => (e.price_in = v === "" ? null : Math.max(0, Number(v) || 0))); }} />
                <input class="field" type="number" min="0" step="0.01" placeholder="out $" aria-label="Output price per million tokens for {m.alias}" value={m.price_out ?? ""}
                  onchange={(ev) => { const v = ev.currentTarget.value.trim(); upd(m.id, (e) => (e.price_out = v === "" ? null : Math.max(0, Number(v) || 0))); }} />
              </span>
            {:else}
              <span></span>
            {/if}
            <Button kind="plain" icon="close" title="Remove {m.alias}" onclick={() => remove(m.id)} />
          </div>
        {/each}
        {#if shown.length < all.length}<button class="list-item more-row" onclick={onshowall}>Show all ({all.length})</button>{/if}
      </Group>
    </div>
  {:else}
    <Empty title="No models yet" hint="Add one below: a Claude alias, a Codex model, a Zen model or an API model." />
  {/if}
  <div class="hstack">
    <Combobox id="add-model" placeholder="claude alias · zen/model · codex/model · anthropic/claude-opus-5-5 · openrouter/vendor/model" ariaLabel="Model to add" {suggestions} bind:value={adding} />
    <Button kind="primary" icon="plus" onclick={add}>Add</Button>
  </div>
  <div class="dim t-small">Claude levels are fixed by tier (Opus frontier, Sonnet strong, Haiku mid, whatever the version), and Codex's default is frontier. Everything else is ranked by the judge from each model's published details and how it has done here. Pick a level yourself to pin it.</div>
</Card>
