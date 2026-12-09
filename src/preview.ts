// What the preview panel may open: a dev server on this machine. Pure, so `node --test` can load it.

/** "5173", "localhost:3000/app" or a whole address, as an http URL on this machine. Null for
 * anything else, and for `self`: the app's own address must never be framed. */
export function previewUrl(typed: string, self = ""): string | null {
  let s = typed.trim();
  if (/^\d{1,5}$/.test(s)) s = `localhost:${s}`;
  if (!/^[a-z][a-z0-9+.-]*:\/\//i.test(s)) s = `http://${s}`;
  let url: URL;
  try {
    url = new URL(s);
  } catch {
    return null;
  }
  if (url.protocol !== "http:" || url.username || url.password || !url.port) return null;
  if (url.hostname !== "localhost" && url.hostname !== "127.0.0.1") return null;
  const mine = self.replace("127.0.0.1", "localhost");
  return url.host.replace("127.0.0.1", "localhost") === mine ? null : url.href;
}
