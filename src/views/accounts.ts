// Claude and Codex subscription accounts, failover policy, model APIs and tool paths.
import { ask } from "@tauri-apps/plugin-dialog";
import { api, type AccountView, type ApiProvider, type CodexAccount, type CodexStatus, type ProviderStatus } from "../api";
import { clear, h, kfmt, toast, until } from "../dom";
import { store } from "../state";
import { button, card, dot, empty, group, icon, meter, pageHeader, row, switchEl } from "../ui";
import { field, toggle } from "./common";

/** Small up/down reorder buttons. */
function reorder(name: string, up: () => void, down: () => void) {
  const b = (dir: "up" | "down", fn: () => void) => {
    const el = button("", { kind: "plain", title: `Move ${name} ${dir}`, onclick: fn });
    el.classList.add("icon");
    const i = icon("chevron", 14);
    i.style.transform = dir === "up" ? "rotate(-90deg)" : "rotate(90deg)";
    el.appendChild(i);
    return el;
  };
  return h("span", { class: "reorder" }, b("up", up), b("down", down));
}

export class AccountsView {
  el = h("div", { class: "page" });

  show() {
    this.render();
  }

  render() {
    const top = this.el.scrollTop;
    clear(this.el);
    const cfg = store.config;

    const addName = h("input", { id: "acct-name", class: "field", placeholder: "Name, e.g. work", style: { width: "180px" } });
    const addPlan = h("select", { id: "acct-plan", class: "field", style: { width: "130px" }, "aria-label": "Plan" },
      ...["pro", "max 5x", "max 20x", "team", "enterprise"].map((p) => h("option", { value: p }, p)));
    const addBudget = h("input", { id: "acct-budget", class: "field", type: "number", placeholder: "5h token budget", style: { width: "160px" }, "aria-label": "5h token budget" });

    this.el.append(h("div", { class: "page-inner" },
      pageHeader("Accounts"),
      card("Claude subscriptions · failover order",
        store.accounts.length ? group(...store.accounts.map((a, i) => this.row(a, i))) : empty("No accounts yet", "Add one below, then sign it in."),
        h("div", { class: "row-flex wrap" },
          addName, addPlan, addBudget,
          button("Add account", {
            kind: "primary", icon: "plus",
            onclick: async () => {
              const a = await api.addAccount(addName.value, addPlan.value, Number(addBudget.value) || 0);
              await store.refreshAccounts();
              toast(`Added ${a.name} · sign it in next`, "ok");
              this.render();
            },
          })),
        h("div", { class: "dim t-small" },
          "Each account gets its own Claude config folder. Sign in opens a terminal there; run /login in it. routee never reads your credentials. ",
          "Usage is estimated from routee's own token counts; set a 5h budget to get a percentage and early switching.")),

      h("div", { class: "cols" },
        card("Failover",
          toggle("Switch automatically when a limit is hit", (c) => c.failover.auto_switch, (c, v) => (c.failover.auto_switch = v)),
          toggle("Carry session context to the next account", (c) => c.failover.carry_context, (c, v) => (c.failover.carry_context = v)),
          toggle("Continue on other models when every account is limited", (c) => c.failover.opencode_fallback, (c, v) => (c.failover.opencode_fallback = v)),
          toggle("Wait for a limit to reset when nothing else can take the turn", (c) => c.failover.wait_for_reset, (c, v) => (c.failover.wait_for_reset = v)),
          h("div", { class: "form" },
            ...field("early", "Switch early at %", cfg.failover.switch_early_pct, (c, v) => (c.failover.switch_early_pct = clampInt(v, 0, 100)), { type: "number", width: "100px" }),
            ...field("cool", "Cooldown (minutes)", cfg.failover.cooldown_minutes, (c, v) => (c.failover.cooldown_minutes = clampInt(v, 1, 1440)), { type: "number", width: "100px" }),
            h("label", { for: "order" }, "Order"),
            h("select", {
              id: "order", class: "field", style: { width: "160px" },
              onchange: (e: Event) => store.saveConfig((c) => (c.failover.order = (e.target as HTMLSelectElement).value)),
            }, ...["priority", "round-robin", "least-used"].map((o) => h("option", { value: o, selected: cfg.failover.order === o ? "" : undefined }, o))))),
        this.toolsBox()),

      this.codexBox(),
      this.providersBox()));
    this.el.scrollTop = top;
  }

