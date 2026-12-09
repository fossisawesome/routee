<!-- Theme picker: every theme as a miniature of the app in its own colours, plus custom themes
     from ~/.routee/themes/*.toml. -->
<script lang="ts">
  import { flushSync, mount, onDestroy, unmount, untrack } from "svelte";
  import { api, type Theme } from "../api";
  import Button from "../components/Button.svelte";
  import Card from "../components/Card.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import ThemeDialog from "../components/ThemeDialog.svelte";
  import ThemeMini from "../components/ThemeMini.svelte";
  import { layer } from "../modal";
  import { toast } from "../toasts.svelte";
  import { store } from "../state.svelte";
  import { applyTheme } from "../theme";

  const KEYS = "bg · panel · surface · border · fg · dim · accent · accent2 · ok · warn · err · font · mono · display";

  let themes = $state.raw(untrack(() => store.themes));
  let picked = $state(untrack(() => store.config.theme));
  const current = $derived(themes.find((t) => t.name === picked) ?? themes[0]);

  /** The name dialog, while it is open. */
  let naming: Record<string, any> | null = null;

  async function pick(t: Theme) {
    if (t.name === store.config.theme) return;
    applyTheme(t);
    store.config.theme = t.name;
    picked = t.name;
    try {
      await store.write(() => api.setTheme(t.name));
      // A save queued ahead of this one reloaded the config with the old name.
      store.config.theme = t.name;
    } catch (e) {
      toast(String(e), "err");
    }
    store.notify();
  }

  function dismiss() {
    if (naming) unmount(naming);
    naming = null;
  }
  onDestroy(dismiss);

  function newFromCurrent() {
    const t = store.themes.find((x) => x.name === store.config.theme) ?? store.themes[0];
    if (!t || naming) return;
    naming = mount(ThemeDialog, { target: layer(), props: { of: t.name, save: (name: string) => save(t, name), closed: dismiss } });
    flushSync();
  }

  async function save(from: Theme, name: string) {
    try {
      const path = await api.saveTheme({ ...from, name, builtin: false });
      await store.refreshThemes();
      toast(`Saved ${path}`, "ok");
      themes = store.themes;
      return true;
    } catch (e) {
      toast(String(e), "err");
      return false;
    }
  }
</script>

<div class="page-inner">
  <PageHeader title="Appearance">
    <Button onclick={newFromCurrent}>New from current</Button>
    <Button icon="folder" onclick={() => store.tools && api.openPath(`${store.tools.routee_home}/themes`)}>Open folder</Button>
  </PageHeader>
  <div class="theme-grid" role="radiogroup" aria-label="Themes">
    {#each themes as t, i (`${i} ${t.name}`)}
      <button class="theme-card" type="button" role="radio" aria-checked={t.name === current?.name} title={t.name} onclick={() => pick(t)}>
        <ThemeMini theme={t} />
        <span class="theme-name"><span class="ellipsis">{t.name}</span>{#if !t.builtin}<span class="dim t-small">Custom</span>{/if}</span>
      </button>
    {/each}
  </div>
  <Card title="Custom themes">
    <div>Add a <span class="mono">&lt;name&gt;.toml</span> to <span class="mono">~/.routee/themes</span>. It reloads live when you save it.</div>
    <div class="dim t-small">Keys: {KEYS}. Any key you leave out comes from a sensible default.</div>
  </Card>
</div>
