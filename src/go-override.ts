/** The text that runs a prompt past the judge's clarifying question ("Run as is"). */
export function runAsIsText(prompt: string): string {
  // Overrides are read from the request, and in a design brief the request sits inside the brief.
  // `/go` is the override the router reads; `!go` no longer is. The brief test matches
  // designRequest in tools.ts.
  const inBrief = prompt.startsWith("[routee design]") && /\nRequest:\n[\s\S]*\n\nWhen done,/.test(prompt);
  return inBrief ? prompt.replace("\nRequest:\n", "\nRequest:\n/go ") : `/go ${prompt}`;
}
