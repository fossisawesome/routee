<!-- A yes/no question in routee's own dialog layer (see confirm.ts). -->
<script lang="ts">
  import { onMount } from "svelte";
  import { openModal } from "../modal";
  import Button from "./Button.svelte";

  let { message, title = "", okLabel = "OK", cancelLabel = "Cancel", kind = "info", answer }: {
    message: string;
    title?: string;
    okLabel?: string;
    cancelLabel?: string;
    kind?: "info" | "warning";
    answer: (ok: boolean) => void;
  } = $props();

  let dialog: HTMLDialogElement;
  let close = () => {};
  let settled = false;
  // Answers once, however the dialog is left.
  const finish = (ok: boolean) => {
    if (settled) return;
    settled = true;
    close();
    answer(ok);
  };

  onMount(() => {
    close = openModal(dialog, { escape: () => finish(false), backdrop: () => finish(false) });
    return () => close();
  });
</script>

<dialog bind:this={dialog} class="confirm-dialog" aria-label={title || message}>
  {#if title}<h2 class="t-head">{title}</h2>{/if}
  <p class="confirm-msg" dir="auto">{message}</p>
  <div class="row-flex confirm-actions">
    <span class="spacer"></span>
    <Button onclick={() => finish(false)}>{cancelLabel}</Button>
    <Button kind={kind === "warning" ? "danger" : "primary"} onclick={() => finish(true)}>{okLabel}</Button>
  </div>
</dialog>
