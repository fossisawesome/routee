// Theme picker with a live preview, and "save as" for custom themes.
import { api, type Theme } from "../api";
import { box, clear, h, span, toast } from "../dom";
import { store } from "../state";
import { applyTheme } from "../theme";

export class ThemesView {
  el = h("div", { class: "view" });
  private picked: string | null = null;

  show() {
    this.picked = store.config.theme;
    this.render();
  }

  render() {
    clear(this.el);
    const themes = store.themes;
    const cur = themes.find((t) => t.name === this.picked) ?? themes[0];
    const list = box("themes", null,
      themes.map((t) => h("button", {
        class: "theme-row", "aria-current": t.name === cur?.name ? "true" : "false",
        onclick: async () => {
          this.picked = t.name;
          applyTheme(t);
          await api.setTheme(t.name);
          store.config.theme = t.name;
          store.notify();
          this.render();
        },
      },
        span(t.name === cur?.name ? "acc" : "dim", t.name === cur?.name ? "▸" : " "),
        h("span", { style: { flex: "1 1 auto" } }, t.name, t.builtin ? null : span("dim", " · custom")),
        h("span", { class: "swatches", "aria-hidden": "true" },
          ...[t.bg, t.accent, t.accent2, t.ok].map((c) => h("span", { style: { background: c } }))))));
    const custom = box("custom", null,
      h("div", { class: "dim" }, "~/.routee/themes/<name>.toml · reloads live on save"),
      h("div", { class: "dim" }, "bg · panel · border · fg · dim · accent · accent2 · ok · warn · err · font"),
      h("div", { class: "row" },
        h("button", {
          class: "btn",
          onclick: async () => {
            if (!cur) return;
            const name = prompt("Name for the new theme", `${cur.name}-custom`);
            if (!name) return;
            const path = await api.saveTheme({ ...cur, name, builtin: false });
            await store.refreshThemes();
            toast(`saved ${path}`, "ok");
            this.render();
          },
        }, "new from current"),
        h("button", { class: "btn", onclick: () => store.tools && api.openPath(`${store.tools.routee_home}/themes`) }, "open folder")));
    this.el.append(
      h("div", { class: "col", style: { flex: "1 1 300px", maxWidth: "380px" } }, list, custom),
      h("div", { class: "col", style: { flex: "999 1 520px" } }, box(`preview · ${cur?.name ?? ""}`, null, cur ? preview(cur) : null)),
    );
  }
}

function preview(t: Theme) {
  const c = (color: string, ...kids: (Node | string)[]) => h("span", { style: { color } }, ...kids);
  return h("div", { class: "preview", style: { background: t.bg, color: t.fg, borderColor: t.border, fontFamily: t.font } },
    h("div", { class: "row", style: { padding: "8px 14px", borderBottom: `1px solid ${t.border}` } },
      h("span", { style: { color: t.accent, fontWeight: "700" } }, "routee"), c(t.dim, "~/projects/shop-api")),
    h("div", { style: { padding: "16px", display: "flex", flexDirection: "column", gap: "10px" } },
      h("div", null, c(t.accent, "> "), "why does the checkout test flake on CI"),
      c(t.accent2, "◆ router judge · strong → deepseek free · effort high"),
      h("div", null, c(t.ok, "● "), "Grep ", c(t.dim, "\"sleep(\" in tests/ · 6 matches")),
      h("div", null, c(t.ok, "● "), "Edit ", c(t.dim, "tests/checkout.rs "), c(t.ok, "+8 "), c(t.err, "−2")),
      c(t.warn, "⚠ acct-1 at 95% · will switch to acct-2 on next limit"),
      h("div", null, "The test races the payment mock. I replaced the fixed sleep with a wait on the mock's ready signal.")),
    h("div", { style: { margin: "0 16px 16px", border: `1px solid ${t.accent}`, padding: "8px 10px", color: t.dim } }, "> ask, /command, /opus"),
    h("div", { class: "row", style: { padding: "6px 14px", background: t.panel, borderTop: `1px solid ${t.border}`, color: t.dim } },
      h("span", null, "⏵⏵ accept edits"), h("span", null, "ctx 31k"), h("span", null, "acct-1")));
}
