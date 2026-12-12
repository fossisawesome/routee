// The questions agents are waiting on, as this window knows them. routee keeps the real list, so
// a window that opens or reloads while one waits loads it and shows the popup again.
import { api, type Asked } from "./api";

class Questions {
  /** Oldest first; the popup shows the first. */
  list = $state.raw<Asked[]>([]);

  get current(): Asked | null {
    return this.list[0] ?? null;
  }

  async load() {
    try {
      const got = await api.pendingQuestions();
      // One that arrived as an event while loading stays.
      this.list = [...got, ...this.list.filter((q) => !got.some((g) => g.request_id === q.request_id))];
    } catch (e) {
      console.warn("routee: questions:", e);
    }
  }

  add(q: Asked) {
    if (!this.list.some((x) => x.request_id === q.request_id)) this.list = [...this.list, q];
  }

  remove(id: string) {
    if (this.list.some((x) => x.request_id === id)) this.list = this.list.filter((x) => x.request_id !== id);
  }

  waitingIn(sessionId: string) {
    return this.list.some((q) => q.session_id === sessionId);
  }
}

export const questions = new Questions();
