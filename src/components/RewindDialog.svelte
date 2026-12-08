<!-- What to put back when rewinding to before a message. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { openModal } from "../modal";
  import Button from "./Button.svelte";

  let { hasFiles, choose, closed }: { hasFiles: boolean; choose: (conversation: boolean, code: boolean) => void; closed: () => void } = $props();

  let dialog: HTMLDialogElement;
  const choices = [
    { label: "Conversation and code", hint: "Removes these messages and puts the files back.", conversation: true, code: true },
    { label: "Conversation only", hint: "Removes these messages. Files stay as they are.", conversation: true, code: false },
    { label: "Code only", hint: "Puts the files back. The conversation stays.", conversation: false, code: true },
  ];

  let close = () => {};

  onMount(() => {
    close = openModal(dialog, { escape: () => close() });
    return () => close();
  });
</script>

<dialog bind:this={dialog} class="rewind-dialog" aria-label="Rewind" onclose={closed}>
  <h2 class="t-head">Rewind to before this message</h2>
  {#each choices as c}
    <button class="rewind-choice" type="button" disabled={c.code && !hasFiles} onclick={() => { close(); choose(c.conversation, c.code); }}>
      <span class="bold">{c.label}</span><span class="dim t-small">{c.hint}</span>
    </button>
  {/each}
  <div class="dim t-small">{hasFiles
    ? "Removed messages can't be brought back; a code rewind can be undone. Secret files (.env, *.pem, *.key) are never touched."
    : "Removed messages can't be brought back. This message has no file checkpoint, so code can't be rewound."}</div>
  <Button kind="plain" onclick={() => close()}>Cancel</Button>
</dialog>
