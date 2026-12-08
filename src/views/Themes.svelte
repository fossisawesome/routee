<!-- Theme picker: every theme as a miniature of the app in its own colours, plus custom themes
     from ~/.routee/themes/*.toml. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { api, type Theme } from "../api";
  import Button from "../components/Button.svelte";
  import Card from "../components/Card.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import ThemeMini from "../components/ThemeMini.svelte";
  import { toast } from "../toasts.svelte";
  import { store } from "../state.svelte";
  import { applyTheme } from "../theme";

  const KEYS = "bg · panel · surface · border · fg · dim · accent · accent2 · ok · warn · err · font · mono · display";

  let themes = $state.raw(untrack(() => store.themes));
  let picked = $state(untrack(() => store.config.theme));
  const current = $derived(themes.find((t) => t.name === picked) ?? themes[0]);

  /** The theme being copied while the name dialog is open. */
  let from = $state.raw<Theme | null>(null);
  let name = $state("");
  let dialog = $state<HTMLDialogElement>();

  async function pick(t: Theme) {
    if (t.name === store.config.theme) return;
    applyTheme(t);
    store.config.theme = t.name;
    picked = t.name;
    try {
      await api.setTheme(t.name);
    } catch (e) {
      toast(String(e), "err");
    }
    store.notify();
  }

  function newFromCurrent() {
    const t = store.themes.find((x) => x.name === store.config.theme) ?? store.themes[0];
    if (!t) return;
    name = `${t.name}-custom`;
    from = t;
  }

  /** Asks for a name in a small dialog (window.prompt doesn't work in this webview). */
  function open(d: HTMLDialogElement) {
    d.showModal();
    d.querySelector("input")?.select();
  }

  function close() {
    // Closing before removing gives focus back to where it was.
    dialog?.close();
    from = null;
  }

  async function save() {
    const copy = name.trim();
    if (!copy || !from) return;
    try {
      const path = await api.saveTheme({ ...from, name: copy, builtin: false });
      await store.refreshThemes();
      toast(`Saved ${path}`, "ok");
      close();
      themes = store.themes;
    } catch (e) {
      toast(String(e), "err");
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

{#if from}
  <!-- Esc is the dialog's cancel; a click outside lands on the dialog itself. -->
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
  <dialog bind:this={dialog} {@attach open} class="form-dialog" aria-label="New theme" oncancel={(e) => { e.preventDefault(); close(); }} onclick={(e) => e.target === dialog && close()}>
    <h2 class="t-head">New theme</h2>
    <p class="dim dialog-text">A copy of {from.name} you can edit in ~/.routee/themes.</p>
    <input class="field" type="text" bind:value={name} aria-label="Theme name" onkeydown={(e) => { if (e.key === "Enter") { e.preventDefault(); save(); } }} />
    <div class="design-add-row end">
      <Button kind="plain" onclick={close}>Cancel</Button>
      <Button kind="primary" onclick={save}>Save</Button>
    </div>
  </dialog>
{/if}
