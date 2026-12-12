/** What the prompt box's button does: stop the running turn, or send the prompt.
 * While a turn runs and the box is empty it stops; once something is typed it sends (queued behind the turn). */
export function composerAction(busy: boolean, typed: boolean): "send" | "stop" {
  return busy && !typed ? "stop" : "send";
}
