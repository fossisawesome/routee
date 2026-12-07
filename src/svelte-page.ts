// Gives a Svelte page the shape the settings frame expects. Shown again, it starts afresh, as the
// pages it replaces did.
import { mount, unmount, type Component } from "svelte";
import { h } from "./dom";

export function sveltePage(component: Component): { el: HTMLElement; show(): void } {
  const el = h("div", { class: "page" });
  let live: Record<string, unknown> | null = null;
  return {
    el,
    show() {
      const top = el.scrollTop;
      if (live) unmount(live);
      live = mount(component, { target: el });
      el.scrollTop = top;
    },
  };
}
