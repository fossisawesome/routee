// Settings: a list of pages on the left, the picked one on the right.
import { clear, h } from "../dom";
import type { SettingsPage } from "../projects";

export const SETTINGS_PAGES: { id: SettingsPage; label: string }[] = [
  { id: "general", label: "General" },
  { id: "appearance", label: "Appearance" },
  { id: "accounts", label: "Accounts" },
  { id: "models", label: "Models" },
  { id: "tools", label: "Tools" },
  { id: "phone", label: "Phone" },
  { id: "advanced", label: "Advanced" },
];

type Page = { el: HTMLElement; show(): unknown };

export class SettingsView {
  el: HTMLElement;
  page: SettingsPage = "general";
  private list = h("nav", { class: "set-nav", "aria-label": "Settings pages" });
  private body = h("div", { class: "set-body" });

  constructor(private pages: Record<SettingsPage, Page>) {
    this.el = h("div", { class: "settings" }, this.list, this.body);
  }

  show(page: SettingsPage = this.page) {
    // A field being typed in saves on blur; taking its page away must not lose it.
    if (this.body.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
    // An unknown name (a dev URL) opens General.
    this.page = this.pages[page] ? page : "general";
    clear(this.list);
    for (const p of SETTINGS_PAGES) {
      this.list.appendChild(h("button", { class: "side-row", "aria-current": p.id === this.page ? "page" : "false", onclick: () => this.show(p.id) }, p.label));
    }
    clear(this.body);
    this.body.appendChild(this.pages[this.page].el);
    this.pages[this.page].show();
  }
}
