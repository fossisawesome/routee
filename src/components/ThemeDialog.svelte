<!-- Asks for the new theme's name (window.prompt doesn't work in this webview). -->
<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { openModal } from "../modal";
  import Button from "./Button.svelte";

  let { of, save, closed }: {
    /** The theme being copied. */
    of: string;
    /** True when it was saved. */
    save: (name: string) => Promise<boolean>;
    closed: () => void;
  } = $props();

  let name = $state(untrack(() => `${of}-custom`));
  let dialog: HTMLDialogElement;
  let release = () => {};

  function close() {
    release();
    closed();
  }

  async function submit() {
    if (name.trim() && (await save(name.trim()))) close();
  }

  onMount(() => {
    release = openModal(dialog, { escape: close, backdrop: close });
    dialog.querySelector("input")?.select();
    return () => release();
  });
</script>

<dialog bind:this={dialog} class="form-dialog" aria-label="New theme">
  <h2 class="t-head">New theme</h2>
  <p class="dim dialog-text">A copy of {of} you can edit in ~/.routee/themes.</p>
  <input class="field" type="text" bind:value={name} aria-label="Theme name" onkeydown={(e) => { if (e.key === "Enter") { e.preventDefault(); submit(); } }} />
  <div class="design-add-row end">
    <Button kind="plain" onclick={close}>Cancel</Button>
    <Button kind="primary" onclick={submit}>Save</Button>
  </div>
</dialog>
