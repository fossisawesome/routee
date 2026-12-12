<!-- A text box with routee's own suggestion list, in place of a <datalist>. Anything can still be typed;
     the list only offers the matching suggestions. -->
<script lang="ts">
  import { anchorList, filterChoices, step } from "../select";

  let { value = $bindable(""), suggestions, id, ariaLabel, placeholder }: {
    value?: string;
    suggestions: string[];
    id?: string;
    ariaLabel?: string;
    placeholder?: string;
  } = $props();

  let uid = `cb-${Math.random().toString(36).slice(2, 8)}`;
  let open = $state(false);
  let active = $state(-1);
  let input = $state<HTMLInputElement>();
  let list = $state<HTMLElement>();
  const matches = $derived(filterChoices(suggestions, value).slice(0, 200));
  const optId = (i: number) => `${uid}-${i}`;

  function take(i: number) {
    value = matches[i];
    open = false;
  }

  function keydown(e: KeyboardEvent) {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (!open) {
        open = true;
        active = -1;
        return;
      }
      active = step(matches.map((label) => ({ value: label, label })), active, e.key === "ArrowDown" ? 1 : -1);
      list?.querySelector<HTMLElement>(`[data-i="${active}"]`)?.scrollIntoView({ block: "nearest" });
    } else if (e.key === "Enter" && open && active >= 0) {
      e.preventDefault();
      take(active);
    } else if (e.key === "Escape" && open) {
      e.preventDefault();
      e.stopPropagation();
      open = false;
    }
  }

  // Anything else typed reopens the list over the new text.
  function typedText() {
    open = true;
    active = -1;
  }

  $effect(() => {
    if (!open || !input || !list) return;
    anchorList(input, list);
    const outside = (e: Event) => {
      if (!list?.contains(e.target as Node) && e.target !== input) open = false;
    };
    const follow = () => anchorList(input!, list!);
    window.addEventListener("mousedown", outside, true);
    window.addEventListener("scroll", follow, true);
    return () => {
      window.removeEventListener("mousedown", outside, true);
      window.removeEventListener("scroll", follow, true);
    };
  });
</script>

<input bind:this={input} bind:value {id} class="field" role="combobox" autocomplete="off" aria-label={ariaLabel} {placeholder}
  aria-autocomplete="list" aria-expanded={open && matches.length > 0} aria-controls={`${uid}-list`}
  aria-activedescendant={open && active >= 0 ? optId(active) : undefined}
  oninput={typedText} onkeydown={keydown} onfocus={() => (open = true)} onblur={() => (open = false)} />

{#if open && matches.length}
  <div bind:this={list} id="{uid}-list" class="popover sel-list" role="listbox" tabindex="-1" aria-label={ariaLabel}
    onmousedown={(e) => e.preventDefault()}>
    {#each matches as m, i}
      <button type="button" tabindex="-1" id={optId(i)} data-i={i} class={["sel-opt", "mono", i === active && "on"]} role="option" aria-selected={m === value}
        onpointerenter={() => (active = i)} onclick={() => take(i)}>{m}</button>
    {/each}
  </div>
{/if}
