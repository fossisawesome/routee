// Which settings page is open.
import { flushSync } from "svelte";
import { SETTINGS_PAGES, type SettingsPage } from "./projects";

class SettingsState {
  page = $state<SettingsPage>("general");
  /** Bumped to build the page again; 0 until settings are first opened. */
  visit = $state(0);
}

export const settings = new SettingsState();

export function openSettings(page: SettingsPage = settings.page) {
  // A field being typed in saves on blur; taking its page away must not lose it.
  const focused = document.activeElement as HTMLElement | null;
  if (focused?.closest(".set-body")) focused.blur();
  // An unknown name (a dev URL) opens General.
  settings.page = SETTINGS_PAGES.some((p) => p.id === page) ? page : "general";
  settings.visit++;
  flushSync();
}
