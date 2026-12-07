<!-- Claude and Codex subscription accounts, failover policy, model APIs and the opencode key. -->
<script lang="ts">
  import { ask } from "@tauri-apps/plugin-dialog";
  import { untrack } from "svelte";
  import { api, type AccountView } from "../../api";
  import { toast } from "../../dom";
  import { kfmt, until } from "../../format";
  import { store } from "../../state.svelte";
  import Button from "../Button.svelte";
  import Card from "../Card.svelte";
  import Dot from "../Dot.svelte";
  import Empty from "../Empty.svelte";
  import Field from "../Field.svelte";
  import Group from "../Group.svelte";
  import Meter from "../Meter.svelte";
  import PageHeader from "../PageHeader.svelte";
  import Row from "../Row.svelte";
  import Switch from "../Switch.svelte";
  import Toggle from "../Toggle.svelte";
  import CodexCard from "./CodexCard.svelte";
  import ProvidersCard from "./ProvidersCard.svelte";
  import Reorder from "./Reorder.svelte";

  let { refresh }: { refresh: () => void } = $props();

  const cfg = untrack(() => store.config);
  const accounts = untrack(() => store.accounts);

  let name = $state("");
  let plan = $state("pro");
  let budget = $state("");

  async function act(p: Promise<unknown>, ok?: string) {
    try {
      await p;
      if (ok) toast(ok, "ok");
      store.config = await api.getConfig();
      await store.refreshAccounts();
      refresh();
    } catch (e) {
      toast(String(e), "err");
    }
  }

  async function add() {
    const a = await api.addAccount(name, plan, Number(budget) || 0);
    await store.refreshAccounts();
    toast(`Added ${a.name} · sign it in next`, "ok");
    refresh();
  }

  async function remove(a: AccountView) {
    if (await ask(`Remove ${a.account.name} from routee? Its config folder stays on disk.`, { title: "Remove account", kind: "warning" })) act(api.removeAccount(a.account.id));
  }

  function clampInt(v: string, lo: number, hi: number) {
    const n = Math.round(Number(v));
    return Number.isFinite(n) ? Math.max(lo, Math.min(hi, n)) : lo;
  }

  function stateOf(a: AccountView) {
    const limited = !!a.limited_until;
    const [state, tone] = !a.account.enabled ? (["Off", "idle"] as const) : limited ? (["Limited", "err"] as const) : a.active ? (["Active", "ok"] as const) : (["Standby", "idle"] as const);
    const detail = [state, a.account.plan, a.signed_in ? "" : "not signed in", limited ? `resets ${until(a.limited_until!)}` : "", `${kfmt(a.week_tokens)} this week`].filter(Boolean).join(" · ");
    return { limited, tone, detail };
  }
</script>

