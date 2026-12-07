// Theme picker: every theme as a miniature of the app in its own colours, plus custom themes
// from ~/.routee/themes/*.toml.
import { api, type Theme } from "../api";
import { clear, h, toast } from "../dom";
import { store } from "../state.svelte";
import { applyTheme } from "../theme";
import { button, card, pageHeader, textInput } from "../ui";

const KEYS = "bg · panel · surface · border · fg · dim · accent · accent2 · ok · warn · err · font · mono · display";

export class ThemesView {
  el = h("div", { class: "page" });

  show() {
    this.render();
  }

  render() {
    clear(this.el);
    const themes = store.themes;
    const current = themes.find((t) => t.name === store.config.theme) ?? themes[0];
    const grid = h("div", { class: "theme-grid", role: "radiogroup", "aria-label": "Themes" },
      ...themes.map((t) => h("button", {
        class: "theme-card", type: "button", role: "radio", "aria-checked": t.name === current?.name ? "true" : "false",
        title: t.name,
        onclick: () => this.pick(t),
      },
        miniature(t),
        h("span", { class: "theme-name" }, h("span", { class: "ellipsis" }, t.name), t.builtin ? null : h("span", { class: "dim t-small" }, "Custom")))));
    this.el.append(h("div", { class: "page-inner" },
      pageHeader("Appearance",
        button("New from current", { onclick: () => { const t = store.themes.find((x) => x.name === store.config.theme) ?? store.themes[0]; if (t) this.saveAs(t); } }),
        button("Open folder", { icon: "folder", onclick: () => store.tools && api.openPath(`${store.tools.routee_home}/themes`) })),
      grid,
      card("Custom themes",
        h("div", null, "Add a ", h("span", { class: "mono" }, "<name>.toml"), " to ", h("span", { class: "mono" }, "~/.routee/themes"), ". It reloads live when you save it."),
        h("div", { class: "dim t-small" }, `Keys: ${KEYS}. Any key you leave out comes from a sensible default.`))));
  }

  private async pick(t: Theme) {
    if (t.name === store.config.theme) return;
    applyTheme(t);
    store.config.theme = t.name;
    for (const el of this.el.querySelectorAll<HTMLElement>(".theme-card")) {
      el.setAttribute("aria-checked", el.title === t.name ? "true" : "false");
    }
    try {
      await api.setTheme(t.name);
    } catch (e) {
      toast(String(e), "err");
    }
    store.notify();
  }

  /** Asks for a name in a small dialog (window.prompt doesn't work in this webview), then saves a copy. */
  private saveAs(from: Theme) {
    const input = textInput({ value: `${from.name}-custom`, ariaLabel: "Theme name" });
    const d = h("dialog", { class: "form-dialog", "aria-label": "New theme" }) as HTMLDialogElement;
    const close = () => { d.close(); d.remove(); };
    const save = async () => {
      const name = input.value.trim();
      if (!name) return;
      try {
        const path = await api.saveTheme({ ...from, name, builtin: false });
        await store.refreshThemes();
        toast(`Saved ${path}`, "ok");
        close();
        this.render();
      } catch (e) {
        toast(String(e), "err");
      }
    };
    d.append(
      h("h2", { class: "t-head" }, "New theme"),
      h("p", { class: "dim dialog-text" }, `A copy of ${from.name} you can edit in ~/.routee/themes.`),
      input,
      h("div", { class: "design-add-row end" },
        button("Cancel", { kind: "plain", onclick: close }),
        button("Save", { kind: "primary", onclick: save })));
    d.addEventListener("cancel", (e) => { e.preventDefault(); close(); });
    d.addEventListener("click", (e) => { if (e.target === d) close(); });
    input.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); save(); } });
    document.body.appendChild(d);
    d.showModal();
    input.select();
  }
}

/** The app in miniature, in the theme's own colours: nav rail, a user bubble, a reply, a meter and an accent pill. */
function miniature(t: Theme) {
  const line = (w: string, color: string) => h("i", { class: "mini-line", style: { width: w, background: color } });
  return h("span", { class: "mini", "aria-hidden": "true", style: { background: t.bg, borderColor: t.border, fontFamily: t.font } },
    h("span", { class: "mini-nav", style: { background: t.panel, borderColor: t.border } },
      h("i", { class: "mini-dot", style: { background: t.accent } }),
      h("i", { class: "mini-dot", style: { background: t.dim } }),
      h("i", { class: "mini-dot", style: { background: t.dim } })),
    h("span", { class: "mini-main" },
      h("span", { class: "mini-bubble", style: { background: t.surface, color: t.fg } }, "Aa"),
      h("span", { class: "mini-reply" }, line("80%", t.fg), line("56%", t.dim)),
      h("span", { class: "mini-meter", style: { background: t.border } }, h("i", { style: { background: t.ok } })),
      h("span", { class: "mini-foot" },
        h("i", { class: "mini-dot", style: { background: t.warn } }),
        h("i", { class: "mini-dot", style: { background: t.err } }),
        h("span", { class: "mini-pill", style: { background: t.accent } }))));
}
