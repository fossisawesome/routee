<!-- Files picked (or dropped) to go with the next prompt. -->
<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { flushSync } from "svelte";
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

  const nameOf = (p: string) => p.split(/[\\/]/).pop() || p;
</script>

<div class="attach-bar">
  {#each paths as p, i}
    {@const name = nameOf(p)}
    <span class="attach-chip" title={p}>
      <span class="dim">{IMAGE.test(name) ? "Image" : "File"}</span><span class="ellipsis">{name}</span>
      <button class="chip-x" type="button" aria-label="Remove {name}" onclick={() => set(paths.filter((_, j) => j !== i))}><Icon name="close" size={12} /></button>
    </span>
  {/each}
</div>
