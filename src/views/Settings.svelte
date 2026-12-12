<!-- Settings: a list of pages on the left, the picked one on the right. -->
<script lang="ts">
  import type { Component } from "svelte";
  import { SETTINGS_PAGES, type SettingsPage } from "../projects";
  import { openSettings, settings } from "../settings-state.svelte";
  import Accounts from "./Accounts.svelte";
  import Advanced from "./Advanced.svelte";
  import General from "./General.svelte";
  import Models from "./Models.svelte";
  import Phone from "./Phone.svelte";
  import Themes from "./Themes.svelte";
  import Tools from "./Tools.svelte";
  import Usage from "./Usage.svelte";

  const PAGES: Record<SettingsPage, Component> = {
    general: General,
    appearance: Themes,
    accounts: Accounts,
    usage: Usage,
    models: Models,
    tools: Tools,
    phone: Phone,
    advanced: Advanced,
  };
</script>

<nav class="set-nav" aria-label="Settings pages">
  {#each SETTINGS_PAGES as p (p.id)}
    <button class="side-row" aria-current={p.id === settings.page ? "page" : "false"} onclick={() => openSettings(p.id)}>{p.label}</button>
  {/each}
</nav>
<div class="set-body">
  {#if settings.visit}
    <!-- Each page has its own scroller, so opening another starts at the top. -->
    {#key settings.page}
      {@const Page = PAGES[settings.page]}
      <div class="page">{#key settings.visit}<Page />{/key}</div>
    {/key}
  {/if}
</div>
