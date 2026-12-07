// The Tools page: MCP servers, skills, the CLIs routee runs and opencode's options.
import { api, type McpServer, type Skill } from "../api";
import { clear, h, toast } from "../dom";
import { store } from "../state.svelte";
import { button, card, dot, empty, group, pageHeader, row, switchEl } from "../ui";
import { field, toggle } from "./common";

export class ExtensionsView {
  el = h("div", { class: "page" });
  private skills: Skill[] = [];
  private parsed: McpServer[] = [];
  private status = new Map<string, { ok: boolean; text: string }>();

  async show() {
    this.skills = await api.listSkills();
    this.render();
  }

  render() {
    const top = this.el.scrollTop;
    clear(this.el);
    this.el.append(h("div", { class: "page-inner" },
      pageHeader("Tools"),
      h("div", { class: "cols" },
        h("div", { class: "stack-lg" }, this.mcpListBox(), this.addMcpBox()),
        h("div", { class: "stack-lg" }, this.skillsBox(), this.addSkillBox())),
      h("div", { class: "cols" }, this.cliBox(), this.opencodeBox())));
    this.el.scrollTop = top;
  }

  private cliBox() {
    const cfg = store.config;
    const t = store.tools;
    const status = (name: string, path: string | null | undefined, version: string | null | undefined, missing: "err" | "idle") =>
      row({ lead: dot(path ? "ok" : missing), label: name, detail: path ? path : missing === "err" ? "Not found" : "Not installed", trailing: path ? h("span", { class: "mono t-small" }, version ?? "found") : null, title: path ?? undefined });
    return card("Command line tools",
      group(
        status("Claude Code", t?.claude_path, t?.claude_version, "err"),
        status("opencode", t?.opencode_path, t?.opencode_version, "err"),
        status("Codex", t?.codex_path, t?.codex_version, "idle")),
      h("div", { class: "form" },
        ...field("claude-path", "claude path", cfg.claude_path, (c, v) => (c.claude_path = v.trim() || "claude")),
        ...field("oc-path", "opencode path", cfg.opencode_path, (c, v) => (c.opencode_path = v.trim() || "opencode")),
        ...field("codex-path", "codex path", cfg.codex.path, (c, v) => (c.codex.path = v.trim() || "codex"))));
  }

  private opencodeBox() {
    return card("opencode",
      toggle("opencode on", (x) => x.opencode.enabled, (x, v) => (x.opencode.enabled = v)),
      toggle("Claude may hand side tasks to opencode subagents", (x) => x.opencode.allow_subagent, (x, v) => (x.opencode.allow_subagent = v)),
      toggle("Send effort as a model variant (#high)", (x) => x.opencode.use_variants, (x, v) => (x.opencode.use_variants = v)));
  }

