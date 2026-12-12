// The logic behind routee's own file picker (components/PathPicker.svelte), kept apart so it can be tested.

export interface DirEntry { name: string; path: string; dir: boolean; hidden: boolean }
export interface Crumb { name: string; path: string }

/** A path as clickable parts: `C:\a\b` is C:\, a, b; `/a/b` is /, a, b. */
export function crumbs(path: string): Crumb[] {
  const win = /^([A-Za-z]:)[\\/]*/.exec(path);
  if (win) {
    const out: Crumb[] = [{ name: win[1], path: `${win[1]}\\` }];
    let at = out[0].path;
    for (const part of path.slice(win[0].length).split(/[\\/]+/).filter(Boolean)) {
      at = at.endsWith("\\") ? at + part : `${at}\\${part}`;
      out.push({ name: part, path: at });
    }
    return out;
  }
  if (path.startsWith("/")) {
    const out: Crumb[] = [{ name: "/", path: "/" }];
    let at = "";
    for (const part of path.split("/").filter(Boolean)) {
      at += `/${part}`;
      out.push({ name: part, path: at });
    }
    return out;
  }
  return path ? [{ name: path, path }] : [];
}

export interface ViewOpts {
  /** "folder" lists only folders: files can't be chosen, so they would only be in the way. */
  mode: "folder" | "files";
  showHidden: boolean;
  query: string;
}

/** What the list shows: hidden items only if asked for, only what matches the search. */
export function visible(entries: DirEntry[], { mode, showHidden, query }: ViewOpts): DirEntry[] {
  const q = query.trim().toLowerCase();
  return entries.filter((e) => (showHidden || !e.hidden) && (mode === "files" || e.dir) && (!q || e.name.toLowerCase().includes(q)));
}

/** Adds or takes away one path, keeping the order they were picked in. */
export function toggled(picked: string[], path: string): string[] {
  return picked.includes(path) ? picked.filter((p) => p !== path) : [...picked, path];
}

/** The last part of a path, for showing a chosen file. */
export function baseName(path: string): string {
  return path.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || path;
}
