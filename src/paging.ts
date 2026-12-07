// Where to cut a long transcript into pages. Pure, so `node --test` can load it.

type E = { kind: string; id?: string; tool_use_id?: string };

/** Where a chunk ending at `end` starts: `page` entries back, moved earlier until every tool
 * result in the chunk has its call in it too (parallel calls put several calls before their
 * results). A result whose call isn't in the transcript at all doesn't move it. */
export function chunkStart(entries: E[], end: number, page: number): number {
  let i = Math.max(0, end - page);
  const where = new Map<string, number>();
  entries.forEach((e, k) => { if (e.kind === "tool_use" && e.id) where.set(e.id, k); });
  for (let k = end - 1; k >= i; k--) {
    const e = entries[k];
    const at = e.kind === "tool_result" && e.tool_use_id ? where.get(e.tool_use_id) : undefined;
    if (at !== undefined && at < i) i = at;
  }
  return i;
}