  private addMcpBox() {
    const input = h("textarea", {
      id: "mcp-add", class: "field", rows: 3, spellcheck: "false",
      placeholder: "npx -y @modelcontextprotocol/server-github\nhttps://mcp.example.com/mcp\n{\"mcpServers\": {...}}",
      style: { minHeight: "84px" },
    }) as HTMLTextAreaElement;
    input.classList.add("mono");
    const preview = h("div", { class: "stack" });
    const showParsed = () => {
      clear(preview);
      for (const s of this.parsed) {
        const envKeys = Object.keys(s.env);
        const target = s.transport === "http" ? s.url : [s.command, ...s.args].join(" ");
        preview.appendChild(h("div", { class: "detected" },
          h("div", { class: "row-flex" }, dot("ok"), h("span", { class: "t-small dim" }, `Detected ${s.transport}`),
            h("input", {
              class: "field inline", value: s.name, "aria-label": "Server name",
              oninput: (e: Event) => (s.name = (e.target as HTMLInputElement).value.trim()),
            })),
          h("div", { class: "mono t-small dim ellipsis", title: target }, target),
          envKeys.length ? h("div", { class: "warn t-small" }, `Needs ${envKeys.join(", ")}`) : null,
          h("label", { class: "dim t-small", for: `env-${s.name}` }, s.transport === "http" ? "Headers (KEY=value, one per line)" : "Environment (KEY=value, one per line)"),
          h("textarea", {
            id: `env-${s.name}`, class: "field mono", rows: 2, style: { minHeight: "52px" },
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
        preview.appendChild(h("div", { class: "notice err wrap-any" }, String(e)));
      }
    };
    input.addEventListener("input", () => {
      clearTimeout((input as any)._t);
      (input as any)._t = setTimeout(parse, 250);
    });
    return card("Add a server",
      h("label", { for: "mcp-add", class: "dim t-small" }, "Paste a command, URL, JSON block or a claude mcp add line."),
      input, preview,
      h("div", { class: "row-flex wrap" },
        button("Add and test", {
          kind: "primary",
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
        }),
        button("Import from Claude config", {
          onclick: async () => {
            const found = await api.importClaudeMcp();
            if (!found.length) return toast("No servers in ~/.claude.json", "dim");
            await api.addMcp(found);
            store.config = await api.getConfig();
            toast(`Imported ${found.length} server${found.length === 1 ? "" : "s"}`, "ok");
            this.render();
          },
        })));
  }

  private async test(s: McpServer) {
    this.status.set(s.name, { ok: true, text: "Testing…" });
    this.render();
    const r = await api.testMcp(s);
    this.status.set(s.name, r.ok ? { ok: true, text: `${r.tools.length} tools` } : { ok: false, text: r.error ?? "failed" });
    this.render();
  }

  private mcpListBox() {
    const list = store.config.mcp_servers;
    return card(`MCP servers · ${list.length}`,
      list.length ? group(...list.map((s) => {
        const st = this.status.get(s.name);
        return row({
          lead: switchEl(s.enabled, async () => { await api.toggleMcp(s.name); store.config = await api.getConfig(); this.render(); }, `Enable ${s.name}`),
          label: h("span", { class: "row-flex" }, dot(!st ? "idle" : st.text === "Testing…" ? "run" : st.ok ? "ok" : "err"), h("span", { class: "ellipsis", title: s.name }, s.name)),
          detail: h("span", { title: st?.text }, `${s.transport} · ${s.scope}`, st ? ` · ${st.text}` : ""),
          trailing: [
            button("Test", { kind: "plain", onclick: () => this.test(s) }),
            button("", { kind: "plain", icon: "close", title: `Remove ${s.name}`, onclick: async () => { await api.removeMcp(s.name); store.config = await api.getConfig(); this.render(); } }),
          ],
        });
      })) : empty("No servers yet", "routee's own server (approvals, opencode subagent) is always loaded."));
  }

  private skillsBox() {
    const auto = new Set(store.config.skills.autoload);
    return card(`Skills · ${this.skills.length}`,
      this.skills.length ? group(...this.skills.map((s) =>
        row({
          lead: switchEl(s.enabled, async () => { await api.toggleSkill(s.name); store.config = await api.getConfig(); this.show(); }, `Enable ${s.name}`),
          label: h("span", { class: "ellipsis", title: `#${s.name}` }, `#${s.name}`),
          detail: h("span", { class: "clamp", title: s.description }, s.description),
          trailing: [
            h("span", { class: "t-small dim src-path", title: s.source }, s.source),
            h("label", { class: "mini-switch", title: "Activate automatically when a chat starts" }, h("span", null, "On start"),
              switchEl(auto.has(s.name), () => store.saveConfig((c) => {
                const set = new Set(c.skills.autoload);
                set.has(s.name) ? set.delete(s.name) : set.add(s.name);
                c.skills.autoload = [...set];
              }), `Activate ${s.name} on start`)),
          ],
        }))) : empty("No skills found", "Add one with the steps below."),
      h("div", { class: "dim t-small" }, "On-start skills are activated on the first turn of every chat."));
  }

  private addSkillBox() {
    return card("Add a skill",
      h("div", { class: "dim" }, "Drop a folder with a SKILL.md into"),
      h("div", { class: "mono" }, "~/.routee/skills/", h("span", { class: "acc" }, "<name>"), "/SKILL.md"),
      h("div", { class: "dim t-small" }, "Skills in ~/.claude/skills are picked up too, and every account sees the same set."),
      h("div", { class: "row-flex" },
        button("Open skills folder", { icon: "folder", onclick: async () => api.openPath(await api.skillsDir()) }),
        button("Rescan", { kind: "plain", onclick: () => this.show() })));
  }
}
