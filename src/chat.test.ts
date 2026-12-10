// Run with `npm test`. What the chat view does, without what it looks like: Chat.svelte is replaced
// by the handles it fills in.
import { test, beforeEach } from "node:test";
import assert from "node:assert/strict";
import { FakeElement, backend, called, calls, later, onDraw, onMount, settle } from "./dev/runes.mjs";

const { SessionView } = await import("./chat.svelte.ts");
const { store } = await import("./state.svelte.ts");
const { toasts } = await import("./toasts.svelte.ts");

/** The chats the backend has. */
let chats: Map<string, any>;
let view: any;

const chat = (id: string, entries: any[] = []) => ({ id, title: id, cwd: "C:/p", updated: 1, status: "", entries, tasks: [], checkpoints: [], context_tokens: 0 });
const draft = (id: string) => JSON.parse(localStorage.getItem(`routee.draft.${id}`) ?? "{}").text ?? "";
const refuses = () => { throw new Error("refused"); };

onMount("Chat.svelte", ({ view: v }: any) => {
  let files: string[] = [];
  const set = (next: string[]) => { files = next; v.saveDraft(); };
  v.input = new FakeElement();
  v.scroller = new FakeElement();
  v.thread = Object.assign(new FakeElement(), { closest: () => ({ getAttribute: () => "https://example.com" }) });
  v.folder = { render() {} };
  v.picker = { render() {}, value: () => ({}), overrides: () => [] };
  v.slashMenu = { key: () => false, close() {} };
  v.queueBar = { render() {} };
  v.attachments = { list: () => files, add: (more: string[]) => set([...files, ...more]), take: () => { const t = files; set([]); return t; } };
});
onMount("ConfirmDialog.svelte", ({ answer }: any) => { queueMicrotask(() => answer(true)); });

beforeEach(() => {
  localStorage.clear();
  store.setSession(null);
  store.config = { compact: { threshold_tokens: 1000 }, default_cwd: "" } as any;
  toasts.list = [];
  calls.length = 0;
  chats = new Map(["a", "b"].map((id) => [id, chat(id)]));
  backend({
    list_sessions: () => [...chats.values()],
    get_session: ({ id }: any) => chats.get(id) ?? refuses(),
    new_session: ({ cwd }: any) => { chats.set("new", { ...chat("new"), cwd: cwd ?? "" }); return chats.get("new"); },
    set_session_cwd: ({ id, cwd }: any) => Object.assign(chats.get(id), { cwd }),
    delete_session: ({ id }: any) => { chats.delete(id); },
    is_busy: () => false,
    queued_prompts: () => [],
    take_returned: () => [],
    folder_trust: () => ({ trusted: true, by: null }),
    send_prompt: () => false,
    stop_turn: () => null,
    open_link: () => null,
  });
  view = new SessionView(() => {}, () => {});
});

const type = (text: string) => {
  view.input.value = text;
  view.input.dispatchEvent(new Event("input"));
};

test("a prompt that couldn't be sent goes back in the box, with its files", async () => {
  await view.open("a");
  type("add the retry");
  view.attachments.add(["C:/log.txt"]);
  backend({ send_prompt: refuses });
  await view.submit();
  assert.equal(view.input.value, "add the retry");
  assert.deepEqual(view.attachments.list(), ["C:/log.txt"]);
});

test("a prompt that couldn't be sent goes back to its own chat when another is open by then", async () => {
  await view.open("a");
  type("add the retry");
  const answer = later();
  backend({ send_prompt: () => answer.promise });
  const sent = view.submit();
  await view.open("b");
  answer.reject(new Error("refused"));
  await sent;
  assert.equal(view.input.value, "");
  assert.equal(draft("a"), "add the retry");
});

test("switching chats quickly shows the last one picked, however slowly the first one loads", async () => {
  const slow = later();
  backend({ get_session: ({ id }: any) => (id === "a" ? slow.promise : chats.get(id)) });
  const first = view.open("a");
  await view.open("b");
  slow.resolve(chats.get("a"));
  await first;
  assert.equal(view.current.id, "b");
});