  private toolsBox() {
    const cfg = store.config;
    const t = store.tools;
    const status = (name: string, path: string | null | undefined, version: string | null | undefined, missing: "err" | "idle") =>
      row({ lead: dot(path ? "ok" : missing), label: name, detail: path ? path : missing === "err" ? "Not found" : "Not installed", trailing: path ? h("span", { class: "mono t-small" }, version ?? "found") : null, title: path ?? undefined });
    return card("Tools",
      group(
        status("Claude Code", t?.claude_path, t?.claude_version, "err"),
        status("opencode", t?.opencode_path, t?.opencode_version, "err"),
        status("Codex", t?.codex_path, t?.codex_version, "idle")),
      h("div", { class: "form" },
        ...field("claude-path", "claude path", cfg.claude_path, (c, v) => (c.claude_path = v.trim() || "claude")),
        ...field("oc-path", "opencode path", cfg.opencode_path, (c, v) => (c.opencode_path = v.trim() || "opencode")),
        ...field("codex-path", "codex path", cfg.codex.path, (c, v) => (c.codex.path = v.trim() || "codex"))),
      h("div", { class: "dim t-small wrap-any" }, `Data folder: ${t?.routee_home ?? ""}`));
  }

  /** OpenAI's Codex CLI with one or more ChatGPT accounts, each signed in through Codex itself. */
  private codexBox() {
    const cfg = store.config;
    const list = h("div");
    const note = h("div", { class: "notice", hidden: true });
    const save = (mut: (l: CodexAccount[]) => void) => store.saveConfig((c) => mut(c.codex.accounts)).then(() => this.render());
    const fill = (status: CodexStatus[]) => {
      clear(list);
      const now = Date.now() / 1000;
      if (!cfg.codex.accounts.length) { list.appendChild(empty("No Codex accounts", "Add one below, then sign it in.")); return; }
      list.appendChild(group(...cfg.codex.accounts.map((a, i) => {
        const st = status.find((s) => s.id === a.id);
        const info = st?.info;
        const limited = !!st?.limited_until && st.limited_until > now;
        let state: string, tone: "ok" | "wait" | "err" | "idle";
        if (!st) [state, tone] = ["Checking…", "idle"];
        else if (!st.installed) [state, tone] = ["Codex CLI not installed", "idle"];
        else if (limited && st.last_error === "not signed in") [state, tone] = ["Not signed in", "wait"];
        else if (limited) [state, tone] = [`Limited · resets ${until(st.limited_until!)}${st.limit_estimated ? " (estimate)" : ""}`, "err"];
        else if (info?.signed_in === true) [state, tone] = [[info.email, info.plan].filter(Boolean).join(" · ") || "Signed in", "ok"];
        else if (info?.signed_in === false) [state, tone] = ["Not signed in", "wait"];
        else [state, tone] = ["Sign-in state unknown", "idle"];
        const pct = info?.used_pct;
        const signIn = button("Sign in", {
          kind: "plain",
          onclick: async () => {
            signIn.textContent = "Finish in your browser…";
            signIn.disabled = true;
            try {
              const how = await api.codexLogin(a.id);
              toast(how === "terminal" ? "This Codex has no app-server: sign in in the terminal that opened" : `${a.name} is signed in`, "ok");
            } catch (e) {
              toast(String(e), "err");
            }
            this.render();
          },
        });
        const signOut = button("Sign out", {
          kind: "plain",
          onclick: async () => {
            if (await ask(`Sign ${a.name} out of Codex?`, { title: "Sign out", kind: "warning" })) this.act(api.codexLogout(a.id), `${a.name} signed out`);
          },
        });
        const name = h("input", {
          class: "field inline", value: a.name, "aria-label": "Account name",
          onchange: (e: Event) => save((l) => (l[i].name = (e.target as HTMLInputElement).value.trim() || "Codex")),
        });
        return row({
          lead: h("span", { class: "order" }, String(i + 1)),
          label: name,
          detail: h("span", { class: "row-flex" }, dot(tone), h("span", { class: "ellipsis", title: st?.last_error ?? state }, state), h("span", { class: "dim", title: a.home ?? "" }, a.home ? "· own folder" : "· ~/.codex")),
          trailing: [
            st ? h("span", { class: "usage" }, pct != null ? [meter(pct, { tone: limited ? "err" : pct > 80 ? "warn" : undefined }), h("span", { class: "t-small" }, `${Math.round(pct)}%`)] : h("span", { class: "t-small" }, `${kfmt(st.window_tokens)} tokens`)) : null,
            info?.signed_in ? signOut : signIn,
            reorder(a.name, () => i > 0 && save((l) => l.splice(i - 1, 0, ...l.splice(i, 1))), () => i < cfg.codex.accounts.length - 1 && save((l) => l.splice(i + 1, 0, ...l.splice(i, 1)))),
            switchEl(a.enabled, () => save((l) => (l[i].enabled = !l[i].enabled)), `Use ${a.name}`),
            a.home ? button("", {
              kind: "plain", icon: "close", title: `Remove ${a.name}`,
              onclick: async () => {
                if (await ask(`Remove ${a.name} from routee? Its folder (and sign-in) stays on disk: ${a.home}`, { title: "Remove account", kind: "warning" })) save((l) => l.splice(i, 1));
              },
            }) : null,
          ],
        });
      })));
      const old = status.some((s) => s.installed && s.info.signed_in !== null && !s.info.app_server);
      note.textContent = old ? "This Codex CLI has no app-server, so routee runs it through codex exec, which can't ask for approval: manual mode runs read-only. Update Codex to get approvals." : "";
      note.hidden = !old;
    };
    fill([]);
    api.codexStatus().then(fill).catch((e) => toast(String(e), "err"));

    const addName = h("input", { id: "codex-name", class: "field", placeholder: "Name, e.g. work", style: { width: "180px" }, "aria-label": "Codex account name" }) as HTMLInputElement;
    return card("Codex · ChatGPT subscriptions",
      h("div", { class: "row-flex" },
        h("label", { class: "switch-row grow" }, h("span", { class: "switch-text" }, "Use Codex"),
          switchEl(cfg.codex.enabled, () => store.saveConfig((c) => (c.codex.enabled = !c.codex.enabled)).then(() => this.render()), "Use Codex")),
        button("Refresh", { kind: "plain", onclick: () => api.codexStatus().then(fill).catch((e) => toast(String(e), "err")) })),
      list,
      note,
      h("div", { class: "row-flex wrap" },
        addName,
        button("Add Codex account", { kind: "primary", icon: "plus", onclick: () => this.act(api.codexAddAccount(addName.value), "Added · sign it in next") })),
      h("div", { class: "dim t-small" },
        "routee runs the official Codex CLI (codex app-server) and never reads its credentials. Sign in opens ChatGPT's sign-in page in your browser, and Codex keeps the result in the account's own folder. ",
        "Codex asks routee before commands and edits: manual runs read-only and asks before edits, accept-edits takes edits inside the project, auto works sandboxed in the project and asks to go outside it, plan changes nothing. ",
        "When an account hits its limit, the next one takes over with a summary of the session."));
  }

