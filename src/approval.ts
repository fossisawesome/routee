// The keys of an approval prompt. Pure, so `node --test` can load it.

interface Key { key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean; repeat: boolean }

/** What a key answers, or null when it isn't an answer. */
export function approvalKey(e: Key): "allow" | "always" | "deny" | "stop" | null {
  // Ctrl+A selects the command text; a held key must not run on into the next approval.
  if (e.ctrlKey || e.metaKey || e.altKey || e.repeat) return null;
  switch (e.key) {
    case "y": return "allow";
    case "a": return "always";
    case "n": return "deny";
    // Esc means stop, as everywhere else.
    case "Escape": return "stop";
    default: return null;
  }
}
