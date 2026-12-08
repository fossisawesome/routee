// How a tool call reads in the transcript. Pure, so `node --test` can load it.

const TOOL_KEYS: Record<string, string[]> = {
  Read: ["file_path"],
  Write: ["file_path"],
  Edit: ["file_path"],
  MultiEdit: ["file_path"],
  NotebookEdit: ["notebook_path"],
  Bash: ["command"],
  Grep: ["pattern", "path"],
  Glob: ["pattern"],
  WebFetch: ["url"],
  WebSearch: ["query"],
  Task: ["description"],
  Agent: ["description"],
};

/** The user's request inside a design-tab brief, or null for ordinary prompts. */
export function designRequest(text: string): string | null {
  if (!text.startsWith("[routee design]")) return null;
  const m = /\nRequest:\n([\s\S]*)\n\nWhen done,/.exec(text);
  return m ? m[1] : null;
}

export function toolLabel(name: string) {
  if (name === "mcp__routee__opencode_task" || name === "opencode_task") return "opencode";
  if (name.startsWith("mcp__routee__design_")) return `design ${name.slice("mcp__routee__design_".length)}`;
  if (name.startsWith("design_")) return `design ${name.slice("design_".length)}`;
  if (name.startsWith("mcp__")) return name.slice(5).replace("__", ":");
  return name;
}

export function toolSummary(name: string, input: any): string {
  if (!input || typeof input !== "object") return "";
  if (name === "mcp__routee__opencode_task" || name === "opencode_task") return String(input.prompt ?? "").split("\n")[0].slice(0, 120);
  if (name === "TodoWrite") return `${(input.todos ?? []).length} tasks`;
  if (name.startsWith("mcp__routee__design_") || name.startsWith("design_")) {
    return [input.name, input.id, input.width && `${input.width}×${input.height}`, input.reply].filter(Boolean).join(" · ");
  }
  const keys = TOOL_KEYS[name];
  if (keys) return keys.map((k) => input[k]).filter(Boolean).join(" in ").slice(0, 200);
  const s = JSON.stringify(input);
  return s.length > 140 ? s.slice(0, 140) + "…" : s;
}

export function countDiff(input: any) {
  const edits = input?.edits ?? [input];
  let add = 0, del = 0;
  for (const e of edits) {
    if (e?.old_string !== undefined) del += String(e.old_string).split("\n").length;
    if (e?.new_string !== undefined) add += String(e.new_string).split("\n").length;
    if (e?.content !== undefined) add += String(e.content).split("\n").length;
  }
  return { add, del };
}

export interface DiffRow {
  kind: "diff-del" | "diff-add" | "dim";
  text: string;
}

/** The first lines of what an edit changes, or null when the call carries no edit. */
export function diffRows(input: any): DiffRow[] | null {
  const edits: { old_string?: string; new_string?: string }[] =
    input?.edits ?? (input?.old_string !== undefined ? [input] : input?.content !== undefined ? [{ new_string: input.content }] : []);
  if (!edits.length) return null;
  const rows: DiffRow[] = [];
  let shown = 0;
  for (const e of edits) {
    for (const l of String(e.old_string ?? "").split("\n").filter((x, i, a) => x || i < a.length - 1)) {
      if (shown++ > 40) break;
      rows.push({ kind: "diff-del", text: "- " + l });
    }
    for (const l of String(e.new_string ?? "").split("\n")) {
      if (shown++ > 40) break;
      rows.push({ kind: "diff-add", text: "+ " + l });
    }
  }
  if (shown > 40) rows.push({ kind: "dim", text: "…" });
  return rows;
}
