// The unsent prompt and files of each session. The prompt box is shared, so switching sessions
// swaps its contents. Stored, so closing routee doesn't lose them.

export interface Draft {
  text: string;
  attachments: string[];
}

type Disk = Pick<Storage, "getItem" | "setItem" | "removeItem">;

const empty = (): Draft => ({ text: "", attachments: [] });
/** `""` is the box with no session. */
const key = (id: string) => `routee.draft.${id}`;

export class Drafts {
  private disk: Disk;

  constructor(disk: Disk = localStorage) {
    this.disk = disk;
  }

  load(id: string): Draft {
    try {
      return { ...empty(), ...JSON.parse(this.disk.getItem(key(id)) ?? "{}") };
    } catch {
      return empty();
    }
  }

  keep(id: string, d: Draft) {
    if (!d.text && !d.attachments.length) return this.drop(id);
    try {
      this.disk.setItem(key(id), JSON.stringify(d));
    } catch {
      // Storage is full: the box still has it until routee closes.
    }
  }

  drop(id: string) {
    this.disk.removeItem(key(id));
  }

  /** What the box should show for `to`. The session being left was saved as it was typed, and is
   * not written again: another window may have typed there since. With no session being left,
   * what's in the box goes along. */
  swap(from: string | undefined, to: string, current: Draft): Draft {
    if (from === to) return current;
    if (from === undefined) {
      this.add(to, current);
      this.drop("");
    }
    return this.load(to);
  }

  /** Puts something back for a session that isn't open: returned prompts go first. */
  add(id: string, more: Partial<Draft>) {
    const d = this.load(id);
    this.keep(id, {
      text: [more.text, d.text].filter(Boolean).join("\n\n"),
      attachments: [...new Set([...d.attachments, ...(more.attachments ?? [])])],
    });
  }

  clearText(id: string) {
    this.keep(id, { ...this.load(id), text: "" });
  }
}