  /** Model APIs that routee's own agent loop calls directly. */
  private providersBox() {
    const list = h("div");
    const cfg = store.config;
    const save = (mut: (p: ApiProvider[]) => void) => store.saveConfig((c) => mut(c.providers)).then(() => this.render());
    const fill = (status: ProviderStatus[]) => {
      clear(list);
      if (!cfg.providers.length) { list.appendChild(empty("No model APIs yet", "Add an OpenAI-compatible or Anthropic endpoint below.")); return; }
      list.appendChild(h("div", { class: "scroll-x" }, group(...cfg.providers.map((p, i) => {
        const st = status.find((s) => s.id === p.id);
        const result = h("span", { class: "dim t-small ellipsis test-result" });
        const stateEl = !st ? h("span", { class: "dim" }, "…")
          : st.ready ? h("span", { class: "row-flex" }, dot("ok"), `Ready · key ${st.key_source}`)
          : h("span", { class: "row-flex" }, dot(p.enabled ? "wait" : "idle"), p.enabled ? "Needs a key" : "Off");
        return h("div", { class: "prov-row" },
          switchEl(p.enabled, () => save((l) => (l[i].enabled = !l[i].enabled)), `Use ${p.name}`),
          h("span", { class: "row-text" }, h("span", { class: "row-label" }, p.name), h("span", { class: "row-detail mono" }, `${p.id} · ${p.kind}`)),
          h("input", {
            class: "field mono", value: p.base_url, "aria-label": `${p.name} base URL`,
            onchange: (e: Event) => save((l) => (l[i].base_url = (e.target as HTMLInputElement).value.trim())),
          }),
          h("input", {
            class: "field", type: "password", "aria-label": `${p.name} API key`,
            placeholder: p.key_env ? `Or set ${p.key_env}` : "No key needed",
            value: p.api_key ?? "",
            onchange: (e: Event) => save((l) => (l[i].api_key = (e.target as HTMLInputElement).value.trim() || null)),
          }),
          h("span", { class: "t-small prov-state" }, stateEl, result),
          button("Test", {
            kind: "plain",
            onclick: async () => {
              result.className = "dim t-small ellipsis test-result";
              result.textContent = "Testing…";
              try {
                const models = await api.testProvider(p.id);
                result.className = "ok t-small ellipsis test-result";
                result.textContent = `${models.length} models`;
                result.title = models.slice(0, 60).join("\n");
              } catch (e) {
                result.className = "err t-small ellipsis test-result";
                result.textContent = String(e);
                result.title = String(e);
              }
            },
          }),
          button("", { kind: "plain", icon: "close", title: `Remove ${p.name}`, onclick: async () => { if (await ask(`Remove ${p.name}?`, { title: "Remove model API", kind: "warning" })) save((l) => l.splice(i, 1)); } }));
      }))));
    };
    fill([]);
    api.providerStatus().then(fill).catch(() => {});

    const id = h("input", { class: "field", id: "prov-id", placeholder: "Id, e.g. groq", style: { width: "130px" }, "aria-label": "Provider id" }) as HTMLInputElement;
    const kind = h("select", { class: "field", id: "prov-kind", style: { width: "190px" }, "aria-label": "Kind" },
      h("option", { value: "openai" }, "OpenAI-compatible"), h("option", { value: "anthropic" }, "Anthropic")) as HTMLSelectElement;
    const url = h("input", { class: "field", id: "prov-url", placeholder: "https://api.groq.com/openai/v1", style: { width: "260px" }, "aria-label": "Base URL" }) as HTMLInputElement;
    const env = h("input", { class: "field", id: "prov-env", placeholder: "Key variable, e.g. GROQ_API_KEY", style: { width: "220px" }, "aria-label": "Key variable" }) as HTMLInputElement;
    return card("Model APIs · routee's own agent loop",
      list,
      h("div", { class: "row-flex wrap" },
        id, kind, url, env,
        button("Add provider", {
          kind: "primary", icon: "plus",
          onclick: () => {
            const pid = id.value.trim().toLowerCase().replace(/[^a-z0-9-]/g, "");
            if (!pid || !url.value.trim()) { toast("Id and base URL are required", "err"); return; }
            if (["claude", "opencode"].includes(pid) || cfg.providers.some((p) => p.id === pid)) { toast("That id is taken", "err"); return; }
            save((l) => l.push({ id: pid, name: pid, kind: kind.value, base_url: url.value.trim(), api_key: null, key_env: env.value.trim(), enabled: true }));
          },
        })),
      h("div", { class: "dim t-small" },
        "Models on these run in routee's own loop with its built-in tools (Read, Edit, Bash, Grep, Glob, design…), approvals and auto-compact. ",
        "Add a model to the catalog as <provider>/<model>, e.g. anthropic/claude-opus-5-5. Free opencode models keep using the opencode CLI. ",
        "Keys you type here are saved in config.toml; an environment variable keeps them out of it."));
  }

