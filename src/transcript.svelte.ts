// The chat's transcript as a list of items. An item keeps its object and id for life, so a new entry
// or a streamed token draws only what changed.
import type { Entry, Session } from "./api";
import { chunkStart } from "./paging";

const PAGE = 200;
/** Ids are never reused, so one chat's component can't be handed another chat's item. */
let ids = 0;

type Result = Extract<Entry, { kind: "tool_result" }>;

/** A reply as it streams in. */
export class Reply {
  readonly id = ++ids;
  readonly kind = "reply";
  text = $state("");
}

/** Thinking as it streams in. `touched` is how the user's own click last left it. */
export class LiveThinking {
  readonly id = ++ids;
  readonly kind = "live-thinking";
  text = $state("");
  touched: "open" | "closed" | undefined;
}

/** A tool call; its results are added to it as they arrive. */
export class ToolCall {
  readonly id = ++ids;
  readonly kind = "tool";
  results = $state.raw<Result[]>([]);
  constructor(readonly entry: Extract<Entry, { kind: "tool_use" }>) {}
}

export type Item =
  | Reply
  | LiveThinking
  | ToolCall
  | { id: number; kind: "entry"; entry: Exclude<Entry, { kind: "thinking" | "tool_use" }>; rewind?: number }
  | { id: number; kind: "thinking"; text: string; open: boolean }
  | { id: number; kind: "undo"; entry: number };

export class Transcript {
  items = $state.raw<Item[]>([]);
  /** Showing "Start a chat" above whatever has been added since. */
  empty = $state(false);
  private session: Session | null = null;
  private first = 0;
  private calls = new Map<string, ToolCall>();
  private reply: Reply | null = null;
  private think: LiveThinking | null = null;

  showEmpty() {
    this.reset(null);
    this.empty = true;
    this.items = [];
  }

  /** Long sessions show their last entries; earlier ones load as you scroll up. */
  load(session: Session) {
    this.reset(session);
    this.empty = false;
    this.first = chunkStart(session.entries, session.entries.length, PAGE);
    this.items = this.range(this.first, session.entries.length);
  }

  /** Adds the chunk before the first one shown. False when there is none. */
  earlier(): boolean {
    if (!this.session || this.first <= 0) return false;
    const from = chunkStart(this.session.entries, this.first, PAGE);
    this.items = [...this.range(from, this.first), ...this.items];
    this.first = from;
    return true;
  }

  /** Adds an entry that just arrived at the end. A finished reply or thinking block replaces its
   * live one here (never in `build`, which also makes the older entries that load in above). */
  append(e: Entry) {
    const item = this.build(e);
    if (item?.kind === "entry" && e.kind === "user" && this.session) item.rewind = this.session.entries.length - 1;
    let items = this.items;
    if (e.kind === "assistant" && this.reply) {
      const live = this.reply;
      items = items.filter((x) => x !== live);
      this.reply = null;
    }
    if (e.kind === "thinking") {
      const live = this.think;
      if (item?.kind === "thinking" && live?.touched === "open") item.open = true;
      if (live) items = items.filter((x) => x !== live);
      this.think = null;
    }
    this.items = item ? [...items, item] : items;
  }

  delta(text: string) {
    if (!this.reply) {
      this.reply = new Reply();
      this.items = [...this.items, this.reply];
    }
    this.reply.text += text;
  }

  thinkingDelta(text: string) {
    if (!this.think) {
      this.think = new LiveThinking();
      this.items = [...this.items, this.think];
    }
    this.think.text += text;
  }

  /** The turn is over. Streamed text that never got a final block stays (a stopped turn), and so
   * does partial thinking, folded like a finished block. */
  settle() {
    this.reply = null;
    const live = this.think;
    if (!live) return;
    this.think = null;
    this.items = live.text.trim()
      ? this.items.map((x) => (x === live ? { id: ++ids, kind: "thinking" as const, text: live.text, open: live.touched === "open" } : x))
      : this.items.filter((x) => x !== live);
  }

  private reset(session: Session | null) {
    this.session = session;
    this.first = 0;
    this.calls.clear();
    this.reply = null;
    this.think = null;
  }

  private range(from: number, to: number): Item[] {
    const s = this.session!;
    const marks = new Set((s.checkpoints ?? []).map((c) => c.entry));
    const out: Item[] = [];
    for (let i = from; i < to; i++) {
      const e = s.entries[i];
      const item = this.build(e);
      if (item?.kind === "entry" && e.kind === "user") item.rewind = i;
      if (item) out.push(item);
      // Under a file rewind's notice: the way to undo it.
      if (e.kind === "notice" && marks.has(i)) out.push({ id: ++ids, kind: "undo", entry: i });
    }
    return out;
  }

  /** The item an entry shows as, or null when it shows nothing of its own. */
  private build(e: Entry): Item | null {
    switch (e.kind) {
      case "thinking":
        return { id: ++ids, kind: "thinking", text: e.text, open: false };
      case "tool_use": {
        if (e.name === "TodoWrite") return null;
        const call = new ToolCall(e);
        this.calls.set(e.id, call);
        return call;
      }
      case "tool_result": {
        const call = this.calls.get(e.tool_use_id);
        if (call) {
          call.results = [...call.results, e];
          return null;
        }
        return e.content.trim() ? { id: ++ids, kind: "entry", entry: e } : null;
      }
      case "turn_done":
        return e.account || e.input_tokens || e.output_tokens ? { id: ++ids, kind: "entry", entry: e } : null;
      default:
        return { id: ++ids, kind: "entry", entry: e };
    }
  }
}
