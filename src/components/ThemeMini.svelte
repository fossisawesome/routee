<!-- The app in miniature, in the theme's own colours: nav rail, a user bubble, a reply, a meter
     and an accent pill. -->
<script lang="ts">
  import type { Theme } from "../api";

  let { theme: t }: { theme: Theme } = $props();
</script>

<span class="mini" aria-hidden="true" style:background={t.bg} style:border-color={t.border} style:font-family={t.font}>
  <span class="mini-nav" style:background={t.panel} style:border-color={t.border}>
    <i class="mini-dot" style:background={t.accent}></i><i class="mini-dot" style:background={t.dim}></i><i class="mini-dot" style:background={t.dim}></i>
  </span>
  <span class="mini-main">
    <span class="mini-bubble" style:background={t.surface} style:color={t.fg}>Aa</span>
    <span class="mini-reply"><i class="mini-line" style:width="80%" style:background={t.fg}></i><i class="mini-line" style:width="56%" style:background={t.dim}></i></span>
    <span class="mini-meter" style:background={t.border}><i style:background={t.ok}></i></span>
    <span class="mini-foot">
      <i class="mini-dot" style:background={t.warn}></i><i class="mini-dot" style:background={t.err}></i><span class="mini-pill" style:background={t.accent}></span>
    </span>
  </span>
</span>
