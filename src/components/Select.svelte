<!-- routee's own dropdown, in place of the browser's <select>. The list is drawn here, so it looks the same
     on every OS and theme. Arrow keys, Home/End, Enter, Escape and typing a letter work as they do on a
     native select; the list keeps focus on the button, so the button stays the thing that is focused. -->
<script lang="ts">
  import { anchorList, step, typeahead, type Choice } from "../select";
  import Icon from "./Icon.svelte";

  export interface SelectOption extends Choice { group?: string }

  let { value, options, onchange, id, ariaLabel, title, width, disabled = false, quiet = false, placeholder = "" }: {
    value: string;
    options: SelectOption[];
    onchange: (v: string) => void;
    id?: string;
    ariaLabel?: string;
    title?: string;
    width?: string;
    disabled?: boolean;
    /** The compact look used in the prompt box's row. */
    quiet?: boolean;
    placeholder?: string;
  } = $props();

  let uid = `sel-${Math.random().toString(36).slice(2, 8)}`;
  let open = $state(false);
  let active = $state(-1);
  let trigger = $state<HTMLButtonElement>();
  let list = $state<HTMLElement>();
  let typed = "";
  let typedAt = 0;

  const selected = $derived(options.find((o) => o.value === value));
  const optId = (i: number) => `${uid}-${i}`;

  function show() {
    if (disabled || !options.length) return;
    const cur = options.findIndex((o) => o.value === value);
    active = cur >= 0 && !options[cur].disabled ? cur : step(options, -1, 1);
    open = true;
  }

  function close(refocus = true) {
    open = false;
    if (refocus) trigger?.focus();
  }

  function pick(i: number) {
    const o = options[i];
    if (!o || o.disabled) return;
    close();
    if (o.value !== value) onchange(o.value);
  }

  function move(i: number) {
    active = i;
    list?.querySelector<HTMLElement>(`[data-i="${i}"]`)?.scrollIntoView({ block: "nearest" });
  }

  // While the list is up, the keys belong to it: Enter must not send the prompt, nor Y approve.
  function keydown(e: KeyboardEvent) {
    if (!open || (e.altKey && e.key === "F4")) return;
    if (e.key === "Tab") return close(false);
    e.preventDefault();
    e.stopImmediatePropagation();
    if (e.key === "ArrowDown") move(step(options, active, 1));
    else if (e.key === "ArrowUp") move(step(options, active, -1));
    else if (e.key === "Home") move(step(options, -1, 1));
    else if (e.key === "End") move(step(options, -1, -1));
    else if (e.key === "Enter" || e.key === " ") pick(active);
    else if (e.key === "Escape") close();
    else if (e.key.length === 1) {
      // Letters typed in quick succession spell a word: "ga" jumps to Gamma.
      const now = Date.now();
      typed = now - typedAt > 600 ? e.key : typed + e.key;
      typedAt = now;
      const i = typeahead(options, typed, active);
      if (i >= 0) move(i);
    }
  }

  function triggerKey(e: KeyboardEvent) {
    if (open) return; // the window listener takes over
    if (["ArrowDown", "ArrowUp", "Enter", " "].includes(e.key)) {
      e.preventDefault();
      show();
    }
  }

  /** Any click, wheel or resize outside the list closes it; the list itself may scroll. */
  const outside = (e: Event) => {
    if (open && !list?.contains(e.target as Node) && !trigger?.contains(e.target as Node)) close(false);
  };
  // The list follows its button as the page scrolls; scrolling inside the list itself is left alone.
  const scrolled = (e: Event) => {
    if (open && trigger && list && !list.contains(e.target as Node)) anchorList(trigger, list);
  };
  const gone = () => close(false);

  $effect(() => {
    if (!open) return;
    window.addEventListener("keydown", keydown, true);
    window.addEventListener("mousedown", outside, true);
    window.addEventListener("scroll", scrolled, true);
    window.addEventListener("resize", gone);
    window.addEventListener("blur", gone);
    return () => {
      window.removeEventListener("keydown", keydown, true);
      window.removeEventListener("mousedown", outside, true);
      window.removeEventListener("scroll", scrolled, true);
      window.removeEventListener("resize", gone);
      window.removeEventListener("blur", gone);
    };
  });

  // Placed once the list has its height, so a list near the bottom opens upwards.
  $effect(() => {
    if (open && trigger && list) anchorList(trigger, list);
  });
</script>

<button bind:this={trigger} {id} type="button" role="combobox" class={["field", "sel", quiet && "quiet", open && "open"]}
  style:width={width} {disabled} {title} aria-label={ariaLabel} aria-haspopup="listbox" aria-expanded={open}
  aria-controls={open ? `${uid}-list` : undefined} aria-activedescendant={open && active >= 0 ? optId(active) : undefined}
  onclick={() => (open ? close() : show())} onkeydown={triggerKey}>
  <span class="sel-value ellipsis">{selected?.label ?? placeholder}</span>
  <span class="sel-caret"><Icon name="chevron" size={14} /></span>
</button>

{#if open}
  <div bind:this={list} id="{uid}-list" class="popover sel-list" role="listbox" tabindex="-1" aria-label={ariaLabel}
    onmousedown={(e) => e.preventDefault()}>
    {#each options as o, i (i)}
      {#if o.group && o.group !== options[i - 1]?.group}<div class="sel-group" role="presentation">{o.group}</div>{/if}
      <button type="button" tabindex="-1" id={optId(i)} data-i={i} class={["sel-opt", i === active && "on"]} role="option" aria-selected={o.value === value}
        aria-disabled={o.disabled || undefined}
        onpointerenter={() => { if (!o.disabled) active = i; }} onclick={() => pick(i)}>{o.label}</button>
    {/each}
  </div>
{/if}
