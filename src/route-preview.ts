// The route preview under the prompt box: the model, effort and price the router would pick for
// the draft, before it is sent. It only asks `route_estimate`, which guesses locally from the
// wording (no judge call, nothing paid or logged), and only after typing pauses.
import type { Effort, Mode, RouteEstimate } from "./api.ts";
import { cost } from "./format.ts";

/** How long typing must pause before the preview asks. */
export const PREVIEW_DELAY_MS = 600;
/** What the label says it is: the judge isn't asked. */
export const PREVIEW_HINT = "A quick local guess from the wording and the chat so far. The judge isn't asked, so the real route can differ.";

/** What a preview is of. */
export interface PreviewAsk {
  text: string;
  mode: Mode;
  sessionId: string | null;
  model?: string;
  effort?: Effort;
}

/** The line shown for an estimate. The phone shows the same words (`estimate_label` in router.rs). */
export function estimateLabel(est: RouteEstimate): string {
  const d = est.decision;
  const line = `Estimate: ${d.alias} · ${d.effort}`;
  return est.cost_usd === null ? line : `${line} · ~${cost(est.cost_usd)}`;
}

/** Same ask, same answer: used to skip asking again for a draft that hasn't changed. */
export function previewKey(a: PreviewAsk): string | null {
  const text = a.text.trim();
  if (!text) return null;
  return JSON.stringify([text, a.mode, a.sessionId, a.model ?? "", a.effort ?? ""]);
}

interface Timers {
  set(fn: () => void, ms: number): unknown;
  clear(id: unknown): void;
}

/** Asks for the label after a pause in typing, and drops answers that came back too late. */
export class RoutePreview {
  private timer: unknown;
  private seq = 0;
  private key: string | null = null;
  private ask: (a: PreviewAsk) => Promise<RouteEstimate>;
  private show: (label: string) => void;
  private delay: number;
  private timers: Timers;

  constructor(
    ask: (a: PreviewAsk) => Promise<RouteEstimate>,
    show: (label: string) => void,
    delay = PREVIEW_DELAY_MS,
    timers: Timers = { set: (fn, ms) => setTimeout(fn, ms), clear: (id) => clearTimeout(id as ReturnType<typeof setTimeout>) },
  ) {
    this.ask = ask;
    this.show = show;
    this.delay = delay;
    this.timers = timers;
  }

  /** The draft (or its model, effort or chat) changed. An empty draft clears the label. */
  update(a: PreviewAsk | null) {
    const key = a ? previewKey(a) : null;
    if (key === this.key) return;
    this.key = key;
    this.seq++;
    if (this.timer !== undefined) this.timers.clear(this.timer);
    this.timer = undefined;
    if (!a || key === null) {
      this.show("");
      return;
    }
    const mine = this.seq;
    this.timer = this.timers.set(() => {
      this.timer = undefined;
      this.ask({ ...a, text: a.text.trim() }).then(
        (est) => { if (mine === this.seq) this.show(estimateLabel(est)); },
        () => { if (mine === this.seq) this.show(""); },
      );
    }, this.delay);
  }

  /** The draft was sent or left behind. */
  clear() {
    this.update(null);
  }
}
