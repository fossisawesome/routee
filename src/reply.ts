/** Turns selected transcript text into a markdown quote, ready to put in front of the user's reply. */
export function quoteText(selected: string): string {
  const lines = selected.replace(/\r\n?/g, "\n").trim().split("\n");
  if (!lines.join("").trim()) return "";
  return lines.map((l) => (l.trim() ? `> ${l.trimEnd()}` : ">")).join("\n") + "\n\n";
}

/** Adds a quote to the prompt box text: after what is already there, separated by a blank line. */
export function withQuote(current: string, selected: string): string {
  const q = quoteText(selected);
  if (!q) return current;
  const base = current.trimEnd();
  return base ? `${base}\n\n${q}` : q;
}
