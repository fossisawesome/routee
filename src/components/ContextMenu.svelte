<!-- routee's right-click menu, in place of the browser's. It sits outside #app and the dialog layer,
     so nothing makes it inert, and it never takes focus: Cut and Paste act where the caret is. -->
<script lang="ts">
  import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";
  import { menuItems, type MenuId, type MenuItem } from "../menu";
  import { whenModalOpens } from "../modal";
  import { deleteChat, markChat, renameChat } from "../shell.svelte";
  import { sidebar } from "../sidebar-state.svelte";
  import { toast } from "../toasts.svelte";

  type Field = HTMLInputElement | HTMLTextAreaElement;
  const TYPED = ["text", "search", "url", "email", "tel", "password", "number"];

  interface Menu { x: number; y: number; items: MenuItem[]; run: (id: MenuId) => void }
  let menu = $state.raw<Menu | null>(null);
  let active = $state(-1);
  let node: HTMLElement | undefined;

  const fail = (e: unknown) => toast(String(e), "err");
  const close = () => (menu = null);
  whenModalOpens(close);

  async function editField(f: Field, id: MenuId, start: number | null, end: number | null, text: string) {
    if (id === "copy") return writeText(text);
    if (id === "cut") await writeText(text);
    const pasted = id === "paste" ? await readText().catch(() => "") : "";
    // The box may be gone, or behind a dialog that opened meanwhile.
    f.focus();
    if (!f.isConnected || document.activeElement !== f) return;
    // execCommand keeps the box's own undo and tells whoever listens for input.
    if (id === "all") f.select();
    else if (id === "paste" && pasted) document.execCommand("insertText", false, pasted);
    else if (id === "cut" && f.selectionStart === start && f.selectionEnd === end) document.execCommand("delete");
  }

  function fieldAt(el: Element): Field | null {
    const f = el.closest<Field>("input, textarea");
    if (!f || f.disabled) return null;
    return f instanceof HTMLTextAreaElement || TYPED.includes(f.type) ? f : null;
  }

  /** The selected text, if the click was on it. */
  function selectionAt(x: number, y: number): string {
    const s = getSelection();
    if (!s || s.isCollapsed) return "";
    const on = Array.from(s.getRangeAt(0).getClientRects()).some((r) => x >= r.left && x <= r.right && y >= r.top && y <= r.bottom);
    return on ? s.toString() : "";
  }

  function build(e: MouseEvent): Menu | null {
    const el = e.target as Element;
    const at = { x: e.clientX, y: e.clientY };
    const f = fieldAt(el);
    if (f) {
      if (document.activeElement !== f) f.focus();
      const { selectionStart: start, selectionEnd: end } = f;
      const text = start === null || end === null ? "" : f.value.slice(start, end);
      const items = menuItems({ field: { selected: !!text, secret: f.type === "password", readOnly: f.readOnly, empty: !f.value } });
      return { ...at, items, run: (id) => { editField(f, id, start, end, text).catch(fail); } };
    }
    const chat = el.closest<HTMLElement>(".sess-item[data-k]")?.dataset.k?.slice(2);
    if (chat) {
      const row = sidebar.chats.find((c) => c.id === chat);
      const marks = { pinned: !!row?.pinned, archived: !!row?.archived };
      const run = (id: MenuId) => {
        if (id === "pin") return markChat(chat, !marks.pinned, false);
        if (id === "archive") return markChat(chat, false, !marks.archived);
        return id === "rename" ? renameChat(chat) : deleteChat(chat);
      };
      return { ...at, items: menuItems({ chat: marks }), run: (id) => { run(id).catch(fail); } };
    }
    const text = selectionAt(e.clientX, e.clientY);
    const items = menuItems({ selection: !!text });
    return items.length ? { ...at, items, run: () => { writeText(text).catch(fail); } } : null;
  }

  function choose(item: MenuItem | undefined) {
    if (!menu || !item || item.disabled) return;
    const { run } = menu;
    close();
    run(item.id);
  }

  function move(by: number) {
    const items = menu!.items;
    const n = items.length;
    let i = active < 0 && by < 0 ? 0 : active;
    for (let step = 0; step < n; step++) {
      i = (i + by + n) % n;
      if (!items[i].disabled) return void (active = i);
    }
  }

  // While the menu is up every key is its own: Enter must not send the prompt, nor Y approve.
  function keydown(e: KeyboardEvent) {
    if (!menu || (e.altKey && e.key === "F4")) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    if (e.key === "ArrowDown") move(1);
    else if (e.key === "ArrowUp") move(-1);
    else if (e.key === "Enter" || e.key === " ") choose(menu.items[active]);
    else if (e.key === "Escape" || e.key === "Tab") close();
  }

  const outside = (e: Event) => {
    if (menu && !node?.contains(e.target as Node)) close();
  };

  function open(e: MouseEvent) {
    e.preventDefault();
    // A right-click on the menu itself leaves it be.
    if (node?.contains(e.target as Node)) return;
    active = -1;
    menu = build(e);
  }

  $effect(() => {
    window.addEventListener("contextmenu", open, true);
    window.addEventListener("keydown", keydown, true);
    window.addEventListener("mousedown", outside, true);
    window.addEventListener("wheel", outside, { capture: true, passive: true });
    window.addEventListener("blur", close);
    window.addEventListener("resize", close);
    return () => {
      window.removeEventListener("contextmenu", open, true);
      window.removeEventListener("keydown", keydown, true);
      window.removeEventListener("mousedown", outside, true);
      window.removeEventListener("wheel", outside, true);
      window.removeEventListener("blur", close);
      window.removeEventListener("resize", close);
    };
  });

  /** Puts the menu at the pointer, flipped where it would leave the window. */
  function place(m: Menu) {
    return (el: HTMLElement) => {
      node = el;
      el.style.left = `${m.x + el.offsetWidth > innerWidth ? Math.max(0, m.x - el.offsetWidth) : m.x}px`;
      el.style.top = `${m.y + el.offsetHeight > innerHeight ? Math.max(0, m.y - el.offsetHeight) : m.y}px`;
      const still = (e: Event) => e.preventDefault();
      el.addEventListener("mousedown", still);
      return () => {
        el.removeEventListener("mousedown", still);
        if (node === el) node = undefined;
      };
    };
  }
</script>

{#if menu}
  {#key menu}
    <div class="ctx" role="menu" {@attach place(menu)}>
      {#each menu.items as item, i (item.id)}
        <button type="button" role="menuitem" tabindex="-1" class={[i === active && "on"]} aria-disabled={item.disabled || undefined}
          onpointerenter={() => (active = item.disabled ? -1 : i)} onpointerleave={() => (active = -1)} onclick={() => choose(item)}>{item.label}</button>
      {/each}
    </div>
  {/key}
{/if}