  private row(a: AccountView, i: number) {
    const limited = !!a.limited_until;
    const pct = a.pct;
    const [state, tone] = !a.account.enabled ? ["Off", "idle"] as const : limited ? ["Limited", "err"] as const : a.active ? ["Active", "ok"] as const : ["Standby", "idle"] as const;
    const detail = [state, a.account.plan, a.signed_in ? "" : "not signed in", limited ? `resets ${until(a.limited_until!)}` : "", `${kfmt(a.week_tokens)} this week`].filter(Boolean).join(" · ");
    return row({
      current: a.active,
      lead: h("span", { class: "order" }, String(i + 1)),
      label: h("span", { class: "row-flex" }, dot(tone), h("span", { class: "ellipsis" }, a.account.name), a.signed_in ? null : h("span", { class: "warn t-small" }, "Sign in needed")),
      detail: h("span", { title: a.last_error ? `${detail}\n${a.last_error}` : detail }, detail, a.last_error && limited ? ` · ${a.last_error}` : ""),
      trailing: [
        h("span", { class: "usage", title: "5h window (estimate)" },
          limited ? meter(100, { tone: "err" }) : pct !== null ? meter(pct, { tone: pct > 80 ? "warn" : undefined }) : null,
          h("span", { class: "t-small" }, limited ? "Limited" : pct !== null ? `${pct}%` : `${kfmt(a.window_tokens)} tokens`)),
        button("Sign in", { kind: "plain", onclick: () => this.act(api.loginAccount(a.account.id), "Terminal opened · run /login there") }),
        a.active ? null : button("Use now", { kind: "plain", onclick: () => this.act(api.switchAccount(a.account.id)) }),
        reorder(a.account.name, () => this.act(api.moveAccount(a.account.id, -1)), () => this.act(api.moveAccount(a.account.id, 1))),
        switchEl(a.account.enabled, () => this.act(api.updateAccount({ ...a.account, enabled: !a.account.enabled })), `Use ${a.account.name}`),
        a.account.id === "default" ? h("span", { class: "dim t-small mono", title: "The default account uses ~/.claude" }, "~/.claude") :
          button("", {
            kind: "plain", icon: "close", title: `Remove ${a.account.name}`,
            onclick: async () => {
              if (await ask(`Remove ${a.account.name} from routee? Its config folder stays on disk.`, { title: "Remove account", kind: "warning" })) this.act(api.removeAccount(a.account.id));
            },
          }),
      ],
    });
  }

  private async act(p: Promise<unknown>, ok?: string) {
    try {
      await p;
      if (ok) toast(ok, "ok");
      store.config = await api.getConfig();
      await store.refreshAccounts();
      this.render();
    } catch (e) {
      toast(String(e), "err");
    }
  }
}

function clampInt(v: string, lo: number, hi: number) {
  const n = Math.round(Number(v));
  return Number.isFinite(n) ? Math.max(lo, Math.min(hi, n)) : lo;
}
