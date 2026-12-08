<!-- The Tools page: MCP servers, skills, the CLIs routee runs and opencode's options. -->
<script lang="ts" module>
  import { SvelteMap } from "svelte/reactivity";
  import type { Skill } from "../api";

  // Kept between visits: the skills last listed, and what each server's test said.
  let skills = $state.raw<Skill[] | null>(null);
  const status = new SvelteMap<string, { ok: boolean; text: string }>();
</script>

<script lang="ts">
  import { untrack } from "svelte";
  import { api, type McpServer } from "../api";
  import Button from "../components/Button.svelte";
  import Card from "../components/Card.svelte";
  import Dot from "../components/Dot.svelte";
  import Empty from "../components/Empty.svelte";
  import Field from "../components/Field.svelte";
  import Group from "../components/Group.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import Row from "../components/Row.svelte";
  import Switch from "../components/Switch.svelte";
  import Toggle from "../components/Toggle.svelte";
  import { toast } from "../toasts.svelte";
  import { store } from "../state.svelte";

  const PLACEHOLDER = 'npx -y @modelcontextprotocol/server-github\nhttps://mcp.example.com/mcp\n{"mcpServers": {...}}';

  /** The config as last read; the page's own actions read it again. */
  let config = $state.raw(untrack(() => store.config));
  const tools = untrack(() => store.tools);
  const servers = $derived(config.mcp_servers);
  const auto = $derived(new Set(config.skills.autoload));

  let text = $state("");
  // Raw: a name or environment typed below changes the object without redrawing the form.
  let parsed = $state.raw<McpServer[]>([]);
  let failed = $state("");
  let timer: number | undefined;

  async function reload() {
    store.config = await api.getConfig();
    config = store.config;
  }

  async function list() {
    skills = await api.listSkills();
  }
  list();

  async function parse() {
    try {
      parsed = await api.parseMcp(text);
      failed = "";
    } catch (e) {
      parsed = [];
      failed = String(e);
    }
  }

  function typed() {
    clearTimeout(timer);
    timer = setTimeout(parse, 250);
  }

  function setEnv(s: McpServer, value: string) {
    const env: Record<string, string> = {};
    for (const line of value.split("\n")) {
      const i = line.indexOf("=");
      if (i > 0) env[line.slice(0, i).trim()] = line.slice(i + 1).trim();
    }
    if (s.transport === "http") s.headers = env;
    else s.env = env;
  }

  async function test(s: McpServer) {
    status.set(s.name, { ok: true, text: "Testing…" });
    const r = await api.testMcp(s);
    status.set(s.name, r.ok ? { ok: true, text: `${r.tools.length} tools` } : { ok: false, text: r.error ?? "failed" });
  }

  async function addAndTest() {
    if (!parsed.length) await parse();
    if (!parsed.length) return;
    await api.addMcp(parsed);
    const added = parsed;
    await reload();
    parsed = [];
    text = "";
    for (const s of added) test(s);
  }

  async function importClaude() {
    const found = await api.importClaudeMcp();
    if (!found.length) return toast("No servers in ~/.claude.json", "dim");
    await api.addMcp(found);
    await reload();
    toast(`Imported ${found.length} server${found.length === 1 ? "" : "s"}`, "ok");
  }

  function flipAuto(name: string) {
    store.saveConfig((c) => {
      const set = new Set(c.skills.autoload);
      set.has(name) ? set.delete(name) : set.add(name);
      c.skills.autoload = [...set];
    });
  }

  const cli = $derived([
    { name: "Claude Code", path: tools?.claude_path, version: tools?.claude_version, missing: "err" as const },
    { name: "opencode", path: tools?.opencode_path, version: tools?.opencode_version, missing: "err" as const },
    { name: "Codex", path: tools?.codex_path, version: tools?.codex_version, missing: "idle" as const },
  ]);
</script>

