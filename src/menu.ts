// What a right-click offers. ContextMenu.svelte finds what was clicked; this decides the items.

export type MenuId = "cut" | "copy" | "paste" | "all" | "rename" | "delete" | "pin" | "archive";
export interface MenuItem { id: MenuId; label: string; disabled?: boolean }
export interface MenuTarget {
  /** A box you can type in. */
  field?: { selected: boolean; secret: boolean; readOnly: boolean; empty: boolean };
  /** A chat's row in the sidebar. */
  chat?: { pinned: boolean; archived: boolean };
  /** Selected text under the pointer. */
  selection?: boolean;
}

export function menuItems({ field, chat, selection }: MenuTarget): MenuItem[] {
  if (field) {
    const out = field.selected && !field.secret;
    return [
      { id: "cut", label: "Cut", disabled: !out || field.readOnly },
      { id: "copy", label: "Copy", disabled: !out },
      // Not greyed out for an empty clipboard: it is only read once Paste is chosen.
      { id: "paste", label: "Paste", disabled: field.readOnly },
      { id: "all", label: "Select all", disabled: field.empty },
    ];
  }
  if (chat) {
    return [
      ...(chat.archived ? [] : [{ id: "pin" as const, label: chat.pinned ? "Unpin" : "Pin" }]),
      { id: "rename", label: "Rename" },
      { id: "archive", label: chat.archived ? "Unarchive" : "Archive" },
      { id: "delete", label: "Delete" },
    ];
  }
  return selection ? [{ id: "copy", label: "Copy" }] : [];
}
