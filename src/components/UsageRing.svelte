<!-- Small usage rings beside the prompt box: the account's 5h and weekly windows, or the day's spend
     against its cap. With more than one account there is a tab for each; hover for when each resets.
     What they show is worked out in usage.ts. -->
<script lang="ts">
  import { until } from "../format";
  import { store } from "../state.svelte";
  import { dash, pickAccount, rings, tabAccounts } from "../usage";

  const R = 8;
  let picked = $state<string | null>(null);
  const all = $derived(store.accounts.map((v) => ({ ...v, id: v.account.id, name: v.account.name, enabled: v.account.enabled })));
  const tabs = $derived(tabAccounts(all));
  const shown = $derived(pickAccount(all, picked));
  const items = $derived(rings(shown, store.spend));
  const tip = (r: (typeof items)[number]) => `${r.label}: ${r.text}${r.reset ? ` · resets ${until(r.reset)}` : ""}`;
</script>

{#if items.length || tabs.length > 1}
  <span class="usage-rings" role="group" aria-label="Usage">
    {#if tabs.length > 1}
      <span class="usage-tabs" role="tablist" aria-label="Account">
        {#each tabs as a}
          <button type="button" role="tab" class="usage-tab" aria-selected={a.id === shown?.id} title="Usage of {a.name}" onclick={() => (picked = a.id)}>{a.name}</button>
        {/each}
      </span>
    {/if}
    {#each items as r}
      {@const d = dash(r.pct, R)}
      <span class="usage-ring {r.tone}" title={tip(r)} role="img" aria-label={tip(r)}>
        <svg width="20" height="20" viewBox="0 0 20 20" aria-hidden="true">
          <circle class="track" cx="10" cy="10" r={R} />
          {#if r.pct !== null}<circle class="fill" cx="10" cy="10" r={R} stroke-dasharray="{d.filled} {d.c}" transform="rotate(-90 10 10)" />{/if}
        </svg>
        <span class="t-small">{r.label === "Spend today" ? r.text : `${r.label} ${r.text}`}</span>
      </span>
    {/each}
  </span>
{/if}

<style>
  .usage-rings { display: inline-flex; align-items: center; gap: var(--s-3); }
  .usage-tabs { display: inline-flex; gap: 2px; max-width: 220px; overflow-x: auto; }
  .usage-tab { all: unset; cursor: pointer; padding: 1px var(--s-2); border-radius: var(--r-sm, 6px); font-size: var(--fs-sm, 12px); color: var(--dim); white-space: nowrap; max-width: 90px; overflow: hidden; text-overflow: ellipsis; }
  .usage-tab:hover, .usage-tab[aria-selected="true"] { color: var(--fg); }
  .usage-tab[aria-selected="true"] { background: var(--surface); }
  .usage-tab:focus-visible { outline: 2px solid var(--accent); }
  .usage-ring { display: inline-flex; align-items: center; gap: var(--s-1); color: var(--dim); }
  .track, .fill { fill: none; stroke-width: 2.5; }
  .track { stroke: currentColor; opacity: 0.2; }
  .fill { stroke: currentColor; stroke-linecap: round; transition: stroke-dasharray var(--dur-med) ease-out; }
  .warn { color: var(--warn); }
  .err { color: var(--err); }
  @media (prefers-reduced-motion: reduce) { .fill { transition: none; } }
</style>
