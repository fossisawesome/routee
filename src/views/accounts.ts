// Claude and Codex subscription accounts, failover policy, model APIs and tool paths.
import { ask } from "@tauri-apps/plugin-dialog";
import { api, type AccountView, type ApiProvider, type CodexAccount, type CodexStatus, type ProviderStatus } from "../api";
import { bar, box, clear, h, kfmt, span, toast, until } from "../dom";
import { store } from "../state";
import { field, toggle } from "./common";

export class AccountsView {
  el = h("div", { class: "view" });

  show() {
    this.render();
  }

  render() {
    clear(this.el);
    const cfg = store.config;
    const rows = store.accounts.map((a, i) => this.row(a, i));

    const addName = h("input", { id: "acct-name", class: "field", placeholder: "work", style: { width: "160px" } });
    const addPlan = h("select", { id: "acct-plan", class: "field", style: { width: "120px" } },
      ...["pro", "max 5x", "max 20x", "team", "enterprise"].map((p) => h("option", { value: p }, p)));
    const addBudget = h("input", { id: "acct-budget", class: "field", type: "number", placeholder: "0", style: { width: "120px" } });

    this.el.append(
      box("claude subscriptions · failover order", { style: { flexBasis: "100%" } },
        h("div", { class: "scroll-x" },
          h("table", { class: "tui", style: { minWidth: "860px" } },
            h("thead", null, h("tr", null, ...["#", "name", "plan", "5h window (est.)", "week", "state", "", ""].map((t) => h("th", null, t)))),
            h("tbody", null, rows))),
        h("div", { class: "row", style: { marginTop: "12px" } },
          h("label", { for: "acct-name", class: "dim" }, "name"), addName,
          h("label", { for: "acct-plan", class: "dim" }, "plan"), addPlan,
          h("label", { for: "acct-budget", class: "dim" }, "5h token budget"), addBudget,
          h("button", {
            class: "btn primary",
            onclick: async () => {
              const a = await api.addAccount(addName.value, addPlan.value, Number(addBudget.value) || 0);
              await store.refreshAccounts();
              toast(`added ${a.name} · sign it in next`, "ok");
              this.render();
            },
          }, "+ add account")),
        h("div", { class: "dim" },
          "Each account gets its own Claude config folder. \"sign in\" opens a terminal there; run /login in it. routee never reads your credentials. ",
          "Usage bars are estimates from routee's own token counts; set a 5h budget to get a percentage and early switching.")),

      h("div", { class: "col" },
        box("failover policy", null,
          toggle("switch automatically when a limit is hit", (c) => c.failover.auto_switch, (c, v) => (c.failover.auto_switch = v)),
          toggle("carry session context to the next account", (c) => c.failover.carry_context, (c, v) => (c.failover.carry_context = v)),
          toggle("resume open tasks on the new account", (c) => c.failover.resume_tasks, (c, v) => (c.failover.resume_tasks = v)),
          toggle("continue on other models when every account is limited", (c) => c.failover.opencode_fallback, (c, v) => (c.failover.opencode_fallback = v)),
          toggle("if nothing else can take the turn, wait for a limit to reset and carry on", (c) => c.failover.wait_for_reset, (c, v) => (c.failover.wait_for_reset = v)),
          h("div", { class: "kv", style: { marginTop: "8px" } },
            ...field("early", "switch early at %", cfg.failover.switch_early_pct, (c, v) => (c.failover.switch_early_pct = clampInt(v, 0, 100)), { type: "number", width: "90px" }),
            ...field("cool", "cooldown minutes", cfg.failover.cooldown_minutes, (c, v) => (c.failover.cooldown_minutes = clampInt(v, 1, 1440)), { type: "number", width: "90px" }),
            h("label", { for: "order" }, "order"),
            h("select", {
              id: "order", class: "field", style: { width: "160px" },
              onchange: (e: Event) => store.saveConfig((c) => (c.failover.order = (e.target as HTMLSelectElement).value)),
            }, ...["priority", "round-robin", "least-used"].map((o) => h("option", { value: o, selected: cfg.failover.order === o ? "" : undefined }, o)))))),

      this.codexBox(),

      this.providersBox(),

      h("div", { class: "col" },
        box("tools", null,
          h("div", { class: "kv" },
            ...field("claude-path", "claude", cfg.claude_path, (c, v) => (c.claude_path = v.trim() || "claude")),
            ...field("oc-path", "opencode", cfg.opencode_path, (c, v) => (c.opencode_path = v.trim() || "opencode")),
            ...field("codex-path", "codex", cfg.codex.path, (c, v) => (c.codex.path = v.trim() || "codex"))),
          h("div", null, span("dim", "claude   "), store.tools?.claude_path ? span("ok", `● ${store.tools.claude_version ?? "found"}`) : span("err", "● not found")),
          h("div", null, span("dim", "opencode "), store.tools?.opencode_path ? span("ok", `● ${store.tools.opencode_version ?? "found"}`) : span("err", "● not found")),
          h("div", null, span("dim", "codex    "), store.tools?.codex_path ? span("ok", `● ${store.tools.codex_version ?? "found"}`) : span("dim", "● not installed")),
          h("div", { class: "dim" }, `data folder: ${store.tools?.routee_home ?? ""}`))),
    );
  }

