// What in a chat opens beside it. Pure, so `node --test` can load it.
import { fences } from "./markdown.ts";

export type Block = { kind: "html" | "svg"; name: string; code: string };

/** What the panel shows: a file on disk, or the versions of a block with one name. */
export type Artifact =
  | { kind: "html" | "svg" | "md"; name: string; path: string }
  | { kind: "html" | "svg"; name: string; path?: undefined; versions: string[]; at: number };

/** Shorter blocks are read where they are. */
const LINES = 15;

export function blocksIn(text: string): Block[] {
  if (!text.includes("```") && !text.includes("~~~")) return [];
  return fences(text).flatMap(({ lang, code }) => {
    if ((lang !== "html" && lang !== "svg") || code.trimEnd().split("\n").length < LINES) return [];
    const title = /<title[^>]*>([^<]*)<\/title>/i.exec(code)?.[1].trim().slice(0, 60);
    return [{ kind: lang, name: title || (lang === "html" ? "Page" : "Drawing"), code }];
  });
}

/** The documents a tool call wrote. Codex names several files in one edit. */
export function filesIn(tool: string, input: unknown): string[] {
  const path = (input as { file_path?: unknown } | null)?.file_path;
  if (!["Write", "Edit", "MultiEdit"].includes(tool) || typeof path !== "string") return [];
  return path.split(", ").filter((p) => /\.(html|svg|md)$/i.test(p));
}

export function fileArtifact(path: string): Artifact {
  const name = path.split(/[\\/]/).pop() || path;
  return { kind: name.slice(name.lastIndexOf(".") + 1).toLowerCase() as "html" | "svg" | "md", name, path };
}

export function versionsOf(texts: string[], kind: Block["kind"], name: string): string[] {
  const all = texts.flatMap(blocksIn).filter((b) => b.kind === kind && b.name === name).map((b) => b.code);
  return all.filter((code, i) => code !== all[i - 1]);
}
