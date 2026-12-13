import type { StatRow } from "./api.ts";

const pct = (n: number, of: number) => (of > 0 ? `${Math.round((n / of) * 100)}%` : "–");

/** One dashboard row as display cells: share figures are of the decisions or turns they are measured on. */
export function statCells(r: StatRow): { key: string; decisions: number; failed: string; ms: string; changed: string; corrected: string; toolErrors: string } {
  return {
    key: r.key,
    decisions: r.decisions,
    failed: pct(r.judge_errors, r.decisions),
    ms: r.judged > 0 ? `${r.avg_judge_ms} ms` : "–",
    changed: pct(r.level_changed, r.decisions),
    corrected: pct(r.corrected, r.with_outcome),
    toolErrors: pct(r.tool_errors, r.tool_calls),
  };
}