  /** OpenAI's Codex CLI with one or more ChatGPT accounts, each signed in through Codex itself. */
  private codexBox() {
    const cfg = store.config;
    const tbody = h("tbody");
    const note = h("div", { class: "warn" });
    const save = (mut: (l: CodexAccount[]) => void) => store.saveConfig((c) => mut(c.codex.accounts)).then(() => this.render());
    const fill = (status: CodexStatus[]) => {
      clear(tbody);
      const now = Date.now() / 1000;
      cfg.codex.accounts.forEach((a, i) => {
        const st = status.find((s) => s.id === a.id);
        const info = st?.info;
        const limited = !!st?.limited_until && st.limited_until > now;
        let state: HTMLElement;
        if (!st) state = span("dim", "checking…");
        else if (!st.installed) state = span("dim", "● Codex CLI not installed");
        else if (limited && st.last_error === "not signed in") state = span("warn", "● not signed in");
        else if (limited) state = span("err", `● limited · resets ${until(st.limited_until!)}${st.limit_estimated ? " (estimate)" : ""}`);
        else if (info?.signed_in === true) state = span("ok", `● ${[info.email, info.plan].filter(Boolean).join(" · ") || "signed in"}`);
        else if (info?.signed_in === false) state = span("warn", "● not signed in");
        else state = span("dim", "● sign-in state unknown");
        const pct = info?.used_pct;
        const usage = !st ? "" : pct != null ? `${bar(Math.round(pct))} ${Math.round(pct)}%` : `${kfmt(st.window_tokens)} tokens`;
        const signIn = h("button", {
          class: "link",
          onclick: async () => {
            signIn.textContent = "finish signing in in your browser…";
            signIn.disabled = true;
            try {
              const how = await api.codexLogin(a.id);
              toast(how === "terminal" ? "this Codex has no app-server: sign in in the terminal that opened" : `${a.name} is signed in`, "ok");
            } catch (e) {
              toast(String(e), "err");
            }
            this.render();
          },
        }, "sign in") as HTMLButtonElement;
        const signOut = h("button", {
          class: "link",
          onclick: async () => {
            if (await ask(`Sign ${a.name} out of Codex?`, { title: "Sign out", kind: "warning" })) this.act(api.codexLogout(a.id), `${a.name} signed out`);
          },
        }, "sign out");
        tbody.appendChild(h("tr", null,
          h("td", { class: "dim" }, String(i + 1)),
          h("td", null, h("button", {
            class: "check", role: "switch", "aria-checked": a.enabled ? "true" : "false", "aria-label": `use ${a.name}`,
            onclick: () => save((l) => (l[i].enabled = !l[i].enabled)),
          }, span("mark", a.enabled ? "[x]" : "[ ]"))),
          h("td", null, h("input", {
            class: "field", value: a.name, "aria-label": "account name", style: { width: "130px" },
            onchange: (e: Event) => save((l) => (l[i].name = (e.target as HTMLInputElement).value.trim() || "Codex")),
          })),
          h("td", null, state),
          h("td", { class: limited ? "err" : (pct ?? 0) > 80 ? "warn" : "dim" }, usage),
          h("td", { class: "dim", title: a.home ?? "" }, a.home ? "own folder" : "~/.codex"),
          h("td", null, h("div", { class: "row", style: { gap: "6px", flexWrap: "nowrap" } },
            info?.signed_in ? signOut : signIn,
            h("button", { class: "link", "aria-label": `move ${a.name} up`, onclick: () => i > 0 && save((l) => l.splice(i - 1, 0, ...l.splice(i, 1))) }, "↑"),
            h("button", { class: "link", "aria-label": `move ${a.name} down`, onclick: () => i < cfg.codex.accounts.length - 1 && save((l) => l.splice(i + 1, 0, ...l.splice(i, 1))) }, "↓"),
            a.home ? h("button", {
              class: "link",
              onclick: async () => {
                if (await ask(`Remove ${a.name} from routee? Its folder (and sign-in) stays on disk: ${a.home}`, { title: "Remove account", kind: "warning" })) save((l) => l.splice(i, 1));
              },
            }, "remove") : null)),
        ));
      });
      const old = status.some((s) => s.installed && s.info.signed_in !== null && !s.info.app_server);
      note.textContent = old ? "This Codex CLI has no app-server, so routee runs it through codex exec, which can't ask for approval: manual mode runs read-only. Update Codex to get approvals." : "";
    };
    fill([]);
    api.codexStatus().then(fill).catch((e) => toast(String(e), "err"));

    const addName = h("input", { id: "codex-name", class: "field", placeholder: "work", style: { width: "160px" } }) as HTMLInputElement;
    return box("codex · ChatGPT subscriptions · failover order", { style: { flexBasis: "100%" } },
      h("div", { class: "row" },
        h("button", {
          class: "check", role: "switch", "aria-checked": cfg.codex.enabled ? "true" : "false", "aria-label": "use Codex",
          onclick: () => store.saveConfig((c) => (c.codex.enabled = !c.codex.enabled)).then(() => this.render()),
        }, span("mark", cfg.codex.enabled ? "[x]" : "[ ]"), " use Codex"),
        h("button", { class: "link", onclick: () => api.codexStatus().then(fill).catch((e) => toast(String(e), "err")) }, "refresh")),
      h("div", { class: "scroll-x" },
        h("table", { class: "tui", style: { minWidth: "860px" } },
          h("thead", null, h("tr", null, ...["#", "on", "name", "state", "usage", "folder", ""].map((t) => h("th", null, t)))),
          tbody)),
      note,
      h("div", { class: "row", style: { marginTop: "12px" } },
        h("label", { for: "codex-name", class: "dim" }, "name"), addName,
        h("button", {
          class: "btn primary",
          onclick: () => this.act(api.codexAddAccount(addName.value), "added · sign it in next"),
        }, "+ add Codex account")),
      h("div", { class: "dim" },
        "routee runs the official Codex CLI (codex app-server) and never reads its credentials. \"sign in\" opens ChatGPT's sign-in page in your browser, and Codex keeps the result in the account's own folder. ",
        "Codex asks routee before commands and edits: manual runs read-only and asks before edits, accept-edits takes edits inside the project, auto works sandboxed in the project and asks to go outside it, plan changes nothing. ",
        "When an account hits its limit, the next one takes over with a summary of the session."));
  }

