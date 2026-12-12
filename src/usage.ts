// What the usage ring shows. Pure, so node's test runner can load it. No imports from the app.

export interface UsageAccount {
  id: string;
  name: string;
  enabled: boolean;
  active: boolean;
  pct: number | null;
  window_reset: number;
  week_pct: number | null;
  week_reset: number;
  limited_until: number | null;
}

export interface Spend {
  spent: number;
  cap: number;
}

export interface Ring {
  label: string;
  /** 0-100, or null when no cap is known (the ring shows only the number). */
  pct: number | null;
  /** The text beside or inside the ring. */
  text: string;
  /** When the window resets (unix seconds), 0 when unknown. */
  reset: number;
  tone: "ok" | "warn" | "err";
}

export function toneFor(pct: number | null): Ring["tone"] {
  if (pct === null) return "ok";
  return pct >= 100 ? "err" : pct > 80 ? "warn" : "ok";
}

/** "$43.44" or "$1,000". Whole dollars drop the cents only for caps. */
export function usd(n: number, whole = false): string {
  const v = whole && Number.isInteger(n) ? n.toFixed(0) : n.toFixed(2);
  const [i, d] = v.split(".");
  return `$${i.replace(/\B(?=(\d{3})+(?!\d))/g, ",")}${d ? "." + d : ""}`;
}

/** The accounts that get a tab: the enabled ones. */
export function tabAccounts<T extends UsageAccount>(accounts: T[]): T[] {
  return accounts.filter((a) => a.enabled);
}

/** The account shown: the one picked by tab if it still gets a tab, else the active one, else the first. */
export function pickAccount<T extends UsageAccount>(accounts: T[], picked?: string | null): T | undefined {
  const tabs = tabAccounts(accounts);
  return tabs.find((a) => a.id === picked) ?? tabs.find((a) => a.active) ?? tabs[0];
}

/**
 * Rings for the prompt box. A subscription gets a 5h and a weekly ring for each window that has a
 * budget set; a limited account fills both. With a daily spend cap (or any spend) the API ring
 * shows "$spent/$cap". Returns nothing when there is nothing to show.
 */
export function rings(account: UsageAccount | undefined, spend: Spend | null, now = Date.now() / 1000): Ring[] {
  const out: Ring[] = [];
  if (account) {
    const limited = !!account.limited_until && account.limited_until > now;
    const win = (label: string, pct: number | null, reset: number) => {
      const p = limited ? 100 : pct;
      if (p === null) return;
      out.push({ label, pct: p, text: `${Math.round(p)}%`, reset: limited ? account.limited_until! : reset > now ? reset : 0, tone: toneFor(p) });
    };
    win("5h", account.pct, account.window_reset);
    win("Week", account.week_pct, account.week_reset);
  }
  if (spend && (spend.cap > 0 || spend.spent > 0)) {
    const pct = spend.cap > 0 ? Math.min(100, (spend.spent / spend.cap) * 100) : null;
    out.push({
      label: "Spend today",
      pct,
      text: spend.cap > 0 ? `${usd(spend.spent)}/${usd(spend.cap, true)}` : usd(spend.spent),
      reset: 0,
      tone: toneFor(pct),
    });
  }
  return out;
}

/** Circle geometry for a ring of radius r: the dash length for a percentage. */
export function dash(pct: number | null, r = 8): { c: number; filled: number } {
  const c = 2 * Math.PI * r;
  const p = pct === null ? 0 : Math.max(0, Math.min(100, pct));
  return { c, filled: (c * p) / 100 };
}
