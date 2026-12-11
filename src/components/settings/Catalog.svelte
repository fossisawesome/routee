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
  import Switch from "../Switch.svelte";

  const LIMIT = 50;
  const LEVELS: Level[] = ["light", "mid", "strong", "frontier"];
  const SOURCE: Record<string, string> = { judge: "Judge", metadata: "Estimate", family: "Fixed", codex: "Fixed", "": "Guess" };

  let { models, showAll, onshowall, refresh }: { models: () => string[]; showAll: boolean; onshowall: () => void; refresh: () => void } = $props();

  const c = untrack(() => store.config);
  const all = c.router.catalog;
  const shown = untrack(() => showAll) ? all : all.slice(0, LIMIT);

  const suggestions = untrack(() => models());
  let adding = $state("");
  let ranking = $state(false);

  const save = (mut: (m: ModelEntry[]) => void) => store.saveConfig((x) => mut(x.router.catalog)).then(refresh);
  // Edits find their entry by id, so a re-rank that adds models meanwhile can't misdirect them.
  const upd = (id: string, f: (e: ModelEntry) => void) => save((l) => { const e = l.find((x) => x.id === id); if (e) f(e); });

  /** Providers a catalog model can use: Claude Code, the opencode CLI, and each API provider. */
  const providerIds = (current: string) => Array.from(new Set(["claude", "opencode", "codex", ...c.providers.map((p) => p.id), current]));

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
    // The part before the first "/" names the provider: opencode, codex, or an API provider id.
    const head = id.includes("/") ? id.split("/")[0] : "claude";
    const provider = ["claude", "opencode", "codex"].includes(head) || c.providers.some((p) => p.id === head) ? head : "opencode";
    const free = provider === "opencode" && /free|pickle/.test(id);
    save((l) => l.push({ id, alias: id.split("/").pop()!.split("-")[0], provider, level: "mid", free, enabled: true, pinned: false, level_by: "", level_note: "", unlisted: false, efforts: [] }));
  }
</script>

<Card title="Model catalog">
  <div class="hstack wrap">
    <Button disabled={ranking} onclick={rank}>{ranking ? "Ranking…" : "Rank now"}</Button>
    <span class="dim t-small">Checks opencode Zen for new or retired free models, then the judge ranks every automatic level. Every</span>
    <input class="field" type="number" min="0" value={String(c.router.rank_every_hours)} aria-label="Re-rank every N hours" style:width="70px" onchange={(e) => { const v = e.currentTarget.value; store.saveConfig((x) => (x.router.rank_every_hours = Math.max(0, Math.round(Number(v)) || 0))); }} />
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
              {#if m.unlisted}<span class="warn t-small">No longer free on Zen</span>{/if}
            </span>
            <select class="field" aria-label="Provider for {m.alias}" value={m.provider} onchange={(ev) => { const v = ev.currentTarget.value; upd(m.id, (e) => (e.provider = v)); }}>
              {#each providerIds(m.provider) as p (p)}<option value={p}>{p}</option>{/each}
            </select>
            <span class="cat-level">
              <select class="field" aria-label="Level for {m.alias}" value={m.level} onchange={(ev) => pin(m.id, ev.currentTarget.value as Level)}>
                {#each LEVELS as l (l)}<option value={l}>{l}</option>{/each}
              </select>
              <!-- Who set the level, with the reason on hover; a pinned one can be handed back. -->
              {#if m.pinned}
                <button class="src-btn" title="You set this level. Click to let ranking decide again." onclick={() => unpin(m.id)}>Pinned</button>
              {:else}
                <span class={["src", m.level_by === "judge" ? "" : m.level_by === "family" || m.level_by === "codex" ? "dim" : "warn"]} title={m.level_note || undefined}>{SOURCE[m.level_by] ?? m.level_by}</span>
              {/if}
            </span>
            <label class="mini-switch"><span>Free</span><Switch on={m.free} onchange={() => upd(m.id, (e) => (e.free = !e.free))} label="{m.alias} is free" /></label>
            <Button kind="plain" icon="close" title="Remove {m.alias}" onclick={() => remove(m.id)} />
          </div>
        {/each}
        {#if shown.length < all.length}<button class="list-item more-row" onclick={onshowall}>Show all ({all.length})</button>{/if}
      </Group>
    </div>
  {:else}
    <Empty title="No models yet" hint="Add one below: a Claude alias, an opencode model or an API model." />
  {/if}
  <div class="hstack">
    <input id="add-model" class="field" placeholder="claude alias · opencode/model · codex/model · anthropic/claude-opus-5-5 · openrouter/vendor/model" list="oc-models" aria-label="Model to add" bind:value={adding} />
    <datalist id="oc-models">{#each suggestions as m}<option value={m}></option>{/each}</datalist>
    <Button kind="primary" icon="plus" onclick={add}>Add</Button>
  </div>
  <div class="dim t-small">Claude levels are fixed by tier (Opus frontier, Sonnet strong, Haiku mid, whatever the version), and Codex's default is frontier. Everything else is ranked by the judge from each model's published details and how it has done here. Pick a level yourself to pin it.</div>
</Card>
