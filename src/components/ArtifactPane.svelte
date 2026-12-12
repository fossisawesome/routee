<!-- An artifact beside the chat, in the same spot as Changes. Its page runs in a frame served by
     routee's artifact server: nothing it posts is listened to. -->
<script lang="ts">
  import { writeText } from "@tauri-apps/plugin-clipboard-manager";
  import { api } from "../api";
  import type { Artifact } from "../artifacts";
  import { renderMarkdown } from "../markdown";
  import { toast } from "../toasts.svelte";
  import Button from "./Button.svelte";
  import Select from "./Select.svelte";

  let { artifact, session, tick, trusted, pick, close }: { artifact: Artifact; session: string; tick: number; trusted: boolean; pick: (a: Artifact) => void; close: () => void } = $props();
  // Derived, so only a change of answer asks for the page again.
  const may = $derived(trusted);

  let code = $state(false);
  let file = $state<string | null>(null);
  let url = $state("");
  let why = $state("");
  let reads = 0;
  let publishes = 0;

  const content = $derived(artifact.path === undefined ? artifact.versions[artifact.at] : file);
  const filename = $derived(artifact.path === undefined ? `${artifact.name}.${artifact.kind}` : artifact.name);

  // A file is read again when the chat's tools change something.
  $effect(() => {
    tick;
    const path = artifact.path;
    if (path === undefined) return;
    const n = ++reads;
    api.artifactRead(session, path).then(
      (text) => n === reads && (file = text),
      (e) => {
        if (n !== reads) return;
        file = null;
        why = String(e);
      },
    );
  });

  // Sent only when the page or the folder's trust changes, never for each tool result of a running
  // turn. The same page keeps its address, so the frame doesn't reload.
  $effect(() => {
    may;
    const page = content;
    const kind = artifact.kind;
    if (page === null || kind === "md") return;
    const n = ++publishes;
    api.artifactPublish(session, kind, page).then(
      (to) => {
        if (n !== publishes) return;
        url = to;
        why = "";
      },
      (e) => {
        if (n !== publishes) return;
        url = "";
        why = String(e);
      },
    );
  });

  const copy = () => writeText(content ?? "").then(() => toast("Copied", "ok"), (e) => toast(String(e), "err"));
  const save = () => api.artifactSave(filename, content ?? "").catch((e) => toast(String(e), "err"));

  function keydown(e: KeyboardEvent) {
    if (e.key !== "Escape") return;
    // Here Esc is about the panel: it must not stop the turn.
    e.preventDefault();
    e.stopPropagation();
    close();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<aside class="changes artifact" aria-label="Artifact" onkeydown={keydown}>
  <header class="changes-head">
    <span class="bold ellipsis" dir="auto" title={artifact.path ?? artifact.name}>{artifact.name}</span>
    <span class="spacer"></span>
    {#if artifact.path === undefined && artifact.versions.length > 1}
      <Select quiet ariaLabel="Version" value={String(artifact.at)} options={artifact.versions.map((_, i) => ({ value: String(i), label: `v${i + 1}` }))}
        onchange={(v) => artifact.path === undefined && pick({ ...artifact, at: Number(v) })} />
    {/if}
    <Button kind="plain" icon="close" title="Close artifact" onclick={close} />
  </header>
  <div class="artifact-bar">
    <div class="seg" role="group">
      <button type="button" aria-pressed={!code} onclick={() => (code = false)}>Preview</button>
      <button type="button" aria-pressed={code} onclick={() => (code = true)}>Code</button>
    </div>
    <span class="spacer"></span>
    <Button kind="plain" title="Copy the source" onclick={copy}>Copy</Button>
    <Button kind="plain" title="Save to a file" onclick={save}>Save</Button>
  </div>
  <div class="artifact-body">
    {#if content === null}
      <div class="changes-why dim">{why || "Reading…"}</div>
    {:else if code}
      <pre class="artifact-code mono">{content}</pre>
    {:else if artifact.kind === "md"}
      <div class="md msg-ai" dir="auto">{@html renderMarkdown(content)}</div>
    {:else if url}
      <iframe class="artifact-frame" sandbox="allow-scripts" src={url} title={artifact.name}></iframe>
    {:else if why}
      <div class="changes-why dim">{why}</div>
      <pre class="artifact-code mono">{content}</pre>
    {/if}
  </div>
</aside>
