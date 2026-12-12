// Shared app state and a minimal change notifier.
import { untrack } from "svelte";
import { api, type Config, type Mode, type Theme, type ToolStatus, type AccountView } from "./api";
import { serial } from "./serial";
import { toast } from "./toasts.svelte";

export const MODES: { id: Mode; label: string; icon: string; colour: string }[] = [
  { id: "manual", label: "manual", icon: "◼", colour: "var(--fg)" },
  { id: "accept-edits", label: "accept edits", icon: "⏵⏵", colour: "var(--ok)" },
  { id: "plan", label: "plan", icon: "⏸", colour: "var(--accent2)" },
  { id: "auto", label: "auto", icon: "⏵⏵⏵", colour: "var(--err)" },
];

type Listener = () => void;

/** Where a session's own choice is stored; "new" holds what was picked before any session existed. */
export const sessionKey = (what: "mode" | "model" | "effort", id = store.currentSession) => `routee.${what}.${id ?? "new"}`;

// Components read the getters below, which follow `rev`; notify() bumps it. That covers changes
// made in place and choices kept in localStorage. Derive down to the value used
// ($derived(store.config.theme), not the whole config), or an in-place change goes unseen.
class Store {
  private rev = $state(0);
  private _config!: Config;
  private _themes: Theme[] = [];
  private _tools: ToolStatus | null = null;
  private _accounts: AccountView[] = [];
  private _session: string | null = localStorage.getItem("routee.session");
  private listeners = new Set<Listener>();

  get config() { this.rev; return this._config; }
  set config(c: Config) { this._config = c; }
  get themes() { this.rev; return this._themes; }
  set themes(t: Theme[]) { this._themes = t; }
  get tools() { this.rev; return this._tools; }
  set tools(t: ToolStatus | null) { this._tools = t; }
  private _spend: { spent: number; cap: number } | null = null;
  get spend() { this.rev; return this._spend; }
  get accounts() { this.rev; return this._accounts; }
  set accounts(a: AccountView[]) { this._accounts = a; }
  get currentSession() { this.rev; return this._session; }

  /** The open session's mode. */
  get mode(): Mode {
    this.rev;
    // "routee.mode" is the one mode from before sessions had their own.
    return (localStorage.getItem(sessionKey("mode")) || localStorage.getItem("routee.mode") || "auto") as Mode;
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
    this._spend = await api.spendToday().catch(() => null);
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
    // Untracked: an effect that notifies must not come to depend on the counter.
    this.rev = untrack(() => this.rev) + 1;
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
    this._session = id;
    if (id) localStorage.setItem("routee.session", id);
    else localStorage.removeItem("routee.session");
    this.notify();
  }

  /** Settings writes, one at a time: one started before the last had landed would undo it. */
  readonly write = serial();

  /** False when it wasn't saved, which has then been said. */
  saveConfig(mut: (c: Config) => void): Promise<boolean> {
    return this.write(async () => {
      // Start from the saved config, not this copy: the engine may have changed it since (a re-rank).
      const c: Config = await api.getConfig();
      mut(c);
      await api.saveConfig(c);
      this.config = await api.getConfig();
      this.notify();
      return true;
    }).catch((e) => {
      // Most callers don't wait, so a save that failed is said here, not thrown.
      toast(`Not saved: ${e}`, "err");
      return false;
    });
  }

  async refreshAccounts() {
    this.accounts = await api.listAccounts();
    this._spend = await api.spendToday().catch(() => this._spend);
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
