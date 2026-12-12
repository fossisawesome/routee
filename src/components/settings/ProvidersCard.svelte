<!-- Model APIs that routee's own agent loop calls directly. -->
<script lang="ts">
  import { confirm } from "../../confirm";
  import { untrack } from "svelte";
  import { SvelteMap } from "svelte/reactivity";
  import { api, type ApiProvider, type ProviderStatus } from "../../api";
  import { toast } from "../../toasts.svelte";
  import { store } from "../../state.svelte";
  import Button from "../Button.svelte";
  import Card from "../Card.svelte";
  import Dot from "../Dot.svelte";
  import Empty from "../Empty.svelte";
  import Group from "../Group.svelte";
  import Switch from "../Switch.svelte";
  import Select from "../Select.svelte";

  let { refresh }: { refresh: () => void } = $props();

  const cfg = untrack(() => store.config);
  let status = $state.raw<ProviderStatus[]>([]);
  api.providerStatus().then((s) => (status = s)).catch(() => {});
  const results = new SvelteMap<string, { tone: "dim" | "ok" | "err"; text: string; title?: string }>();

  let id = $state("");
  let kind = $state("openai");
  let url = $state("");
  let env = $state("");

  const save = (mut: (p: ApiProvider[]) => void) => store.saveConfig((c) => mut(c.providers)).then(refresh);

  async function test(p: ApiProvider) {
    results.set(p.id, { tone: "dim", text: "Testing…" });
    try {
      const models = await api.testProvider(p.id);
      results.set(p.id, { tone: "ok", text: `${models.length} models`, title: models.slice(0, 60).join("\n") });
    } catch (e) {
      results.set(p.id, { tone: "err", text: String(e), title: String(e) });
    }
  }

  async function remove(p: ApiProvider, i: number) {
    if (await confirm(`Remove ${p.name}?`, { title: "Remove model API", kind: "warning" })) save((l) => l.splice(i, 1));
  }

  function add() {
    const pid = id.trim().toLowerCase().replace(/[^a-z0-9-]/g, "");
    if (!pid || !url.trim()) { toast("Id and base URL are required", "err"); return; }
    if (["claude", "opencode"].includes(pid) || cfg.providers.some((p) => p.id === pid)) { toast("That id is taken", "err"); return; }
    const base_url = url.trim();
    const key_env = env.trim();
    const k = kind;
    save((l) => l.push({ id: pid, name: pid, kind: k, base_url, api_key: null, key_env, enabled: true }));
  }
</script>

<Card title="Model APIs · routee's own agent loop">
  <div>
    {#if !cfg.providers.length}
      <Empty title="No model APIs yet" hint="Add an OpenAI-compatible or Anthropic endpoint below." />
    {:else}
      <div class="scroll-x">
        <Group>
          {#each cfg.providers as p, i}
            {@const st = status.find((s) => s.id === p.id)}
            {@const result = results.get(p.id)}
            <div class="prov-row">
              <Switch on={p.enabled} onchange={() => save((l) => (l[i].enabled = !l[i].enabled))} label="Use {p.name}" />
              <span class="row-text"><span class="row-label">{p.name}</span><span class="row-detail mono">{p.id} · {p.kind}</span></span>
              <input class="field mono" value={p.base_url} aria-label="{p.name} base URL" onchange={(e) => { const v = e.currentTarget.value.trim(); save((l) => (l[i].base_url = v)); }} />
              <input class="field" type="password" aria-label="{p.name} API key" placeholder={p.key_env ? `Or set ${p.key_env}` : "No key needed"} value={p.api_key ?? ""} onchange={(e) => { const v = e.currentTarget.value.trim() || null; save((l) => (l[i].api_key = v)); }} />
              <span class="t-small prov-state">
                {#if !st}<span class="dim">…</span>
                {:else if st.ready}<span class="hstack"><Dot state="ok" />Ready · key {st.key_source}</span>
                {:else}<span class="hstack"><Dot state={p.enabled ? "wait" : "idle"} />{p.enabled ? "Needs a key" : "Off"}</span>{/if}
                <span class="{result?.tone ?? 'dim'} t-small ellipsis test-result" title={result?.title}>{result?.text}</span>
              </span>
              <Button kind="plain" onclick={() => test(p)}>Test</Button>
              <Button kind="plain" icon="close" title="Remove {p.name}" onclick={() => remove(p, i)} />
            </div>
          {/each}
        </Group>
      </div>
    {/if}
  </div>
  <div class="hstack wrap">
    <input class="field" id="prov-id" placeholder="Id, e.g. groq" style:width="130px" aria-label="Provider id" bind:value={id} />
    <Select id="prov-kind" width="190px" ariaLabel="Kind" value={kind} onchange={(v) => (kind = v)}
      options={[{ value: "openai", label: "OpenAI-compatible" }, { value: "anthropic", label: "Anthropic" }]} />
    <input class="field" id="prov-url" placeholder="https://api.groq.com/openai/v1" style:width="260px" aria-label="Base URL" bind:value={url} />
    <input class="field" id="prov-env" placeholder="Key variable, e.g. GROQ_API_KEY" style:width="220px" aria-label="Key variable" bind:value={env} />
    <Button kind="primary" icon="plus" onclick={add}>Add provider</Button>
  </div>
  <div class="dim t-small">Models on these run in routee's own loop with its built-in tools (Read, Edit, Bash, Grep, Glob, design…), approvals and auto-compact. Add a model to the catalog as &lt;provider&gt;/&lt;model&gt;, e.g. anthropic/claude-opus-5-5. Free opencode models keep using the opencode CLI. Keys you type here are saved in config.toml; an environment variable keeps them out of it.</div>
</Card>