test("a new chat made while the old one is being shown stays open", async () => {
  await view.open("a");
  // As Ctrl+N does: the view is shown, and a chat made, at once. The list for showing the view comes
  // back while the new chat is still loading.
  const list = later(), made = later();
  let asked = 0;
  backend({
    list_sessions: () => (asked++ ? [...chats.values()] : list.promise),
    get_session: ({ id }: any) => (id === "new" ? made.promise : chats.get(id)),
  });
  const both = [view.show(), view.newSession()];
  await settle();
  list.resolve([...chats.values()]);
  await settle();
  made.resolve(chats.get("new"));
  await Promise.all(both);
  assert.equal(view.current.id, "new");
});

test("a chat keeps its own mode", async () => {
  await view.open("a");
  store.setMode("plan");
  await view.open("b");
  assert.equal(store.mode, "accept-edits");
  await view.open("a");
  assert.equal(store.mode, "plan");
});

test("a new folder goes to the chat it was asked for in, not the one open when it's ready", async () => {
  await view.open("a");
  const slow = later();
  backend({ new_scratch_folder: () => slow.promise });
  view.folderSource.scratch();
  await view.open("b");
  slow.resolve("C:/scratch/1");
  await settle();
  assert.deepEqual(called("set_session_cwd"), [{ id: "a", cwd: "C:/scratch/1" }]);
  assert.equal(view.current.id, "b");
});

test("no new folder is made while a turn runs, since the chat couldn't move to it", async () => {
  backend({ is_busy: () => true, new_scratch_folder: () => "C:/scratch/1" });
  await view.open("a");
  view.folderSource.scratch();
  await settle();
  assert.deepEqual(called("new_scratch_folder"), []);
});

test("leaving a chat doesn't write its draft again, since another window may have changed it", async () => {
  await view.open("a");
  type("typed here");
  localStorage.setItem("routee.draft.a", JSON.stringify({ text: "typed in the other window", attachments: [] }));
  await view.open("b");
  assert.equal(draft("a"), "typed in the other window");
  assert.equal(view.input.value, "");
});

test("a deleted chat leaves no draft behind", async () => {
  await view.open("a");
  type("half typed");
  assert.equal(draft("a"), "half typed");
  await view.remove();
  assert.equal(localStorage.getItem("routee.draft.a"), null);
});

test("what was typed with no chat open is still there after a restart", () => {
  type("half typed");
  const again: any = new SessionView(() => {}, () => {});
  assert.equal(again.input.value, "half typed");
});

test("deleting a chat that isn't open gives the prompt box the focus back", async () => {
  await view.open("a");
  (document as any).activeElement = null;
  await view.remove("b");
  assert.equal(document.activeElement, view.input);
});

test("a chat deleted elsewhere is left", async () => {
  await view.open("a");
  chats.delete("a");
  await view.refreshSessions();
  assert.equal(view.current.id, "b");
});

test("searching a long chat keeps your place in it", async () => {
  chats.set("a", chat("a", Array.from({ length: 650 }, (_, i) => ({ kind: "assistant", text: `${i}`, provider: "claude" }))));
  // Each message is 10 high, once drawn.
  onDraw(() => (view.scroller.scrollHeight = view.log.items.length * 10));
  await view.open("a");
  view.scroller.scrollTop = 700;
  const below = view.scroller.scrollHeight - 700;
  view.find();
  assert.equal(view.log.items.length, 650);
  assert.equal(view.scroller.scrollHeight - view.scroller.scrollTop, below);
  onDraw(undefined);
});

test("only a left or middle click follows a link", async () => {
  await view.open("a");
  const click = (type: string, button: number) => view.thread.dispatchEvent(Object.assign(new Event(type, { cancelable: true }), { button }));
  click("auxclick", 2);
  click("auxclick", 3);
  assert.deepEqual(called("open_link"), []);
  click("click", 0);
  click("auxclick", 1);
  assert.equal(called("open_link").length, 2);
});
