<!-- Dev only (npm run dev, ?view=gallery): every shared component in every state, with a theme
     picker, so a change to styles.css can be checked across all themes at once. -->
<script lang="ts">
  import { store } from "../state.svelte";
  import { applyTheme } from "../theme";
  import Badge from "../components/Badge.svelte";
  import Button from "../components/Button.svelte";
  import Card from "../components/Card.svelte";
  import Dot from "../components/Dot.svelte";
  import Empty from "../components/Empty.svelte";
  import Group from "../components/Group.svelte";
  import Meter from "../components/Meter.svelte";
  import Row from "../components/Row.svelte";
  import Select from "../components/Select.svelte";
  import Switch from "../components/Switch.svelte";
  import type { DotState } from "../ui";

  let name = $state(new URLSearchParams(location.search).get("theme") ?? store.config.theme);
  $effect(() => applyTheme(store.themes.find((t) => t.name === name) ?? store.themes[0]));

  let on = $state(true);
  let seg = $state("a");
  const kinds = ["secondary", "primary", "danger", "plain"] as const;
  const dots: DotState[] = ["run", "wait", "ask", "err", "new", "ok", "idle"];
</script>

<div class="gallery" style="padding: var(--s-6); overflow: auto; height: 100%; display: flex; flex-direction: column; gap: var(--s-6); width: 100%;">
  <div class="hstack">
    <h1 class="t-head">Components</h1>
    <span class="spacer"></span>
    <Select width="220px" ariaLabel="Theme" value={name} onchange={(v) => (name = v)}
      options={store.themes.map((t) => ({ value: t.name, label: t.name }))} />
  </div>

  <section class="stack"><h2 class="label">Buttons</h2>
    {#each ["md", "sm"] as const as size (size)}
      <div class="hstack" style="flex-wrap: wrap">
        {#each kinds as kind (kind)}<Button {kind} {size}>{kind}</Button>{/each}
        <Button kind="primary" {size} loading>Loading</Button>
        <Button {size} disabled>Disabled</Button>
        <Button {size} icon="plus" title="Add" />
      </div>
    {/each}
  </section>

  <section class="stack"><h2 class="label">Badges, dots, tooltip</h2>
    <div class="hstack" style="flex-wrap: wrap">
      <Badge>dim</Badge><Badge tone="ok">ok</Badge><Badge tone="warn">warn</Badge><Badge tone="err">err</Badge><Badge tone="acc">acc</Badge>
      {#each dots as d (d)}<Dot state={d} title={d} />{/each}
      <button class="btn" data-tip="Shown on hover or keyboard focus">Tooltip</button>
    </div>
  </section>

  <section class="stack"><h2 class="label">Controls</h2>
    <div class="hstack" style="flex-wrap: wrap">
      <Switch {on} onchange={(v) => (on = v)} label="Demo" />
      <Switch on={false} onchange={() => {}} label="Off" />
      <div class="seg">{#each ["a", "b", "c"] as s (s)}<button aria-pressed={seg === s} onclick={() => (seg = s)}>{s}</button>{/each}</div>
    </div>
    <input class="field" placeholder="Field" />
    <input class="field" value="Disabled" disabled />
    <input class="field" value="Read only" readonly />
    <input class="field" value="Invalid" aria-invalid="true" />
    <Meter pct={30} /><Meter pct={70} tone="warn" /><Meter pct={95} tone="err" />
  </section>

  <section class="stack"><h2 class="label">Surfaces</h2>
    <Group>
      <Row label="A row" detail="With a detail line" />
      <Row label="Current row" current />
    </Group>
    <Card title="Card"><span class="dim">Card body</span></Card>
    <div class="notice">Notice</div><div class="notice err">Error notice</div>
    <Empty title="Nothing here" hint="An empty state" />
  </section>
</div>
