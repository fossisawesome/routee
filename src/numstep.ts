// What the + and − buttons of a number field do (components/NumberInput.svelte).

export interface StepOpts { step?: number; min?: number; max?: number }

const decimals = (n: number) => (String(n).split(".")[1] ?? "").length;

/** The text after one step up (`dir` 1) or down (-1): an empty or unreadable box counts as 0, and the
 *  result stays within min and max and keeps the step's decimals (0.7 + 0.1 is 0.8, not 0.7999…). */
export function stepNumber(raw: string, dir: 1 | -1, { step = 1, min, max }: StepOpts = {}): string {
  const n = Number(raw.trim());
  const base = raw.trim() !== "" && Number.isFinite(n) ? n : 0;
  const places = Math.max(decimals(step), decimals(base));
  let next = Number((base + dir * step).toFixed(places));
  if (min !== undefined) next = Math.max(min, next);
  if (max !== undefined) next = Math.min(max, next);
  return String(next);
}
