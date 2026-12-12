const TYPES: Record<string, string> = { "image/png": "png", "image/jpeg": "jpg", "image/gif": "gif", "image/webp": "webp" };

export interface PastedImage {
  file: File;
  ext: string;
}

/** The image files on the clipboard, in order. Empty when the paste is just text. */
export function pastedImages(items: ArrayLike<{ kind: string; type: string; getAsFile(): File | null }>): PastedImage[] {
  const out: PastedImage[] = [];
  for (const it of Array.from(items)) {
    const ext = TYPES[it.type];
    if (it.kind !== "file" || !ext) continue;
    const file = it.getAsFile();
    if (file) out.push({ file, ext });
  }
  return out;
}
