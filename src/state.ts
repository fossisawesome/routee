// Shared app state and a minimal change notifier.
import { api, type Config, type Mode, type Theme, type ToolStatus, type AccountView } from "./api";

export const MODES: { id: Mode; label: string; icon: string; colour: string }[] = [
  { id: "manual", label: "manual", icon: "◼", colour: "var(--fg)" },
  { id: "accept-edits", label: "accept edits", icon: "⏵⏵", colour: "var(--ok)" },
  { id: "plan", label: "plan", icon: "⏸", colour: "var(--accent2)" },
  { id: "auto", label: "auto", icon: "⏵⏵⏵", colour: "var(--err)" },
];

type Listener = () => void;

/** Where a session's own choice is stored; "new" holds what was picked before any session existed. */
export const sessionKey = (what: "mode" | "model" | "effort", id = store.currentSession) => `routee.${what}.${id ?? "new"}`;

class Store {
  config!: Config;
  themes: Theme[] = [];
  tools: ToolStatus | null = null;
  accounts: AccountView[] = [];
  currentSession: string | null = localStorage.getItem("routee.session");
  private listeners = new Set<Listener>();

  /** The open session's mode. */
  get mode(): Mode {
    // "routee.mode" is the one mode from before sessions had their own.
    return (localStorage.getItem(sessionKey("mode")) || localStorage.getItem("routee.mode") || "accept-edits") as Mode;
  }

  async init() {
    // Left over from when every session shared one model and effort.
    localStorage.removeItem("routee.code.model");
    localStorage.removeItem("routee.code.effort");
    // Another window changed a session's choices: show what would now be sent.
    window.addEventListener("storage", (e) => /^routee\.(mode|model|effort)\./.test(e.key ?? "") && this.notify());
    this.config = await api.getConfig();
    this.themes = await api.listThemes();
    this.accounts = await api.listAccounts();
    api.checkTools().then((t) => {
      this.tools = t;
      this.notify();
    });
  }

  on(l: Listener) {
    this.listeners.add(l);
    return () => this.listeners.delete(l);
  }

  notify() {
    for (const l of this.listeners) l();
  }

  setMode(m: Mode) {
    localStorage.setItem(sessionKey("mode"), m);
    this.notify();
  }

  cycleMode() {
    const i = MODES.findIndex((m) => m.id === this.mode);
    this.setMode(MODES[(i + 1) % MODES.length].id);
  }

  setSession(id: string | null) {
    if (id && !this.currentSession) {
      for (const what of ["mode", "model", "effort"] as const) {
        const v = localStorage.getItem(sessionKey(what, null));
        if (v) localStorage.setItem(sessionKey(what, id), v);
        localStorage.removeItem(sessionKey(what, null));
      }
    }
    this.currentSession = id;
    if (id) localStorage.setItem("routee.session", id);
    else localStorage.removeItem("routee.session");
    this.notify();
  }

  async saveConfig(mut: (c: Config) => void) {
    // Start from the saved config, not this copy: the engine may have changed it since (a re-rank).
    const c: Config = await api.getConfig();
    mut(c);
    await api.saveConfig(c);
    this.config = await api.getConfig();
    this.notify();
  }

  async refreshAccounts() {
    this.accounts = await api.listAccounts();
    this.notify();
  }

  async refreshThemes() {
    this.themes = await api.listThemes();
    this.notify();
  }

  get activeAccount() {
    return this.accounts.find((a) => a.active) ?? this.accounts.find((a) => a.account.enabled) ?? null;
  }
}

export const store = new Store();
