<!-- Files picked (or dropped) to go with the next prompt. -->
<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { flushSync } from "svelte";
  import { api } from "../api";
  import { pastedImages } from "../paste";
  import Icon from "./Icon.svelte";

  let { onchange }: { onchange: () => void } = $props();

  const IMAGE = /\.(png|jpe?g|gif|webp)$/i;
  let paths = $state.raw<string[]>([]);

  export async function pick() {
    const r = await open({ multiple: true, title: "Attach files" });
    if (r) add(Array.isArray(r) ? r : [r]);
  }

  export function add(more: string[]) {
    const next = [...paths];
    for (const p of more) if (!next.includes(p)) next.push(p);
    set(next);
  }

  export function list(): string[] {
    return paths;
  }

  export function take(): string[] {
    const taken = paths;
    set([]);
    return taken;
  }

  function set(next: string[]) {
    paths = next;
    flushSync();
    onchange();
  }

  // Thumbnails for image attachments, as blob URLs keyed by path.
  let thumbs = $state.raw<Record<string, string>>({});
  const loading = new Set<string>();

  $effect(() => {
    for (const p of paths) {
      if (!IMAGE.test(p) || thumbs[p] || loading.has(p)) continue;
      loading.add(p);
      api.readImageFile(p).then(
        (bytes) => { thumbs = { ...thumbs, [p]: URL.createObjectURL(new Blob([bytes as BlobPart])) }; },
        () => {},
      ).finally(() => loading.delete(p));
    }
    const gone = Object.keys(thumbs).filter((p) => !paths.includes(p));
    if (gone.length) {
      const next = { ...thumbs };
      for (const p of gone) { URL.revokeObjectURL(next[p]); delete next[p]; }
      thumbs = next;
    }
  });

  async function onpaste(e: ClipboardEvent) {
    if ((e.target as HTMLElement | null)?.id !== "prompt") return;
    const imgs = pastedImages(e.clipboardData?.items ?? []);
    if (!imgs.length) return;
    e.preventDefault();
    const saved: string[] = [];
    for (const { file, ext } of imgs) {
      try { saved.push(await api.savePastedImage(new Uint8Array(await file.arrayBuffer()), ext)); } catch {}
    }
    if (saved.length) add(saved);
  }

  const nameOf = (p: string) => p.split(/[\\/]/).pop() || p;
</script>

<svelte:window {onpaste} />

<div class="attach-bar">
  {#each paths as p, i}
    {@const name = nameOf(p)}
    {#if IMAGE.test(name)}
      <span class="attach-thumb" title={name}>
        {#if thumbs[p]}<img src={thumbs[p]} alt={name} />{/if}
        <button class="thumb-x" type="button" aria-label="Remove {name}" onclick={() => set(paths.filter((_, j) => j !== i))}><Icon name="close" size={12} /></button>
      </span>
    {:else}
    <span class="attach-chip" title={p}>
      <span class="dim">{IMAGE.test(name) ? "Image" : "File"}</span><span class="ellipsis">{name}</span>
      <button class="chip-x" type="button" aria-label="Remove {name}" onclick={() => set(paths.filter((_, j) => j !== i))}><Icon name="close" size={12} /></button>
    </span>
    {/if}
  {/each}
</div>
