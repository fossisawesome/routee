// What the dot before a chat's name says, when its chat was last looked at, and the effort levels a
// model offers.
import type { Effort, ModelEntry, SessionSummary } from "./api";
import type { DotState } from "./ui";

export function markSeen(id: string) {
  localStorage.setItem(`routee.seen.${id}`, String(Math.floor(Date.now() / 1000)));
}

/** Running, waiting for approval, asked a question, failed, or finished since the user last looked. */
export function chatStatus(s: SessionSummary, current: boolean): { state: DotState; title: string | undefined } {
  const seen = Number(localStorage.getItem(`routee.seen.${s.id}`) ?? 0);
  const [state, title]: [DotState, string | undefined] =
    s.status === "running" ? ["run", "Running"]
    : s.status === "waiting" ? ["wait", "Waiting for your approval"]
    : s.status === "question" ? ["ask", "Asked a question before starting"]
    : s.status === "error" ? ["err", "The last turn failed"]
    : !current && seen > 0 && s.updated > seen ? ["new", "Finished since you last looked"]
    : ["idle", undefined];
  return { state, title };
}

export const ALL_EFFORTS: Effort[] = ["low", "medium", "high", "xhigh", "max"];

/** The effort levels a model offers, lowest first: what its provider lists, else a guess by
 * provider (the same one the engine uses, which also moves any other pick down to one of these). */
export function effortOptions(m: ModelEntry): Effort[] {
  const listed = (m.efforts ?? []).filter((e): e is Effort => ALL_EFFORTS.includes(e as Effort));
  if (listed.length) return ALL_EFFORTS.filter((e) => listed.includes(e));
  if (m.provider === "claude") return ALL_EFFORTS;
  if (m.provider === "codex") return ["low", "medium", "high", "xhigh"];
  return ["low", "medium", "high"];
}
