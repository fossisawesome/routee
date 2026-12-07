// The unsent prompt and files of each session. The prompt box is shared, so switching sessions
// swaps its contents. Kept in memory only.

export interface Draft {
  text: string;
  attachments: string[];
}

const empty = (): Draft => ({ text: "", attachments: [] });

export class Drafts {
  private map = new Map<string, Draft>();

  /** Keeps `current` for the session being left and returns what the box should show for `to`.
   * With no session being left, what's in the box goes along. */
  swap(from: string | undefined, to: string, current: Draft): Draft {
    if (from === to) return current;
    if (from === undefined) this.add(to, current);
    else this.map.set(from, current);
    const next = this.map.get(to) ?? empty();
    this.map.delete(to);
    return next;
  }

  /** Puts something back for a session that isn't open: returned prompts go first. */
  add(id: string, more: Partial<Draft>) {
    const d = this.map.get(id) ?? empty();
    this.map.set(id, {
      text: [more.text, d.text].filter(Boolean).join("\n\n"),
      attachments: [...new Set([...d.attachments, ...(more.attachments ?? [])])],
    });
  }

  clearText(id: string) {
    const d = this.map.get(id);
    if (d) d.text = "";
  }
}
