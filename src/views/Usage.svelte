<!-- Usage: each account's 5h and weekly rings (the same as beside the prompt box) with when they
     reset, then a bar graph of output tokens by week, month or all time. Worked out in usage.ts
     and tokens.ts. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { api } from "../api";
  import Card from "../components/Card.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import { kfmt, until } from "../format";
  import { store } from "../state.svelte";
  import { bars, sources, total, type OutputLog, type Range } from "../tokens";
  import { dash, rings, tabAccounts } from "../usage";

  const R = 8;
  const RANGES: { id: Range; label: string }[] = [
    { id: "week", label: "Week" },
    { id: "month", label: "Month" },
    { id: "all", label: "All time" },
  ];

  let log = $state<OutputLog>({});
  let range = $state<Range>("week");
  let source = $state<string | null>(null);

  const all = $derived(store.accounts.map((v) => ({ ...v, id: v.account.id, name: v.account.name, enabled: v.account.enabled })));
  const accts = $derived(tabAccounts(all));
  const spendRing = $derived(rings(undefined, store.spend));
  const names = $derived(sources(log));
  const picked = $derived(source !== null && names.includes(source) ? source : null);
  const data = $derived(bars(log, picked, range));
  const sum = $derived(total(data));
  const max = $derived(Math.max(1, ...data.map((b) => b.tokens)));
  const tip = (r: { label: string; text: string; reset: number }) => `${r.label}: ${r.text}${r.reset ? ` · resets ${until(r.reset)}` : ""}`;

  async function load() {
    log = await api.outputLog().catch(() => log);
  }
  onMount(load);
  // A turn finishing changes the accounts, so the log is read again.
  $effect(() => {
    store.accounts;
    load();
  });
</script>

<div class="page-inner">
  <PageHeader title="Usage" />
  <Card title="Limits">
    {#if !accts.length && !spendRing.length}
      <div class="dim t-small">Nothing to show yet. Add an account in Accounts, and set a token budget to see its limits.</div>
    {/if}
    {#each accts as a (a.id)}
      {@const items = rings(a, null)}
      <div class="u-acct">
        <div class="u-name">{a.name}</div>
        {#if items.length}
          <div class="u-rings">
            {#each items as r}
              {@const d = dash(r.pct, R)}
              <span class="u-ring {r.tone}" title={tip(r)} role="img" aria-label={tip(r)}>
                <svg width="20" height="20" viewBox="0 0 20 20" aria-hidden="true">
                  <circle class="track" cx="10" cy="10" r={R} />
                  {#if r.pct !== null}<circle class="fill" cx="10" cy="10" r={R} stroke-dasharray="{d.filled} {d.c}" transform="rotate(-90 10 10)" />{/if}
                </svg>
                <span class="t-small">{r.label} {r.text}{r.reset ? ` · resets ${until(r.reset)}` : ""}</span>
              </span>
            {/each}
          </div>
        {:else}
          <div class="dim t-small">No token budget set, so there is no limit to show.</div>
        {/if}
      </div>
    {/each}
    {#each spendRing as r}
      {@const d = dash(r.pct, R)}
      <div class="u-acct">
        <div class="u-name">API spend</div>
        <span class="u-ring {r.tone}" title={tip(r)} role="img" aria-label={tip(r)}>
          <svg width="20" height="20" viewBox="0 0 20 20" aria-hidden="true">
            <circle class="track" cx="10" cy="10" r={R} />
            {#if r.pct !== null}<circle class="fill" cx="10" cy="10" r={R} stroke-dasharray="{d.filled} {d.c}" transform="rotate(-90 10 10)" />{/if}
          </svg>
          <span class="t-small">Today {r.text}</span>
        </span>
      </div>
    {/each}
  </Card>

  <Card title="Output tokens">
    <div class="u-bar-head">
      <div class="u-seg" role="tablist" aria-label="Range">
        {#each RANGES as r (r.id)}
          <button type="button" role="tab" class="u-seg-b" aria-selected={range === r.id} onclick={() => (range = r.id)}>{r.label}</button>
        {/each}
      </div>
      <select class="u-pick" aria-label="Account" value={picked ?? ""} onchange={(e) => (source = e.currentTarget.value || null)}>
        <option value="">All accounts</option>
        {#each names as n}<option value={n}>{n}</option>{/each}
      </select>
    </div>
    <div class="u-total"><strong>{kfmt(sum)}</strong> <span class="dim t-small">output tokens · {picked ?? "all accounts"}</span></div>
    <div class="u-chart" role="img" aria-label="Output tokens, {sum} in total">
      {#each data as b (b.key)}
        <div class="u-col" title="{b.key}: {b.tokens.toLocaleString()} tokens">
          <div class="u-fill" style="height: {b.tokens ? Math.max(2, (b.tokens / max) * 100) : 0}%"></div>
          <span class="u-lbl t-small dim">{range === "month" && Number(b.label) % 5 !== 1 ? "" : b.label}</span>
        </div>
      {/each}
    </div>
    <div class="dim t-small">Counts replies only, not what you send. Counting began when this page was added.</div>
  </Card>
</div>

<style>
  .u-acct { display: flex; flex-direction: column; gap: var(--s-1); padding: var(--s-2) 0; }
  .u-name { font-weight: 600; }
  .u-rings { display: flex; flex-wrap: wrap; gap: var(--s-4); }
  .u-ring { display: inline-flex; align-items: center; gap: var(--s-1); color: var(--dim); }
  .track, .fill { fill: none; stroke-width: 2.5; }
  .track { stroke: currentColor; opacity: 0.2; }
  .fill { stroke: currentColor; stroke-linecap: round; }
  .warn { color: var(--warn); }
  .err { color: var(--err); }
  .u-bar-head { display: flex; justify-content: space-between; align-items: center; gap: var(--s-3); flex-wrap: wrap; }
  .u-seg { display: inline-flex; gap: 2px; }
  .u-seg-b { all: unset; cursor: pointer; padding: 2px var(--s-3); border-radius: var(--r-sm, 6px); color: var(--dim); }
  .u-seg-b:hover, .u-seg-b[aria-selected="true"] { color: var(--fg); }
  .u-seg-b[aria-selected="true"] { background: var(--surface); }
  .u-seg-b:focus-visible { outline: 2px solid var(--accent); }
  .u-pick { max-width: 200px; }
  .u-total { margin: var(--s-3) 0; }
  .u-chart { display: flex; align-items: stretch; gap: 2px; height: 160px; padding-bottom: 18px; }
  .u-col { flex: 1; min-width: 0; position: relative; display: flex; flex-direction: column; justify-content: flex-end; }
  .u-fill { background: var(--accent); border-radius: 3px 3px 0 0; min-height: 0; }
  .u-lbl { position: absolute; bottom: -18px; left: 0; right: 0; text-align: center; white-space: nowrap; overflow: visible; }
</style>
