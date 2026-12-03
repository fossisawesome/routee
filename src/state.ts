// Shared app state and a minimal change notifier.
import { api, type Config, type Mode, type Theme, type ToolStatus, type AccountView } from "./api";

export const MODES: { id: Mode; label: string; icon: string; colour: string }[] = [
  { id: "manual", label: "manual", icon: "◼", colour: "var(--fg)" },
  { id: "accept-edits", label: "accept edits", icon: "⏵⏵", colour: "var(--ok)" },
  { id: "plan", label: "plan", icon: "⏸", colour: "var(--accent2)" },
  { id: "auto", label: "auto", icon: "⏵⏵⏵", colour: "var(--err)" },
];

type Listener = () => void;

class Store {
  config!: Config;
  themes: Theme[] = [];
  tools: ToolStatus | null = null;
  accounts: AccountView[] = [];
  currentSession: string | null = localStorage.getItem("routee.session");
  mode: Mode = (localStorage.getItem("routee.mode") as Mode) || "accept-edits";
  private listeners = new Set<Listener>();

  async init() {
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
    this.mode = m;
    localStorage.setItem("routee.mode", m);
    this.notify();
  }

  cycleMode() {
    const i = MODES.findIndex((m) => m.id === this.mode);
    this.setMode(MODES[(i + 1) % MODES.length].id);
  }

  setSession(id: string | null) {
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