  /** Model APIs that routee's own agent loop calls directly. */
  private providersBox() {
    const tbody = h("tbody");
    const cfg = store.config;
    const save = (mut: (p: ApiProvider[]) => void) => store.saveConfig((c) => mut(c.providers)).then(() => this.render());
    const fill = (status: ProviderStatus[]) => {
      clear(tbody);
      cfg.providers.forEach((p, i) => {
        const st = status.find((s) => s.id === p.id);
        const keyIn = h("input", {
          class: "field", type: "password", "aria-label": `${p.name} API key`, style: { width: "170px" },
          placeholder: p.key_env ? `or set ${p.key_env}` : "no key needed",
          value: p.api_key ?? "",
          onchange: (e: Event) => save((l) => (l[i].api_key = (e.target as HTMLInputElement).value.trim() || null)),
        });
        const result = span("dim", "");
        tbody.appendChild(h("tr", null,
          h("td", null, h("button", {
            class: "check", role: "switch", "aria-checked": p.enabled ? "true" : "false", "aria-label": `use ${p.name}`,
            onclick: () => save((l) => (l[i].enabled = !l[i].enabled)),
          }, span("mark", p.enabled ? "[x]" : "[ ]"))),
          h("td", null, h("div", null, p.name), span("dim", `${p.id} · ${p.kind}`)),
          h("td", null, h("input", {
            class: "field", value: p.base_url, "aria-label": `${p.name} base URL`, style: { width: "250px" },
            onchange: (e: Event) => save((l) => (l[i].base_url = (e.target as HTMLInputElement).value.trim())),
          })),
          h("td", null, keyIn),
          h("td", null, !st ? span("dim", "…") : st.ready ? span("ok", `● ready · key ${st.key_source}`) : span(p.enabled ? "warn" : "dim", p.enabled ? "● needs a key" : "off")),
          h("td", null, h("div", { class: "row", style: { gap: "6px", flexWrap: "nowrap" } },
            h("button", {
              class: "link",
              onclick: async () => {
                result.className = "dim";
                result.textContent = " testing…";
                try {
                  const models = await api.testProvider(p.id);
                  result.className = "ok";
                  result.textContent = ` ✓ ${models.length} models`;
                  result.title = models.slice(0, 60).join("\n");
                } catch (e) {
                  result.className = "err";
                  result.textContent = ` ✗ ${String(e).slice(0, 80)}`;
                }
              },
            }, "test"), result,
            h("button", { class: "link", onclick: async () => { if (await ask(`Remove ${p.name}?`, { title: "Remove model API", kind: "warning" })) save((l) => l.splice(i, 1)); } }, "remove"))),
        ));
      });
    };
    fill([]);
    api.providerStatus().then(fill).catch(() => {});

    const id = h("input", { class: "field", id: "prov-id", placeholder: "groq", style: { width: "110px" } }) as HTMLInputElement;
    const kind = h("select", { class: "field", id: "prov-kind", style: { width: "190px" } },
      h("option", { value: "openai" }, "OpenAI-compatible"), h("option", { value: "anthropic" }, "Anthropic")) as HTMLSelectElement;
    const url = h("input", { class: "field", id: "prov-url", placeholder: "https://api.groq.com/openai/v1", style: { width: "260px" } }) as HTMLInputElement;
    const env = h("input", { class: "field", id: "prov-env", placeholder: "GROQ_API_KEY (empty: none)", style: { width: "200px" } }) as HTMLInputElement;
    return box("model APIs · routee's own agent loop", { style: { flexBasis: "100%" } },
      h("div", { class: "scroll-x" },
        h("table", { class: "tui", style: { minWidth: "980px" } },
          h("thead", null, h("tr", null, ...["on", "provider", "base URL", "API key", "status", ""].map((t) => h("th", null, t)))),
          tbody)),
      h("div", { class: "row", style: { marginTop: "12px" } },
        h("label", { for: "prov-id", class: "dim" }, "id"), id,
        h("label", { for: "prov-kind", class: "dim" }, "kind"), kind,
        h("label", { for: "prov-url", class: "dim" }, "base URL"), url,
        h("label", { for: "prov-env", class: "dim" }, "key variable"), env,
        h("button", {
          class: "btn primary",
          onclick: () => {
            const pid = id.value.trim().toLowerCase().replace(/[^a-z0-9-]/g, "");
            if (!pid || !url.value.trim()) { toast("id and base URL are required", "err"); return; }
            if (["claude", "opencode"].includes(pid) || cfg.providers.some((p) => p.id === pid)) { toast("that id is taken", "err"); return; }
            save((l) => l.push({ id: pid, name: pid, kind: kind.value, base_url: url.value.trim(), api_key: null, key_env: env.value.trim(), enabled: true }));
          },
        }, "+ add provider")),
      h("div", { class: "dim" },
        "Models on these run in routee's own loop with its built-in tools (Read, Edit, Bash, Grep, Glob, design…), approvals and auto-compact. ",
        "Add a model to the catalog as <provider>/<model>, e.g. anthropic/claude-opus-5-5. Free opencode models keep using the opencode CLI. ",
        "Keys you type here are saved in config.toml; an environment variable keeps them out of it."));
  }

