/**
 * The prompt that answers the judge's questions: the request, then each question that got an
 * answer with the answer after an arrow. Questions left blank are dropped, so "skip" works per
 * question. Null when nothing was answered.
 */
export function answeredPrompt(base: string, questions: string[], answers: string[]): string | null {
  const pairs = questions
    .map((q, i) => [q, (answers[i] ?? "").trim()] as const)
    .filter(([, a]) => a !== "");
  if (pairs.length === 0) return null;
  return `${base}\n\n${pairs.map(([q, a]) => `${q}\n→ ${a}`).join("\n")}`;
}