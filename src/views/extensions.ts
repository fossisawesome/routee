// MCP servers and skills.
import { api, type McpServer, type Skill } from "../api";
import { box, clear, h, span, toast } from "../dom";
import { store } from "../state";

export class ExtensionsView {
  el = h("div", { class: "view" });
  private skills: Skill[] = [];
  private parsed: McpServer[] = [];
  private status = new Map<string, { ok: boolean; text: string }>();

  async show() {
    this.skills = await api.listSkills();
    this.render();
  }

  render() {
    clear(this.el);
    this.el.append(
      h("div", { class: "col" }, this.addMcpBox(), this.mcpListBox()),
      h("div", { class: "col" }, this.skillsBox(), this.addSkillBox()),
    );
  }

  private addMcpBox() {
    const input = h("textarea", {
      id: "mcp-add", class: "field", rows: 3, spellcheck: "false",
      placeholder: "npx -y @modelcontextprotocol/server-github\nhttps://mcp.example.com/mcp\n{\"mcpServers\": {...}}",
      style: { minHeight: "70px" },
    }) as HTMLTextAreaElement;
    const preview = h("div", { class: "col", style: { gap: "4px", flexBasis: "auto" } });
    const showParsed = () => {
      clear(preview);
      for (const s of this.parsed) {
        const envKeys = Object.keys(s.env);
        preview.appendChild(h("div", { class: "row" },
          span("dim", "detected"), span("ok", s.transport),
          span("dim", "name"), h("input", {
            class: "field", value: s.name, "aria-label": "server name", style: { width: "140px" },
            oninput: (e: Event) => (s.name = (e.target as HTMLInputElement).value.trim()),
          }),
          span("dim", s.transport === "http" ? s.url : [s.command, ...s.args].join(" ")),
          envKeys.length ? span("warn", `env ${envKeys.join(", ")}`) : null));
        preview.appendChild(h("div", { class: "row" },
          h("label", { class: "dim", for: `env-${s.name}` }, "env (KEY=value, one per line)"),
          h("textarea", {
            id: `env-${s.name}`, class: "field", rows: 2, style: { minHeight: "48px" },
            value: envKeys.map((k) => `${k}=${s.env[k]}`).join("\n"),
            onchange: (e: Event) => {
              const env: Record<string, string> = {};
              for (const line of (e.target as HTMLTextAreaElement).value.split("\n")) {
                const i = line.indexOf("=");
                if (i > 0) env[line.slice(0, i).trim()] = line.slice(i + 1).trim();
              }
              if (s.transport === "http") s.headers = env;
              else s.env = env;
            },
          })));
      }
    };
    const parse = async () => {
      try {
        this.parsed = await api.parseMcp(input.value);
        showParsed();
      } catch (e) {
        this.parsed = [];
        clear(preview);
        preview.appendChild(span("err", String(e)));
      }
    };
    input.addEventListener("input", () => {
      clearTimeout((input as any)._t);
      (input as any)._t = setTimeout(parse, 250);
    });
    return box("add mcp", { class: "focus" },
      h("label", { for: "mcp-add", class: "dim" }, "paste a command, URL, JSON block or a `claude mcp add` line"),
      input, preview,
      h("div", { class: "row" },
        h("button", {
          class: "btn solid",
          onclick: async () => {
            if (!this.parsed.length) await parse();
            if (!this.parsed.length) return;
            await api.addMcp(this.parsed);
            store.config = await api.getConfig();
            const added = this.parsed;
            this.parsed = [];
            input.value = "";
            this.render();
            for (const s of added) this.test(s);
          },
        }, "add + test"),
        h("button", {
          class: "btn",
          onclick: async () => {
            const found = await api.importClaudeMcp();
            if (!found.length) return toast("no servers in ~/.claude.json", "dim");
            await api.addMcp(found);
            store.config = await api.getConfig();
            toast(`imported ${found.length} server(s)`, "ok");
            this.render();
          },
        }, "import from claude config")));
  }

  private async test(s: McpServer) {
    this.status.set(s.name, { ok: true, text: "testing…" });
    this.render();
    const r = await api.testMcp(s);
    this.status.set(s.name, r.ok ? { ok: true, text: `${r.tools.length} tools` } : { ok: false, text: r.error ?? "failed" });
    this.render();
  }

  private mcpListBox() {
    const list = store.config.mcp_servers;
    return box(`mcp servers · ${list.length}`, null,
      list.length ? list.map((s) => {
        const st = this.status.get(s.name);
        return h("div", { class: "row", style: { gap: "8px" } },
          h("button", {
            class: "check", role: "switch", "aria-checked": s.enabled ? "true" : "false", "aria-label": `enable ${s.name}`,
            onclick: async () => { await api.toggleMcp(s.name); store.config = await api.getConfig(); this.render(); },
          }, span("mark", s.enabled ? "[x]" : "[ ]")),
          span(st && !st.ok ? "err" : "ok", "●"), span("", s.name),
          span("dim", `${s.transport} · ${s.scope}`), st ? span(st.ok ? "dim" : "err", st.text) : null,
          span("spacer"),
          h("button", { class: "link", onclick: () => this.test(s) }, "test"),
          h("button", {
            class: "link",
            onclick: async () => { await api.removeMcp(s.name); store.config = await api.getConfig(); this.render(); },
          }, "remove"));
      }) : span("dim", "none yet · routee's own server (approvals, opencode subagent) is always loaded"));
  }

  private skillsBox() {
    const auto = new Set(store.config.skills.autoload);
    return box(`skills · ${this.skills.length}`, null,
      this.skills.length ? this.skills.map((s) =>
        h("div", { class: "row", style: { gap: "8px", flexWrap: "nowrap" } },
          h("button", {
            class: "check", role: "switch", "aria-checked": s.enabled ? "true" : "false", "aria-label": `enable ${s.name}`,
            onclick: async () => { await api.toggleSkill(s.name); store.config = await api.getConfig(); this.show(); },
          }, span("mark", s.enabled ? "[x]" : "[ ]"), ` #${s.name}`),
          span("dim", s.description.slice(0, 70)),
          span("spacer"),
          span("dim", s.source),
          h("button", {
            class: "check", role: "switch", "aria-checked": auto.has(s.name) ? "true" : "false",
            title: "activate automatically when a session starts",
            onclick: () => store.saveConfig((c) => {
              const set = new Set(c.skills.autoload);
              set.has(s.name) ? set.delete(s.name) : set.add(s.name);
              c.skills.autoload = [...set];
            }).then(() => this.render()),
          }, span("mark", auto.has(s.name) ? "[x]" : "[ ]"), " on start"))) : span("dim", "no skills found"),
      h("div", { class: "dim", style: { marginTop: "6px" } }, "\"on start\" skills are activated on the first turn of every session."));
  }

  private addSkillBox() {
    return box("add skill", null,
      h("div", { class: "dim" }, "drop a folder with a SKILL.md into"),
      h("div", null, "~/.routee/skills/", span("acc", "<name>"), "/SKILL.md"),
      h("div", { class: "dim" }, "skills in ~/.claude/skills are picked up too, and every account sees the same set"),
      h("div", { class: "row" },
        h("button", { class: "btn", onclick: async () => api.openPath(await api.skillsDir()) }, "open skills folder"),
        h("button", { class: "btn", onclick: () => this.show() }, "rescan")));
  }
}