{#if skills}
  <div class="page-inner">
    <PageHeader title="Tools" />
    <div class="cols">
      <div class="stack-lg">
        <Card title="MCP servers · {servers.length}">
          {#if servers.length}
            <Group>
              {#each servers as s, i (`${i} ${s.name}`)}
                {@const st = status.get(s.name)}
                <Row>
                  {#snippet lead()}<Switch on={s.enabled} onchange={async () => { await api.toggleMcp(s.name); await reload(); }} label="Enable {s.name}" />{/snippet}
                  {#snippet label()}<span class="row-flex"><Dot state={!st ? "idle" : st.text === "Testing…" ? "run" : st.ok ? "ok" : "err"} /><span class="ellipsis" title={s.name}>{s.name}</span></span>{/snippet}
                  {#snippet detail()}<span title={st?.text}>{s.transport} · {s.scope}{st ? ` · ${st.text}` : ""}</span>{/snippet}
                  {#snippet trailing()}
                    <Button kind="plain" onclick={() => test(s)}>Test</Button>
                    <Button kind="plain" icon="close" title="Remove {s.name}" onclick={async () => { await api.removeMcp(s.name); await reload(); }} />
                  {/snippet}
                </Row>
              {/each}
            </Group>
          {:else}
            <Empty title="No servers yet" hint="routee's own server (approvals, opencode subagent) is always loaded." />
          {/if}
        </Card>
        <Card title="Add a server">
          <label for="mcp-add" class="dim t-small">Paste a command, URL, JSON block or a claude mcp add line.</label>
          <textarea id="mcp-add" class="field mono" rows="3" spellcheck="false" placeholder={PLACEHOLDER} style:min-height="84px" bind:value={text} oninput={typed}></textarea>
          <div class="stack">
            {#if failed}<div class="notice err wrap-any">{failed}</div>{/if}
            {#key parsed}
              {#each parsed as s, i (i)}
                {@const envKeys = Object.keys(s.env)}
                {@const target = s.transport === "http" ? s.url : [s.command, ...s.args].join(" ")}
                {@const envId = `env-${s.name}`}
                <div class="detected">
                  <div class="row-flex">
                    <Dot state="ok" /><span class="t-small dim">Detected {s.transport}</span>
                    <input class="field inline" value={s.name} aria-label="Server name" oninput={(e) => (s.name = e.currentTarget.value.trim())} />
                  </div>
                  <div class="mono t-small dim ellipsis" title={target}>{target}</div>
                  {#if envKeys.length}<div class="warn t-small">Needs {envKeys.join(", ")}</div>{/if}
                  <label class="dim t-small" for={envId}>{s.transport === "http" ? "Headers (KEY=value, one per line)" : "Environment (KEY=value, one per line)"}</label>
                  <textarea id={envId} class="field mono" rows="2" style:min-height="52px" value={envKeys.map((k) => `${k}=${s.env[k]}`).join("\n")} onchange={(e) => setEnv(s, e.currentTarget.value)}></textarea>
                </div>
              {/each}
            {/key}
          </div>
          <div class="row-flex wrap">
            <Button kind="primary" onclick={addAndTest}>Add and test</Button>
            <Button onclick={importClaude}>Import from Claude config</Button>
          </div>
        </Card>
      </div>
      <div class="stack-lg">
        <Card title="Skills · {skills.length}">
          {#if skills.length}
            <Group>
              {#each skills as s, i (`${i} ${s.name}`)}
                <Row>
                  {#snippet lead()}<Switch on={s.enabled} onchange={async () => { await api.toggleSkill(s.name); await reload(); await list(); }} label="Enable {s.name}" />{/snippet}
                  {#snippet label()}<span class="ellipsis" title="#{s.name}">#{s.name}</span>{/snippet}
                  {#snippet detail()}<span class="clamp" title={s.description}>{s.description}</span>{/snippet}
                  {#snippet trailing()}
                    <span class="t-small dim src-path" title={s.source}>{s.source}</span>
                    <label class="mini-switch" title="Activate automatically when a chat starts">
                      <span>On start</span>
                      <Switch on={auto.has(s.name)} onchange={() => flipAuto(s.name)} label="Activate {s.name} on start" />
                    </label>
                  {/snippet}
                </Row>
              {/each}
            </Group>
          {:else}
            <Empty title="No skills found" hint="Add one with the steps below." />
          {/if}
          <div class="dim t-small">On-start skills are activated on the first turn of every chat.</div>
        </Card>
        <Card title="Add a skill">
          <div class="dim">Drop a folder with a SKILL.md into</div>
          <div class="mono">~/.routee/skills/<span class="acc">&lt;name&gt;</span>/SKILL.md</div>
          <div class="dim t-small">Skills in ~/.claude/skills are picked up too, and every account sees the same set.</div>
          <div class="row-flex">
            <Button icon="folder" onclick={async () => api.openPath(await api.skillsDir())}>Open skills folder</Button>
            <Button kind="plain" onclick={list}>Rescan</Button>
          </div>
        </Card>
      </div>
    </div>
    <div class="cols">
      <Card title="Command line tools">
        <Group>
          {#each cli as t (t.name)}
            {#snippet version()}<span class="mono t-small">{t.version ?? "found"}</span>{/snippet}
            <Row label={t.name} detail={t.path ? t.path : t.missing === "err" ? "Not found" : "Not installed"} trailing={t.path ? version : undefined} title={t.path ?? undefined}>
              {#snippet lead()}<Dot state={t.path ? "ok" : t.missing} />{/snippet}
            </Row>
          {/each}
        </Group>
        <div class="form">
          <Field id="claude-path" label="claude path" value={config.claude_path} save={(c, v) => (c.claude_path = v.trim() || "claude")} />
          <Field id="oc-path" label="opencode path" value={config.opencode_path} save={(c, v) => (c.opencode_path = v.trim() || "opencode")} />
          <Field id="codex-path" label="codex path" value={config.codex.path} save={(c, v) => (c.codex.path = v.trim() || "codex")} />
        </div>
      </Card>
      <Card title="opencode">
        <Toggle label="opencode on" get={(x) => x.opencode.enabled} set={(x, v) => (x.opencode.enabled = v)} />
        <Toggle label="Claude may hand side tasks to opencode subagents" get={(x) => x.opencode.allow_subagent} set={(x, v) => (x.opencode.allow_subagent = v)} />
        <Toggle label="Send effort as a model variant (#high)" get={(x) => x.opencode.use_variants} set={(x, v) => (x.opencode.use_variants = v)} />
      </Card>
    </div>
  </div>
{/if}
