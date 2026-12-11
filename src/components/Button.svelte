<script lang="ts">
  import type { Snippet } from "svelte";
  import type { IconName } from "../icons";
  import Icon from "./Icon.svelte";

  let { kind = "secondary", size = "md", onclick, title, disabled = false, loading = false, icon, type = "button", class: extra, children }: {
    class?: string;
    size?: "sm" | "md";
    kind?: "primary" | "secondary" | "danger" | "plain";
    onclick?: (e: MouseEvent) => void;
    title?: string;
    disabled?: boolean;
    /** Shows a spinner and ignores clicks; the label stays so the width does not jump. */
    loading?: boolean;
    icon?: IconName;
    type?: "button" | "submit";
    children?: Snippet;
  } = $props();
  const onlyIcon = $derived(!!icon && !children);
</script>

<button class={["btn", kind !== "secondary" && kind, size === "sm" && "sm", loading && "loading", onlyIcon && "icon", extra]} {type} {title} aria-label={onlyIcon ? title : undefined} disabled={disabled || loading} aria-busy={loading || undefined} {onclick}>
  {#if icon}<Icon name={icon} />{/if}{@render children?.()}
</button>
