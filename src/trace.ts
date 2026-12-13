import type { Trace } from "./api.ts";

/** The steps behind a pick as short lines for a tooltip. Empty for a session from before traces. */
export function traceLines(t: Trace | undefined | null): string[] {
  if (!t) return [];
  const lines: string[] = [];
  if (t.planning) lines.push("planning step: a stronger model plans, the routed model edits");
  if (t.task) lines.push(`task: ${t.task}`);
  if (t.judged) lines.push(`asked for ${t.judged}`);
  if (t.raised_from) lines.push(`raised from ${t.raised_from}: low confidence`);
  if (t.eased_from) lines.push(`eased from ${t.eased_from}`);
  if (t.sticky) lines.push(t.sticky);
  if (t.excluded.length) lines.push(`left out: ${t.excluded.map(([id, why]) => `${id.split("/").pop()} (${why})`).join(", ")}`);
  return lines;
}