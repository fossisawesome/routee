// The answer being put together in the question popup, and its keys. Pure, so `node --test`
// can load it. The phone keeps the same rules (android/.../logic/Questions.kt), and routee checks
// the replies against phone-core's question.rs before the agent gets them.

export interface QuestionOption { label: string; description?: string }
export interface Question { question: string; header: string; options: QuestionOption[]; multiSelect: boolean }
/** What the user did with one question: options picked (by label) and anything typed. */
export interface Draft { selected: string[]; text: string }

export const emptyDrafts = (qs: Question[]): Draft[] => qs.map(() => ({ selected: [], text: "" }));

/** Picks an option. One choice: it replaces the pick and clears typed text. Several: it toggles. */
export function choose(q: Question, d: Draft, label: string): Draft {
  if (!q.options.some((o) => o.label === label)) return d;
  if (!q.multiSelect) return { selected: [label], text: "" };
  const on = d.selected.includes(label);
  // In the question's own order, so the answer reads the way the options do.
  return { ...d, selected: q.options.map((o) => o.label).filter((l) => (l === label ? !on : d.selected.includes(l))) };
}

/** Types a free answer. For one choice, typing clears the pick; for several, picks stay. */
export function type(q: Question, d: Draft, text: string): Draft {
  return !q.multiSelect && text.trim() ? { selected: [], text } : { ...d, text };
}

export const answered = (d: Draft) => d.selected.length > 0 || d.text.trim().length > 0;

/** Submit is allowed once every question has an answer. */
export const complete = (ds: Draft[]) => ds.length > 0 && ds.every(answered);

/** What routee is sent: one reply per question. Text is trimmed; routee keeps it as is. */
export const replies = (ds: Draft[]): Draft[] => ds.map((d) => ({ selected: [...d.selected], text: d.text.trim() }));

interface Key { key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean; isComposing?: boolean }
export type Where = "option" | "text" | "other";
export type Action = "next" | "prev" | "pick" | "submit" | "dismiss" | null;

/** What a key does in the popup. Arrows move between options, Space or Enter picks the focused
 * option, Enter in the text box (or Ctrl+Enter anywhere) submits, Esc dismisses. */
export function questionKey(e: Key, where: Where): Action {
  if (e.isComposing || e.altKey) return null;
  if (e.key === "Escape") return "dismiss";
  if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) return "submit";
  if (e.ctrlKey || e.metaKey) return null;
  if (where === "option") {
    if (e.key === "ArrowDown" || e.key === "ArrowRight") return "next";
    if (e.key === "ArrowUp" || e.key === "ArrowLeft") return "prev";
    if (e.key === " " || e.key === "Enter") return "pick";
  }
  if (where === "text" && e.key === "Enter" && !e.shiftKey) return "submit";
  return null;
}

/** The option to focus after an arrow: round the whole list, so every option can be reached. */
export function step(index: number, count: number, action: "next" | "prev"): number {
  if (count <= 0) return -1;
  return (index + (action === "next" ? 1 : -1) + count) % count;
}
