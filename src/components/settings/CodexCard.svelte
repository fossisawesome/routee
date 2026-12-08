<!-- OpenAI's Codex CLI with one or more ChatGPT accounts, each signed in through Codex itself. -->
<script lang="ts">
  import { ask } from "@tauri-apps/plugin-dialog";
  import { untrack } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { api, type CodexAccount, type CodexStatus } from "../../api";
  import { toast } from "../../toasts.svelte";
  import { kfmt, until } from "../../format";
  import { store } from "../../state.svelte";
  import Button from "../Button.svelte";
  import Card from "../Card.svelte";
  import Dot from "../Dot.svelte";
  import Empty from "../Empty.svelte";
  import Group from "../Group.svelte";
  import Meter from "../Meter.svelte";
  import Row from "../Row.svelte";
  import Switch from "../Switch.svelte";
  import Reorder from "./Reorder.svelte";

  let { refresh, act }: { refresh: () => void; act: (p: Promise<unknown>, ok?: string) => void } = $props();

  const cfg = untrack(() => store.config);
  let status = $state.raw<CodexStatus[]>([]);
  const signingIn = new SvelteSet<string>();
  let name = $state("");

  const old = $derived(status.some((s) => s.installed && s.info.signed_in !== null && !s.info.app_server));
  const check = () => api.codexStatus().then((s) => (status = s)).catch((e) => toast(String(e), "err"));
  check();

  const save = (mut: (l: CodexAccount[]) => void) => store.saveConfig((c) => mut(c.codex.accounts)).then(refresh);

  function view(a: CodexAccount) {
    const st = status.find((s) => s.id === a.id);
    const info = st?.info;
    const limited = !!st?.limited_until && st.limited_until > Date.now() / 1000;
    let state: string, tone: "ok" | "wait" | "err" | "idle";
    if (!st) [state, tone] = ["Checking…", "idle"];
    else if (!st.installed) [state, tone] = ["Codex CLI not installed", "idle"];
    else if (limited && st.last_error === "not signed in") [state, tone] = ["Not signed in", "wait"];
    else if (limited) [state, tone] = [`Limited · resets ${until(st.limited_until!)}${st.limit_estimated ? " (estimate)" : ""}`, "err"];
    else if (info?.signed_in === true) [state, tone] = [[info.email, info.plan].filter(Boolean).join(" · ") || "Signed in", "ok"];
    else if (info?.signed_in === false) [state, tone] = ["Not signed in", "wait"];
    else [state, tone] = ["Sign-in state unknown", "idle"];
    return { st, info, limited, state, tone, pct: info?.used_pct };
  }

  async function signIn(a: CodexAccount) {
    signingIn.add(a.id);
    try {
      const how = await api.codexLogin(a.id);
      toast(how === "terminal" ? "This Codex has no app-server: sign in in the terminal that opened" : `${a.name} is signed in`, "ok");
    } catch (e) {
      toast(String(e), "err");
    }
    refresh();
  }

  async function signOut(a: CodexAccount) {
    if (await ask(`Sign ${a.name} out of Codex?`, { title: "Sign out", kind: "warning" })) act(api.codexLogout(a.id), `${a.name} signed out`);
  }

  async function remove(a: CodexAccount, i: number) {
    if (await ask(`Remove ${a.name} from routee? Its folder (and sign-in) stays on disk: ${a.home}`, { title: "Remove account", kind: "warning" })) save((l) => l.splice(i, 1));
  }

  const move = (from: number, to: number) => {
    if (to >= 0 && to < cfg.codex.accounts.length) save((l) => l.splice(to, 0, ...l.splice(from, 1)));
  };
</script>

<Card title="Codex · ChatGPT subscriptions">
  <div class="row-flex">
    <label class="switch-row grow">
      <span class="switch-text">Use Codex</span>
      <Switch on={cfg.codex.enabled} onchange={() => store.saveConfig((c) => (c.codex.enabled = !c.codex.enabled)).then(refresh)} label="Use Codex" />
    </label>
    <Button kind="plain" onclick={check}>Refresh</Button>
  </div>
  <div>
    {#if !cfg.codex.accounts.length}
      <Empty title="No Codex accounts" hint="Add one below, then sign it in." />
    {:else}
      <Group>
        {#each cfg.codex.accounts as a, i}
          {@const v = view(a)}
          <Row>
            {#snippet lead()}<span class="order">{i + 1}</span>{/snippet}
            {#snippet label()}<input class="field inline" value={a.name} aria-label="Account name" onchange={(e) => { const n = e.currentTarget.value.trim() || "Codex"; save((l) => (l[i].name = n)); }} />{/snippet}
            {#snippet detail()}<span class="row-flex"><Dot state={v.tone} /><span class="ellipsis" title={v.st?.last_error ?? v.state}>{v.state}</span><span class="dim" title={a.home ?? ""}>{a.home ? "· own folder" : "· ~/.codex"}</span></span>{/snippet}
            {#snippet trailing()}
              {#if v.st}
                <span class="usage">
                  {#if v.pct != null}<Meter pct={v.pct} tone={v.limited ? "err" : v.pct > 80 ? "warn" : undefined} /><span class="t-small">{Math.round(v.pct)}%</span>{:else}<span class="t-small">{kfmt(v.st.window_tokens)} tokens</span>{/if}
                </span>
              {/if}
              {#if v.info?.signed_in}
                <Button kind="plain" onclick={() => signOut(a)}>Sign out</Button>
              {:else}
                <Button kind="plain" disabled={signingIn.has(a.id)} onclick={() => signIn(a)}>{signingIn.has(a.id) ? "Finish in your browser…" : "Sign in"}</Button>
              {/if}
              <Reorder name={a.name} up={() => move(i, i - 1)} down={() => move(i, i + 1)} />
              <Switch on={a.enabled} onchange={() => save((l) => (l[i].enabled = !l[i].enabled))} label="Use {a.name}" />
              {#if a.home}<Button kind="plain" icon="close" title="Remove {a.name}" onclick={() => remove(a, i)} />{/if}
            {/snippet}
          </Row>
        {/each}
      </Group>
    {/if}
  </div>
  <div class="notice" hidden={!old}>{old ? "This Codex CLI has no app-server, so routee runs it through codex exec, which can't ask for approval: manual mode runs read-only. Update Codex to get approvals." : ""}</div>
  <div class="row-flex wrap">
    <input id="codex-name" class="field" placeholder="Name, e.g. work" style:width="180px" aria-label="Codex account name" bind:value={name} />
    <Button kind="primary" icon="plus" onclick={() => act(api.codexAddAccount(name), "Added · sign it in next")}>Add Codex account</Button>
  </div>
  <div class="dim t-small">routee runs the official Codex CLI (codex app-server) and never reads its credentials. Sign in opens ChatGPT's sign-in page in your browser, and Codex keeps the result in the account's own folder. Codex asks routee before commands and edits: manual runs read-only and asks before edits, accept-edits takes edits inside the project, auto works sandboxed in the project and asks to go outside it, plan changes nothing. When an account hits its limit, the next one takes over with a summary of the chat.</div>
</Card>
