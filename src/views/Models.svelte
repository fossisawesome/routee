<!-- The Models page: test a prompt against the judge, edit the model catalog and routing settings. -->
<script lang="ts" module>
  import { api, type Decision } from "../api";

  // Kept between visits.
  let preview = $state.raw<Decision | null>(null);
  let testText = $state("");
  let showAll = $state(false);
</script>

<script lang="ts">
  import { untrack } from "svelte";
  import type { Effort, Level } from "../api";
  import Button from "../components/Button.svelte";
  import Card from "../components/Card.svelte";
  import Empty from "../components/Empty.svelte";
  import Field from "../components/Field.svelte";
  import Meter from "../components/Meter.svelte";
  import Select from "../components/Select.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import Catalog from "../components/settings/Catalog.svelte";
  import Toggle from "../components/Toggle.svelte";
  import { toast } from "../toasts.svelte";
  import { duration } from "../format";
  import { statCells } from "../judge-stats";
  import { rebuild } from "../rebuild";
  import { routes } from "../routes";
  import { store } from "../state.svelte";

  const LEVELS: Level[] = ["light", "mid", "strong", "frontier"];
  const EFFORTS: Effort[] = ["low", "medium", "high", "xhigh", "max"];
  const MODES = [
    { id: "balanced", label: "Balanced", hint: "Uses the free-model setting below." },
    { id: "save_limits", label: "Save limits", hint: "Prefers free models and caps effort at high." },
    { id: "best_quality", label: "Best quality", hint: "Paid models allowed, no effort cap." },
    { id: "free_only", label: "Free only", hint: "Like /free on every prompt." },
  ];
  const AXES = ["scope", "reasoning", "ambiguity", "risk", "context", "verify"] as const;

  const c = untrack(() => store.config);
  // Paid models only: routee doesn't judge with free ones.
  const judgeOpts = Array.from(new Set([c.router.judge_model, ...c.router.catalog.filter((m) => m.enabled && !m.free).map((m) => m.id)])).filter((m) => m && !c.router.catalog.some((e) => e.id === m && e.free));

  const all = routes();
  const last = all[all.length - 1];
  const today = all.filter((r) => new Date(r.ts).toDateString() === new Date().toDateString());
  const recent = all.slice(-8).reverse();

  let judging = $state(false);
  let rev = $state(0);
  const refresh = () => rebuild(() => rev++);

  async function run() {
    if (!testText.trim() || judging) return;
    judging = true;
    try {
      preview = await api.routePreview(testText, store.mode);
    } catch (e) {
      toast(String(e), "err");
    }
    judging = false;
  }

  const aliasOf = (id: string) => store.config.router.catalog.find((m) => m.id === id)?.alias ?? id;

  let judgePrompt = $state("");
  let stats = $state<import("../api").RouterStats | null>(null);
  api.routerStats().then((s) => (stats = s)).catch(() => {});
  const refreshBenchmarks = () => api.refreshBenchmarks().then((n) => toast(`Benchmarks refreshed: ${n} models`, "ok")).catch((e) => toast(String(e), "err"));
  api.getJudgePrompt().then((t) => (judgePrompt = t));
  const savePrompt = () => api.saveJudgePrompt(judgePrompt).then(() => toast("Judge prompt saved", "ok"));
  const resetPrompt = () => api.saveJudgePrompt("").then(() => api.getJudgePrompt()).then((t) => { judgePrompt = t; toast("Reset to default", "ok"); });
</script>

