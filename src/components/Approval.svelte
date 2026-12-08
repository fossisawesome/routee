<!-- One approval prompt. Built again for each request. -->
<script lang="ts">
  import { untrack } from "svelte";
  import { api } from "../api";
  import { answer, shell, type Pending } from "../shell.svelte";
  import Button from "./Button.svelte";

  let { request, more }: { request: Pending; more: number } = $props();
  const p = untrack(() => request);

  function describeInput(tool: string, input: any): string {
    if (!input) return "";
    // Codex says why it asks, and may ask to write outside the project (grant_root).
    const why = [input.reason ? `why: ${input.reason}` : "", input.grant_root ? `wants write access to: ${input.grant_root}` : ""].filter(Boolean).join("\n");
    const withWhy = (s: string) => (why ? `${why}\n\n${s}` : s);
    if (tool === "Bash") return withWhy(input.command ?? "");
    if (input.file_path !== undefined) {
      const parts = [input.file_path || "(files not named)"];
      if (input.old_string !== undefined) parts.push(`\n- ${String(input.old_string).split("\n").join("\n- ")}\n+ ${String(input.new_string).split("\n").join("\n+ ")}`);
      else if (input.content !== undefined) parts.push(`\n${String(input.content).slice(0, 2000)}`);
      else if (input.diff) parts.push(`\n${String(input.diff).slice(0, 4000)}`);
      return withWhy(parts.join(""));
    }
    return JSON.stringify(input, null, 2).slice(0, 3000);
  }

  // Esc means stop, as everywhere else: deny this, and end the turn rather than let it carry on.
  function denyAndStop() {
    answer(p, false);
    api.stopTurn(p.session_id);
  }

  // Listeners on the dialog itself: a key handled here must never reach the window's shortcuts.
  function open(d: HTMLDialogElement) {
    const keydown = (e: KeyboardEvent) => {
      e.stopPropagation();
      // Ctrl+A selects the command text; a held key must not run on into the next approval.
      if (e.ctrlKey || e.metaKey || e.altKey || e.repeat) return;
      if (e.key !== "y" && e.key !== "a" && e.key !== "n" && e.key !== "Escape") return;
      // Answering refocuses the prompt; without this the key would be typed into it.
      e.preventDefault();
      if (e.key === "Escape") denyAndStop();
      else answer(p, e.key !== "n", e.key === "a");
    };
    const cancel = (e: Event) => e.preventDefault();
    d.addEventListener("keydown", keydown);
    d.addEventListener("cancel", cancel);
    shell.dialog = d;
    d.showModal();
    d.querySelector<HTMLButtonElement>(".btn.primary")!.focus();
    return () => {
      if (shell.dialog === d) shell.dialog = null;
    };
  }
</script>

<dialog class="approve" aria-label="Approve {p.tool_name}" {@attach open}>
  <div class="dlg-head">
    <div class="label" style="margin: 0">Approval needed</div>
    <h2 class="t-head ellipsis" title={p.tool_name}>{p.tool_name}</h2>
  </div>
  <pre class="dlg-code mono wrap-any">{describeInput(p.tool_name, p.input)}</pre>
  <div class="dlg-actions">
    <Button kind="plain" title="Deny and stop the whole turn" onclick={denyAndStop}>Deny and stop<kbd class="kbd">Esc</kbd></Button>
    <span class="dim t-small">{more > 0 ? `${more} more waiting` : ""}</span>
    <span class="spacer"></span>
    <Button onclick={() => answer(p, false)}>Deny<kbd class="kbd">N</kbd></Button>
    <Button title="Always allow {p.tool_name}" onclick={() => answer(p, true, true)}>Always allow<kbd class="kbd">A</kbd></Button>
    <Button kind="primary" onclick={() => answer(p, true)}>Allow<kbd class="kbd">Y</kbd></Button>
  </div>
</dialog>
