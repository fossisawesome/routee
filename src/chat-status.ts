// What the dot before a chat's name says, and when its chat was last looked at.
import type { SessionSummary } from "./api";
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
