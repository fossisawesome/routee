// What the sidebar shows, set by the shell and the chat view.
import type { SessionSummary } from "./api";
import { markSeen } from "./chat-status";

class SidebarState {
  chats = $state.raw<SessionSummary[]>([]);
  current = $state<string | null>(null);
  view = $state<"chat" | "design" | "settings">("chat");
  /** In a narrow window the sidebar is a sheet over the view. */
  open = $state(false);
  /** Bumped to redraw: the list may be the same array, times move on, and notices change. */
  tick = $state(0);

  render(chats: SessionSummary[], current: string | null) {
    this.chats = chats;
    this.current = current;
    const open = chats.find((c) => c.id === current);
    if (open && open.status !== "running" && open.status !== "waiting") markSeen(open.id);
    this.redraw();
  }

  redraw() {
    this.tick++;
  }
}

export const sidebar = new SidebarState();