<div class="page-inner">
  <PageHeader title="Models">
    <span class="dim">{c.router.enabled ? `Judge · ${c.router.judge_model ? c.router.judge_model.split("/").pop() : "auto"}` : "Off"}</span>
  </PageHeader>
  <div class="cols">
    <div class="stack-lg">
      <div class="part">
        <Card title="Test a prompt">
          <div class="hstack">
            <input id="test-prompt" class="field" placeholder="Type a prompt to see where it routes" aria-label="Prompt to test" bind:value={testText} onkeydown={(e) => e.key === "Enter" && run()} />
            <Button kind="primary" disabled={judging} onclick={run}>{judging ? "Judging…" : "Test"}</Button>
          </div>
          {#if preview}
            {@const d = preview}
            <div class="pick">
              <div><div class="dim t-small">Model</div><div class="t-head">{d.alias}{#if d.free}<span class="tag">free</span>{/if}</div></div>
              <div><div class="dim t-small">Level</div><div class="t-body bold">{d.level}</div></div>
              <div><div class="dim t-small">Effort</div><div class="t-body bold">{d.effort}</div></div>
              <div><div class="dim t-small">Took</div><div class="t-body bold">{duration(d.elapsed_ms)}</div></div>
            </div>
            <div class="axes">
              {#each AXES as k (k)}
                {@const v = d.axes ? d.axes[k] : 0}
                <div class="axis"><span class="dim">{k[0].toUpperCase() + k.slice(1)}</span><Meter pct={v * 100} tone={v > 0.6 ? "warn" : undefined} label={k} /><span class="mono t-small">{v.toFixed(2)}</span></div>
              {/each}
            </div>
            <div class="dim wrap-any">{d.why} · via {d.source}</div>
            {#if d.fallbacks.length}<div class="dim t-small wrap-any">Fallbacks: {d.fallbacks.map(aliasOf).join(" → ")}</div>{/if}
            {#if d.judge_error}<div class="notice wrap-any">Judge: {d.judge_error}</div>{/if}
            {#if d.questions.length}<div class="notice wrap-any">Would ask: {d.questions.join(" · ")}</div>{/if}
          {:else}
            <div class="dim t-small">Level follows breadth, effort follows depth. They're picked separately.</div>
          {/if}
        </Card>
      </div>
      <div class="part">
        <Card title="Routes today">
          <div class="scroll-x">
            <div class="matrix">
              <div></div>
              {#each EFFORTS as e (e)}<div class="mx-head">{e === "medium" ? "med" : e}</div>{/each}
              {#each LEVELS as l (l)}
                <div class="mx-row">{l}</div>
                {#each EFFORTS as e (e)}
                  {@const n = today.filter((r) => r.level === l && r.effort === e).length}
                  {@const cur = last && last.level === l && last.effort === e}
                  <div class={["mx-cell", !n && "zero", cur && "cur"]} title={cur ? "Last route" : undefined}>{n || "·"}</div>
                {/each}
              {/each}
            </div>
          </div>
          <div class="dim t-small">Levels are capability, not vendor: any model that reaches a level can take it.</div>
        </Card>
      </div>
      <div class="part">
        <Card title="Recent decisions">
          {#if recent.length}
            <div class="decisions">
              {#each recent as r}
                <span class={["ellipsis", r.free && "ok"]} title="{r.alias} · {r.effort}">{r.alias} · {r.effort}</span>
                <span class="dim ellipsis" dir="auto" title={r.prompt}>{r.prompt}</span>
              {/each}
            </div>
          {:else}
            <Empty title="Nothing routed yet" hint="Decisions show here as prompts are sent." />
          {/if}
        </Card>
      </div>
    </div>
    <div class="stack-lg">
      <Card title="Routing">
        <Toggle label="Router on" get={(x) => x.router.enabled} set={(x, v) => (x.router.enabled = v)} />
        <Toggle label="AI judge ranks prompts" get={(x) => x.router.judge_enabled} set={(x, v) => (x.router.judge_enabled = v)} hint="Strong · medium when off or failing" />
        <Toggle label="Prefer free models when one is good enough" get={(x) => x.router.prefer_free} set={(x, v) => (x.router.prefer_free = v)} hint="Used by Balanced mode. The other modes set this themselves." />
        <Toggle label="Ask for more context when a prompt is vague" get={(x) => x.router.ask_when_unclear} set={(x, v) => (x.router.ask_when_unclear = v)} />
        <Toggle label="Plan with a strong model, edit with the routed model" get={(x) => x.router.two_phase} set={(x, v) => (x.router.two_phase = v)} hint="For judged light or mid tasks: a strong model plans in read-only mode, then the routed model makes the changes. Extra model call." />
        <Toggle label="Allow mid-turn escalation" get={(x) => x.router.mid_turn_escalation} set={(x, v) => (x.router.mid_turn_escalation = v)} hint="The running model can request one stronger model when it gets stuck. Work so far is handed off. Extra model call." />
        <Toggle label="Split numbered steps into separate turns" get={(x) => x.router.decompose} set={(x, v) => (x.router.decompose = v)} hint="Each step of a numbered request is routed on its own" />
        <Toggle label="Learn from overrides" get={(x) => x.router.learn_from_overrides} set={(x, v) => (x.router.learn_from_overrides = v)} hint="Your /picks become judge examples" />
        <div class="form">
          <label for="judge-model">Judge model</label>
          <Select id="judge-model" value={c.router.judge_model} onchange={(v) => store.saveConfig((x) => (x.router.judge_model = v))}
            options={[{ value: "", label: "Auto: Haiku or GPT Luna, by first sign-in" }, ...judgeOpts.map((m) => ({ value: m, label: m }))]} />
          <Field id="judge-timeout" label="Timeout (ms)" get={(x) => x.router.judge_timeout_ms} save={(x, v) => (x.router.judge_timeout_ms = Math.max(500, Number(v) || 8000))} type="number" width="120px" />
          <Field id="skip-short" label="Skip under (chars)" get={(x) => x.router.skip_short_chars} save={(x, v) => (x.router.skip_short_chars = Math.max(0, Number(v) || 0))} type="number" width="120px" />
          <Field id="unclear" label="Ask at ambiguity ≥" get={(x) => x.router.unclear_threshold} save={(x, v) => (x.router.unclear_threshold = Math.min(1, Math.max(0, Number(v) || 0.7)))} type="number" step={0.05} width="120px" />
        </div>
        <div class="form">
          <label for="router-mode">Mode</label>
          <Select id="router-mode" value={store.config.router.mode} onchange={(v) => store.saveConfig((x) => (x.router.mode = v))}
            options={MODES.map((m) => ({ value: m.id, label: m.label }))} />
        </div>
        <div class="dim t-small">{MODES.find((m) => m.id === store.config.router.mode)?.hint ?? ""}</div>
        <div class="dim t-small">Folder rules: chats in these folders never route below the floor. Explicit /overrides still win.</div>
        {#each store.config.router.project_policies as p, i (i)}
          <div class="hstack">
            <input class="field mono" aria-label="Folder path" value={p.cwd} placeholder="C:\path\to\folder"
              onchange={(e) => store.saveConfig((x) => (x.router.project_policies[i].cwd = e.currentTarget.value.trim()))} />
            <Select id="folder-floor-{i}" value={p.floor ?? ""} onchange={(v) => store.saveConfig((x) => (x.router.project_policies[i].floor = (v || null) as Level | null))}
              options={[{ value: "", label: "No floor" }, ...LEVELS.map((l) => ({ value: l, label: `Floor ${l}` }))]} />
            <label class="hstack"><input type="checkbox" checked={p.free_only} onchange={(e) => store.saveConfig((x) => (x.router.project_policies[i].free_only = e.currentTarget.checked))} /> Free only</label>
            <Button onclick={() => store.saveConfig((x) => x.router.project_policies.splice(i, 1))}>Remove</Button>
          </div>
        {/each}
        <div class="hstack">
          <Button onclick={() => store.saveConfig((x) => x.router.project_policies.push({ cwd: "", floor: null, free_only: false }))}>Add folder rule</Button>
        </div>
      </Card>
    </div>
  </div>
  <div class="part">
    {#key rev}<Catalog {showAll} onshowall={() => { showAll = true; refresh(); }} {refresh} />{/key}
  </div>
  {#if stats && stats.by_judge.length}
    <Card title="Judge results">
      <div class="dim t-small">From the route log: how each judge and judge prompt version has done. Changed: the routed level differs from the judge's. Corrected: the next prompt pushed back.</div>
      {#each [{ title: "Judge model", rows: stats.by_judge }, { title: "Prompt version", rows: stats.by_prompt }] as { title, rows }}
        <table class="t-small">
          <thead><tr><th>{title}</th><th>Prompts</th><th>Failed</th><th>Speed</th><th>Changed</th><th>Corrected</th><th>Tool errors</th></tr></thead>
          <tbody>
            {#each rows as r}{@const c = statCells(r)}<tr><td class="mono">{c.key}</td><td>{c.decisions}</td><td>{c.failed}</td><td>{c.ms}</td><td>{c.changed}</td><td>{c.corrected}</td><td>{c.toolErrors}</td></tr>{/each}
          </tbody>
        </table>
      {/each}
    </Card>
  {/if}
  <Card title="Benchmarks">
    <div class="dim t-small">Artificial Analysis lists each model and effort level with an intelligence index and a price. The judge sees the Claude and GPT rows. Get a key at artificialanalysis.ai; it is stored in your routee settings, not in the app. With no key, routee reads the public leaderboard page instead (one row per model at its default effort, with the cost of a task).</div>
    <div class="form">
      <Field id="aa-key" label="Artificial Analysis key" type="password" get={(x) => x.router.artificial_analysis_key} save={(x, v) => (x.router.artificial_analysis_key = v.trim())} width="320px" />
    </div>
    <div class="hstack">
      <Button onclick={refreshBenchmarks}>Refresh benchmarks</Button>
    </div>
  </Card>
  <Card title="Judge prompt">
    <div class="dim t-small">~/.routee/router/judge.md · the judge scores six axes and replies with JSON: axes, level, effort, why, questions.</div>
    <textarea id="judge-prompt" class="field mono" rows="14" spellcheck="false" aria-label="Judge system prompt" bind:value={judgePrompt}></textarea>
    <div class="hstack">
      <Button kind="primary" onclick={savePrompt}>Save</Button>
      <Button onclick={resetPrompt}>Reset to default</Button>
    </div>
  </Card>
</div>
