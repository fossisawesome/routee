<!-- routee's own tooltips, in place of the browser's. Mounted once (main.ts). It takes over any element's
     `title` while the pointer or keyboard focus is on it: the title is lifted off so the system's tip
     doesn't show, and put back when the pointer leaves, so the page's own markup never changes. -->
<script lang="ts">
  import { placeTip, tipDelay } from "../tooltip";

  let text = $state("");
  let shown = $state(false);
  let node = $state<HTMLElement>();
  let at = $state({ x: 0, y: 0 });

  let target: Element | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let lastHiddenAt = 0;

  /** Puts the title back and hides the tip. */
  function hide() {
    clearTimeout(timer);
    if (target) {
      const tip = target.getAttribute("data-routee-title");
      // If the page set a new title meanwhile, that one wins.
      if (tip !== null && !target.hasAttribute("title")) target.setAttribute("title", tip);
      target.removeAttribute("data-routee-title");
      target = null;
    }
    if (shown) lastHiddenAt = Date.now();
    shown = false;
  }

  function enter(el: Element | null, instant: boolean) {
    const next = el?.closest("[title]") ?? null;
    if (next === target) return;
    hide();
    const tip = next?.getAttribute("title")?.trim();
    if (!next || !tip) return;
    target = next;
    next.setAttribute("data-routee-title", tip);
    next.removeAttribute("title");
    text = tip;
    timer = setTimeout(show, instant ? 0 : tipDelay(Date.now(), lastHiddenAt));
  }

  async function show() {
    if (!target?.isConnected) return hide();
    shown = true;
    // Measured once it is in the page, then put where it fits.
    await Promise.resolve();
    if (!node || !target) return;
    const r = target.getBoundingClientRect();
    at = placeTip({ left: r.left, top: r.top, width: r.width, height: r.height }, { width: node.offsetWidth, height: node.offsetHeight }, { width: innerWidth, height: innerHeight });
  }

  $effect(() => {
    // Not for touch: there is no hover, and a long press must stay a long press.
    const over = (e: PointerEvent) => e.pointerType === "mouse" && enter(e.target as Element, false);
    const focus = (e: FocusEvent) => (e.target as Element).matches?.(":focus-visible") && enter(e.target as Element, true);
    const away = () => hide();
    const leave = (e: MouseEvent) => !e.relatedTarget && hide();
    document.addEventListener("pointerover", over, true);
    document.addEventListener("focusin", focus, true);
    document.addEventListener("focusout", away, true);
    document.addEventListener("pointerdown", away, true);
    document.addEventListener("keydown", away, true);
    document.addEventListener("scroll", away, true);
    document.addEventListener("mouseleave", leave);
    window.addEventListener("blur", away);
    return () => {
      document.removeEventListener("pointerover", over, true);
      document.removeEventListener("focusin", focus, true);
      document.removeEventListener("focusout", away, true);
      document.removeEventListener("pointerdown", away, true);
      document.removeEventListener("keydown", away, true);
      document.removeEventListener("scroll", away, true);
      document.removeEventListener("mouseleave", leave);
      window.removeEventListener("blur", away);
      hide();
    };
  });
</script>

{#if shown}
  <div bind:this={node} class="tip" role="tooltip" dir="auto" style:left="{at.x}px" style:top="{at.y}px">{text}</div>
{/if}
