<!-- A number box with routee's own + and - buttons, in place of the browser's spinner. The box stays a
     real number input (arrow keys, validation, the same events), so the code around it is unchanged.
     Holding a button repeats; the change event fires once, when it is let go. -->
<script lang="ts">
  import { stepNumber } from "../numstep";
  import Icon from "./Icon.svelte";

  type Handler = (e: Event & { currentTarget: HTMLInputElement }) => void;
  let { id, value, min, max, step, width, ariaLabel, placeholder, el = $bindable(), oninput, onchange, onblur }: {
    id?: string;
    value: string | number;
    min?: number;
    max?: number;
    step?: number;
    width?: string;
    ariaLabel?: string;
    placeholder?: string;
    el?: HTMLInputElement;
    oninput?: Handler;
    onchange?: Handler;
    onblur?: Handler;
  } = $props();

  let timer: ReturnType<typeof setTimeout> | undefined;

  function bump(dir: 1 | -1) {
    if (!el) return;
    el.value = stepNumber(el.value, dir, { step, min, max });
    el.dispatchEvent(new Event("input", { bubbles: true }));
  }

  function press(dir: 1 | -1) {
    stop();
    bump(dir);
    // After a short pause it repeats, faster than a key would.
    timer = setTimeout(() => (timer = setInterval(() => bump(dir), 70)), 400);
  }

  function stop() {
    if (timer === undefined) return;
    clearTimeout(timer);
    clearInterval(timer);
    timer = undefined;
    el?.dispatchEvent(new Event("change", { bubbles: true }));
  }

  $effect(() => stop);
</script>

<span class="num" style:width>
  <input bind:this={el} {id} class="field" type="number" {min} {max} {step} {value} {placeholder} aria-label={ariaLabel} {oninput} {onchange} {onblur} />
  <span class="num-steps">
    {#each [{ dir: 1 as const, label: "Increase", turn: -90 }, { dir: -1 as const, label: "Decrease", turn: 90 }] as b (b.dir)}
      <button type="button" tabindex="-1" aria-label={b.label} onmousedown={(e) => e.preventDefault()}
        onpointerdown={() => press(b.dir)} onpointerup={stop} onpointerleave={stop} onpointercancel={stop}>
        <Icon name="chevron" size={10} style="transform: rotate({b.turn}deg)" />
      </button>
    {/each}
  </span>
</span>
