<script lang="ts">
  import type { Snippet } from "svelte";
  import type { IconName } from "../icons";
  import Icon from "./Icon.svelte";

  let { kind = "secondary", onclick, title, disabled = false, icon, type = "button", children }: {
    kind?: "primary" | "secondary" | "danger" | "plain";
    onclick?: (e: MouseEvent) => void;
    title?: string;
    disabled?: boolean;
    icon?: IconName;
    type?: "button" | "submit";
    children?: Snippet;
  } = $props();
  const onlyIcon = $derived(!!icon && !children);
</script>

<button class={["btn", kind !== "secondary" && kind, onlyIcon && "icon"]} {type} {title} aria-label={onlyIcon ? title : undefined} {disabled} {onclick}>
  {#if icon}<Icon name={icon} />{/if}{@render children?.()}
</button>
