// Formatting for times, counts and costs. No imports, so node's test runner can load it directly.

const nowSecs = () => Date.now() / 1000;

/** "just now", "5m ago", "3h ago", "2d ago", then a short date after 30 days. */
export function ago(ts: number, now = nowSecs()): string {
  const s = Math.max(0, now - ts);
  if (s < 60) return "just now";
  if (s < 3600) return `${Math.floor(s / 60)}m ago`;
  if (s < 86400) return `${Math.floor(s / 3600)}h ago`;
  if (s < 30 * 86400) return `${Math.floor(s / 86400)}d ago`;
  const d = new Date(ts * 1000);
  const sameYear = d.getFullYear() === new Date(now * 1000).getFullYear();
  return d.toLocaleDateString("en-GB", sameYear ? { day: "numeric", month: "short" } : { day: "numeric", month: "short", year: "numeric" });
}

/** "in 2h 05m" or "in 7m". */
export function until(ts: number, now = nowSecs()): string {
  const s = Math.max(0, ts - now);
  const hh = Math.floor(s / 3600);
  const mm = Math.floor((s % 3600) / 60);
  return hh > 0 ? `in ${hh}h ${String(mm).padStart(2, "0")}m` : `in ${mm}m`;
}

/** "850ms", "12s", "6m 52s", "1h 04m". */
export function duration(ms: number): string {
  if (ms < 1000) return `${Math.round(ms)}ms`;
  const s = Math.round(ms / 1000);
  if (s < 60) return `${s}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m ${String(s % 60).padStart(2, "0")}s`;
  return `${Math.floor(s / 3600)}h ${String(Math.floor((s % 3600) / 60)).padStart(2, "0")}m`;
}

/** "999", "12k", "1.0M". Values that would round to 1000k show as millions. */
export function kfmt(n: number): string {
  if (n >= 999_500) return `${(n / 1_000_000).toFixed(1)}M`;
  if (n >= 1000) return `${Math.round(n / 1000)}k`;
  return String(n);
}

/** How many of `cells` to fill for a percentage. Anything above zero fills at least one. */
export function meterCells(pct: number, cells = 10): number {
  if (!(pct > 0)) return 0;
  return Math.min(cells, Math.max(1, Math.round((pct / 100) * cells)));
}

/** "$0", "<$0.001", "$0.012", "$1.50". */
export function cost(usd: number): string {
  if (usd <= 0) return "$0";
  if (usd < 0.001) return "<$0.001";
  if (usd < 1) return `$${usd.toFixed(3)}`;
  return `$${usd.toFixed(2)}`;
}
