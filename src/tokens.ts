// The token dashboard: output tokens per day, summed into bars. Pure, so node's test runner can load it.

export type OutputLog = Record<string, Record<string, number>>;
export type Range = "week" | "month" | "all";

export interface Bar {
  /** The first day the bar covers (YYYY-MM-DD). */
  key: string;
  label: string;
  tokens: number;
}

const pad = (n: number) => String(n).padStart(2, "0");
export const dayKey = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
const parse = (k: string) => {
  const [y, m, d] = k.split("-").map(Number);
  return new Date(y, m - 1, d);
};
const addDays = (d: Date, n: number) => new Date(d.getFullYear(), d.getMonth(), d.getDate() + n);

/** Per-day totals for one source, or every source when `source` is null. */
export function daily(log: OutputLog, source: string | null): Map<string, number> {
  const out = new Map<string, number>();
  for (const [name, days] of Object.entries(log)) {
    if (source !== null && name !== source) continue;
    for (const [k, n] of Object.entries(days)) out.set(k, (out.get(k) ?? 0) + n);
  }
  return out;
}

/**
 * The bars for a range ending on `today`. Week: the last 7 days, a bar each. Month: the last 30
 * days, a bar each. All time: a bar for each month from the first one with tokens to this month.
 */
export function bars(log: OutputLog, source: string | null, range: Range, today = new Date()): Bar[] {
  const d = daily(log, source);
  const end = new Date(today.getFullYear(), today.getMonth(), today.getDate());
  if (range !== "all") {
    const n = range === "week" ? 7 : 30;
    const out: Bar[] = [];
    for (let i = n - 1; i >= 0; i--) {
      const day = addDays(end, -i);
      const key = dayKey(day);
      const label = range === "week" ? day.toLocaleDateString("en-GB", { weekday: "short" }) : String(day.getDate());
      out.push({ key, label, tokens: d.get(key) ?? 0 });
    }
    return out;
  }
  const months = new Map<string, number>();
  for (const [k, n] of d) months.set(k.slice(0, 7), (months.get(k.slice(0, 7)) ?? 0) + n);
  const first = [...months.keys()].sort()[0];
  const here = `${end.getFullYear()}-${pad(end.getMonth() + 1)}`;
  if (!first) return [{ key: `${here}-01`, label: monthLabel(here), tokens: 0 }];
  const out: Bar[] = [];
  let [y, m] = first.split("-").map(Number);
  for (;;) {
    const mk = `${y}-${pad(m)}`;
    out.push({ key: `${mk}-01`, label: monthLabel(mk), tokens: months.get(mk) ?? 0 });
    if (mk >= here) break;
    if (++m > 12) { m = 1; y++; }
  }
  return out;
}

function monthLabel(mk: string): string {
  return parse(`${mk}-01`).toLocaleDateString("en-GB", { month: "short", year: "2-digit" });
}

export const total = (b: Bar[]) => b.reduce((s, x) => s + x.tokens, 0);

/** Every source with tokens, biggest first, for the account picker. */
export function sources(log: OutputLog): string[] {
  const sum = (days: Record<string, number>) => Object.values(days).reduce((s, n) => s + n, 0);
  return Object.keys(log).sort((a, b) => sum(log[b]) - sum(log[a]) || a.localeCompare(b));
}
