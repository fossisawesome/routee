// The side chat: a temporary, read-only helper beside the open chat. The engine knows it as a hidden
// session; nothing in it reaches the main chat.
import { api, type UiEvent } from "./api";
import { toast } from "./toasts.svelte";
import { Transcript } from "./transcript.svelte";

export class SideChat {
  open = $state(false);
  draft = $state("");
  busy = $state(false);
  readonly log = new Transcript();
  /** Goes up as the answer grows, so the panel can follow it down. */
  grown = $state(0);
  private id: string | null = null;
  private parent: string | null = null;
  private asked = 0;

  /** Shows the side chat belonging to `parent`. */
  async follow(parent: string | null) {
    if (parent === this.parent && this.id) return;
    const mine = ++this.asked;
    if (parent !== this.parent) {
      this.parent = parent;
      this.id = null;
      this.busy = false;
      this.draft = "";
      this.log.showEmpty();
    }
    if (!parent) return;
    try {
      const s = await api.sideChat(parent);
      const busy = await api.isBusy(s.id);
      // A newer call for the same chat loads it just as well.
      if (this.parent !== parent || (mine !== this.asked && this.id)) return;
      this.id = s.id;
      this.busy = busy;
      this.log.load(s);
      this.grown++;
    } catch (e) {
      toast(String(e), "err");
    }
  }

  async ask(parent: string | null, question: string) {
    const text = question.trim();
    await this.follow(parent);
    const id = this.id;
    if (!text || !id || this.parent !== parent) {
      this.draft = text;
      return;
    }
    this.draft = "";
    try {
      // Plan mode: the engine forces it for a side chat whatever is sent.
      if (await api.sendPrompt(id, text, "plan")) toast("Queued · runs when this answer ends", "dim");
    } catch (e) {
      this.draft = text;
      toast(String(e), "err");
    }
  }

  stop() {
    if (this.id) api.stopTurn(this.id).catch((e) => toast(String(e), "err"));
  }

  async clear() {
    const parent = this.parent;
    if (!parent) return;
    try {
      await api.sideClear(parent);
    } catch (e) {
      toast(String(e), "err");
      return;
    }
    this.parent = null;
    await this.follow(parent);
  }

  onEvent(e: UiEvent) {
    if (!this.id || !("session_id" in e) || e.session_id !== this.id) return;
    if (e.type === "entry") this.log.append(e.entry);
    else if (e.type === "delta") this.log.delta(e.text);
    else if (e.type === "busy") {
      this.busy = e.busy;
      if (!e.busy) this.log.settle();
    } else return;
    this.grown++;
  }
}
