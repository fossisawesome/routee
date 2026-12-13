import type { StatRow } from "./api.ts";

const pct = (n: number, of: number) => (of > 0 ? `${Math.round((n / of) * 100)}%` : "–");

/** One dashboard row as display cells: share figures are of the decisions or turns they are measured on. */
export function statCells(r: StatRow): { key: string; decisions: number; failed: string; ms: string; changed: string; corrected: string; toolErrors: string; votes: string; testFailures: string } {
  return {
    key: r.key,
    decisions: r.decisions,
    failed: pct(r.judge_errors, r.decisions),
    ms: r.judged > 0 ? `${r.avg_judge_ms} ms` : "–",
    changed: pct(r.level_changed, r.decisions),
    corrected: pct(r.corrected, r.with_outcome),
    toolErrors: pct(r.tool_errors, r.tool_calls),
    votes: r.voted_higher || r.voted_lower ? `${r.voted_higher} higher · ${r.voted_lower} lower` : "–",
    testFailures: pct(r.test_failures, r.test_commands),
  };
}

/** "a, b ,, a" as ["a", "b"]: a typed list of model ids, trimmed, without blanks or repeats. */
export function splitModelList(text: string): string[] {
  return [...new Set(text.split(/[,\n]/).map((s) => s.trim()).filter(Boolean))];
}

/** One line for the judge's health: how it has been answering lately. */
export function healthLine(m: { model: string; calls: number; failures: number; avg_ms: number }): string {
  return `${m.model} · ${m.calls} calls · ${pct(m.failures, m.calls)} failed · ${m.avg_ms} ms`;
}