  private row(a: AccountView, i: number) {
    const limited = !!a.limited_until;
    const pct = a.pct;
    const state = !a.account.enabled ? span("dim", "off") : limited ? span("err", "limited") : a.active ? span("ok", "active") : span("dim", "standby");
    return h("tr", { class: a.active ? "sel" : "" },
      h("td", { class: "dim" }, String(i + 1)),
      h("td", { class: a.active ? "acc" : "" }, (a.active ? "▸ " : "") + a.account.name, a.signed_in ? null : span("warn", " · not signed in")),
      h("td", null, a.account.plan),
      h("td", { class: limited ? "err" : (pct ?? 0) > 80 ? "warn" : "ok" },
        limited ? `${bar(100)} resets ${until(a.limited_until!)}` : pct !== null ? `${bar(pct)} ${pct}%` : `${kfmt(a.window_tokens)} tokens`),
      h("td", { class: "dim" }, kfmt(a.week_tokens)),
      h("td", null, state, a.last_error && limited ? span("dim", ` ${a.last_error.slice(0, 40)}`) : null),
      h("td", null,
        h("div", { class: "row", style: { gap: "6px" } },
          h("button", { class: "link", onclick: () => this.act(api.loginAccount(a.account.id), "terminal opened · run /login there") }, "sign in"),
          h("button", { class: "link", onclick: () => this.act(api.switchAccount(a.account.id)) }, "use now"),
          h("button", { class: "link", "aria-label": `move ${a.account.name} up`, onclick: () => this.act(api.moveAccount(a.account.id, -1)) }, "↑"),
          h("button", { class: "link", "aria-label": `move ${a.account.name} down`, onclick: () => this.act(api.moveAccount(a.account.id, 1)) }, "↓"),
          h("button", { class: "link", onclick: () => this.act(api.updateAccount({ ...a.account, enabled: !a.account.enabled })) }, a.account.enabled ? "disable" : "enable"))),
      h("td", null,
        a.account.id === "default" ? span("dim", "~/.claude") :
          h("button", {
            class: "link",
            onclick: async () => {
              if (await ask(`Remove ${a.account.name} from routee? Its config folder stays on disk.`, { title: "Remove account", kind: "warning" })) this.act(api.removeAccount(a.account.id));
            },
          }, "remove")),
    );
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