<div class="page-inner">
  <PageHeader title="Accounts" />
  <Card title="Claude subscriptions · failover order">
    {#if accounts.length}
      <Group>
        {#each accounts as a, i (a.account.id)}
          {@const s = stateOf(a)}
          {@const pct = a.pct}
          <Row current={a.active}>
            {#snippet lead()}<span class="order">{i + 1}</span>{/snippet}
            {#snippet label()}<span class="row-flex"><Dot state={s.tone} /><span class="ellipsis">{a.account.name}</span>{#if !a.signed_in}<span class="warn t-small">Sign in needed</span>{/if}</span>{/snippet}
            {#snippet detail()}<span title={a.last_error ? `${s.detail}\n${a.last_error}` : s.detail}>{s.detail}{a.last_error && s.limited ? ` · ${a.last_error}` : ""}</span>{/snippet}
            {#snippet trailing()}
              <span class="usage" title="5h window (estimate)">
                {#if s.limited}<Meter pct={100} tone="err" />{:else if pct !== null}<Meter {pct} tone={pct > 80 ? "warn" : undefined} />{/if}
                <span class="t-small">{s.limited ? "Limited" : pct !== null ? `${pct}%` : `${kfmt(a.window_tokens)} tokens`}</span>
              </span>
              <Button kind="plain" onclick={() => act(api.loginAccount(a.account.id), "Terminal opened · run /login there")}>Sign in</Button>
              {#if !a.active}<Button kind="plain" onclick={() => act(api.switchAccount(a.account.id))}>Use now</Button>{/if}
              <Reorder name={a.account.name} up={() => act(api.moveAccount(a.account.id, -1))} down={() => act(api.moveAccount(a.account.id, 1))} />
              <Switch on={a.account.enabled} onchange={() => act(api.updateAccount({ ...a.account, enabled: !a.account.enabled }))} label="Use {a.account.name}" />
              {#if a.account.id === "default"}
                <span class="dim t-small mono" title="The default account uses ~/.claude">~/.claude</span>
              {:else}
                <Button kind="plain" icon="close" title="Remove {a.account.name}" onclick={() => remove(a)} />
              {/if}
            {/snippet}
          </Row>
        {/each}
      </Group>
    {:else}
      <Empty title="No accounts yet" hint="Add one below, then sign it in." />
    {/if}
    <div class="row-flex wrap">
      <input id="acct-name" class="field" placeholder="Name, e.g. work" style:width="180px" bind:value={name} />
      <select id="acct-plan" class="field" style:width="130px" aria-label="Plan" bind:value={plan}>
        {#each ["pro", "max 5x", "max 20x", "team", "enterprise"] as p (p)}<option value={p}>{p}</option>{/each}
      </select>
      <input id="acct-budget" class="field" type="number" placeholder="5h token budget" style:width="160px" aria-label="5h token budget" value={budget} oninput={(e) => (budget = e.currentTarget.value)} />
      <Button kind="primary" icon="plus" onclick={add}>Add account</Button>
    </div>
    <div class="dim t-small">Each account gets its own Claude config folder. Sign in opens a terminal there; run /login in it. routee never reads your credentials. Usage is estimated from routee's own token counts; set a 5h budget to get a percentage and early switching.</div>
  </Card>

  <Card title="Failover">
    <Toggle label="Switch automatically when a limit is hit" get={(c) => c.failover.auto_switch} set={(c, v) => (c.failover.auto_switch = v)} />
    <Toggle label="Carry chat context to the next account" get={(c) => c.failover.carry_context} set={(c, v) => (c.failover.carry_context = v)} />
    <Toggle label="Continue on other models when every account is limited" get={(c) => c.failover.opencode_fallback} set={(c, v) => (c.failover.opencode_fallback = v)} />
    <Toggle label="Wait for a limit to reset when nothing else can take the turn" get={(c) => c.failover.wait_for_reset} set={(c, v) => (c.failover.wait_for_reset = v)} />
    <div class="form">
      <Field id="early" label="Switch early at %" value={cfg.failover.switch_early_pct} save={(c, v) => (c.failover.switch_early_pct = clampInt(v, 0, 100))} type="number" width="100px" />
      <Field id="cool" label="Cooldown (minutes)" value={cfg.failover.cooldown_minutes} save={(c, v) => (c.failover.cooldown_minutes = clampInt(v, 1, 1440))} type="number" width="100px" />
      <label for="order">Order</label>
      <select id="order" class="field" style:width="160px" value={cfg.failover.order} onchange={(e) => { const v = e.currentTarget.value; store.saveConfig((c) => (c.failover.order = v)); }}>
        {#each ["priority", "round-robin", "least-used"] as o (o)}<option value={o}>{o}</option>{/each}
      </select>
    </div>
  </Card>

  <CodexCard {refresh} {act} />
  <ProvidersCard {refresh} />
  <Card title="opencode">
    <div class="form">
      <Field id="oc-key" label="API key (paid models)" value={cfg.opencode.api_key ?? ""} save={(x, v) => (x.opencode.api_key = v.trim() || null)} type="password" placeholder="Or set OPENCODE_API_KEY" />
    </div>
  </Card>
</div>
