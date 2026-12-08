<!-- Phone calls: turn them on, choose where routee listens, pair phones with a QR code, and set
     when routee rings you. Spec: docs/phone.md. -->
<script lang="ts">
  import { ask } from "@tauri-apps/plugin-dialog";
  import { onDestroy, onMount } from "svelte";
  import { api, type PhoneConfig, type PhoneIface, type PhoneModel, type PhonePairing } from "../api";
  import Button from "../components/Button.svelte";
  import Card from "../components/Card.svelte";
  import Dot from "../components/Dot.svelte";
  import Group from "../components/Group.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import Row from "../components/Row.svelte";
  import Switch from "../components/Switch.svelte";
  import SwitchRow from "../components/SwitchRow.svelte";
  import { ago } from "../format";
  import { toast } from "../toasts.svelte";
  import { phone } from "../phone-events.svelte";
  import { store } from "../state.svelte";
  import type { DotState } from "../ui";

  const KIND_LABEL: Record<PhoneIface["kind"], string> = {
    tailscale: "Tailscale",
    zerotier: "ZeroTier",
    wireguard: "WireGuard",
    lan: "LAN",
    loopback: "This PC only",
  };

  const cfg = $derived(store.config?.phone);
  const st = $derived(phone.status);
  const sp = $derived(st?.speech);
  const call = $derived(st?.call && (st.call.lines.length || st.call.active) ? st.call : null);

  // ---------- on screen ----------
  let root = $state<HTMLElement>();
  const shown = () => !!root?.isConnected;
  let poll = 0;
  onMount(() => {
    phone.shown = shown;
    phone.refresh(true);
    // Idle time and device state change on their own.
    poll = window.setInterval(() => {
      if (root && !root.isConnected) window.clearInterval(poll);
      else phone.refresh();
    }, 5000);
  });
  onDestroy(() => {
    window.clearInterval(poll);
    if (phone.shown === shown) phone.shown = null;
  });

  // ---------- fields ----------
  type Input = Event & { currentTarget: HTMLInputElement | HTMLSelectElement };
  type NumberKey = "port" | "away_idle_mins" | "unanswered_mins" | "retry_mins";
  type TextKey = "quiet_start" | "quiet_end" | "stt_model" | "tts" | "assistant";

  /** Saves a field, then shows what was saved: clamped, or as it was if the save failed. */
  async function field(el: HTMLInputElement | HTMLSelectElement, key: keyof PhoneConfig, change: (p: PhoneConfig) => void) {
    await phone.save(change);
    el.value = String(store.config.phone[key]);
  }

  function number(e: Input, key: NumberKey, min: number, max: number) {
    const el = e.currentTarget;
    const v = Math.round(Number(el.value));
    if (Number.isFinite(v)) field(el, key, (p) => (p[key] = Math.min(max, Math.max(min, v))));
  }

  function text(e: Input, key: TextKey) {
    const el = e.currentTarget;
    const v = el.value;
    field(el, key, (p) => (p[key] = v));
  }

  const toggleAddr = (addr: string) =>
    phone.save((p) => {
      p.bind_addrs = p.bind_addrs.includes(addr) ? p.bind_addrs.filter((a) => a !== addr) : [...p.bind_addrs, addr];
    });

  // Addresses: this machine's private addresses, plus saved ones it no longer has.
  const addresses = $derived.by(() => {
    const known = new Set(phone.ifaces.map((i) => i.addr));
    return [
      ...phone.ifaces.map((i) => ({ addr: i.addr, detail: `${KIND_LABEL[i.kind]} · ${i.name}` })),
      ...(cfg?.bind_addrs ?? []).filter((a) => !known.has(a)).map((addr) => ({ addr, detail: "Not on this PC right now" })),
    ];
  });

  // ---------- relay ----------
  const host = $derived(cfg?.relay_url.replace(/^wss?:\/\//, "") ?? "");

  async function join() {
    if (phone.joining) return;
    if (!phone.relayUrl.trim() || !phone.relayInvite.trim()) {
      toast("Enter the relay's address and an invite", "err");
      return;
    }
    phone.joining = true;
    try {
      await api.phone.relayJoin(phone.relayUrl, phone.relayInvite);
      store.config = await api.getConfig();
      store.notify();
      phone.relayInvite = "";
      toast("Joined the relay", "ok");
    } catch (e) {
      toast(String(e), "err");
    }
    phone.joining = false;
    await phone.refresh();
  }

  async function leave() {
    const ok = await ask(`Stop using ${host}? Phones paired through it can't reach routee until you pair them again. The relay's owner can also remove routee there.`, { title: "Leave relay", kind: "warning" });
    if (!ok) return;
    try {
      await api.phone.relayLeave();
      store.config = await api.getConfig();
      store.notify();
      phone.relayUrl = "";
    } catch (e) {
      toast(String(e), "err");
    }
    phone.refresh();
  }

  // ---------- speech ----------
  const mb = (bytes: number) => `${Math.max(0.1, bytes / 1e6).toFixed(bytes < 1e7 ? 1 : 0)} MB`;
  function sized(id: string, label: string) {
    const m = sp?.models.find((m) => m.id === id);
    return m ? `${label} · ${mb(m.bytes)}${m.installed ? " · downloaded" : ""}` : label;
  }
  const needed = $derived(sp?.models.filter((m) => m.needed) ?? []);
  const missing = $derived(needed.filter((m) => !m.installed));
  const spare = $derived(sp?.models.filter((m) => m.installed && !m.needed) ?? []);

  async function download() {
    try {
      await api.phone.downloadModels();
    } catch (e) {
      toast(String(e), "err");
    }
    phone.refresh();
  }

  async function remove(m: PhoneModel) {
    try {
      await api.phone.removeModel(m.id);
      toast(`${m.label} deleted`, "ok");
    } catch (e) {
      toast(String(e), "err");
    }
    phone.refresh();
  }

  // ---------- assistant ----------
  const options = $derived.by((): [string, string][] => {
    const a = st?.assistant;
    if (!a || !cfg) return [];
    const known = cfg.assistant === "auto" || cfg.assistant === "off" || a.options.some(([id]) => id === cfg.assistant);
    return [
      ["auto", `Auto · ${a.auto ?? "nothing available"}`],
      ["off", "Off · fixed phrases only"],
      ...a.options,
      ...(known ? [] : [[cfg.assistant, `${cfg.assistant} · not in the catalog`] as [string, string]]),
    ];
  });

  // ---------- devices ----------
  async function revoke(id: string, name: string) {
    // The plugin's dialog, awaited: window.confirm doesn't block in this webview.
    const ok = await ask(`Forget ${name}? It disconnects now and has to pair again.`, { title: "Revoke phone", kind: "warning" });
    if (!ok) return;
    try {
      await api.phone.revoke(id);
      toast(`${name} forgotten`, "ok");
    } catch (e) {
      toast(String(e), "err");
    }
    phone.refresh();
  }

  // ---------- pairing ----------
  const remaining = (expires: number) => {
    const left = Math.max(0, Math.round(expires - Date.now() / 1000));
    return `${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}`;
  };
  let timeLeft = $state("");

  // The countdown stops with the page, or when the page is no longer on screen.
  $effect(() => {
    const p = phone.pairing;
    if (!p) return;
    timeLeft = remaining(p.expires);
    const timer = window.setInterval(() => {
      if (!shown()) window.clearInterval(timer);
      else if (p.expires * 1000 <= Date.now()) phone.pairing = null;
      else timeLeft = remaining(p.expires);
    }, 1000);
    return () => window.clearInterval(timer);
  });

  async function pair() {
    try {
      phone.pairing = await api.phone.pair();
    } catch (e) {
      toast(String(e), "err");
    }
  }

  async function cancelPair() {
    await api.phone.cancelPair().catch(() => {});
    phone.pairing = null;
    phone.refresh();
  }

  /** Draws the QR code black on white (whatever the theme) with the standard four-module margin. */
  const SCALE = 6;
  const MARGIN = 4;
  const qr = (p: PhonePairing) => (c: HTMLCanvasElement) => {
    const g = c.getContext("2d")!;
    g.fillStyle = "#fff";
    g.fillRect(0, 0, c.width, c.height);
    g.fillStyle = "#000";
    p.qr.forEach((dark, i) => {
      if (dark) g.fillRect((MARGIN + (i % p.width)) * SCALE, (MARGIN + Math.floor(i / p.width)) * SCALE, SCALE, SCALE);
    });
  };

  // ---------- transcript ----------
  let lines = $state<HTMLElement>();

  // A new line follows the bottom, unless it was scrolled away from.
  $effect(() => {
    const el = lines;
    call?.lines.length;
    if (el) requestAnimationFrame(() => (el.scrollTop = phone.stick ? el.scrollHeight : phone.scrollTop));
  });

  function scrolled(e: Event & { currentTarget: HTMLElement }) {
    const el = e.currentTarget;
    phone.stick = el.scrollTop + el.clientHeight >= el.scrollHeight - 20;
    phone.scrollTop = el.scrollTop;
  }
</script>

<!-- One status line: a dot and a sentence, with optional dim detail. -->
{#snippet status(state: DotState, line: string, detail?: string | null)}
  <div class="status-line {state}"><Dot {state} /><span>{line}{#if detail}<span class="dim">{` · ${detail}`}</span>{/if}</span></div>
{/snippet}

{#snippet numberField(id: string, label: string, key: NumberKey, min: number, max: number)}
  <label for={id}>{label}</label>
  <input {id} class="field" type="number" {min} {max} value={String(cfg[key])} style:width="96px" onchange={(e) => number(e, key, min, max)} />
{/snippet}

{#snippet timeField(id: string, label: string, key: "quiet_start" | "quiet_end")}
  <label for={id}>{label}</label>
  <input {id} class="field" type="time" value={cfg[key]} style:width="128px" onchange={(e) => text(e, key)} />
{/snippet}

{#snippet selectField(id: string, label: string, key: TextKey, choices: [string, string][])}
  <label for={id}>{label}</label>
  <select {id} class="field" value={cfg[key]} onchange={(e) => text(e, key)}>
    {#each choices as [value, name]}<option {value}>{name}</option>{/each}
  </select>
{/snippet}

{#snippet modelRow(m: PhoneModel, removable: boolean)}
  {#snippet lead()}<Dot state={m.installed ? "ok" : "idle"} />{/snippet}
  {#snippet trailing()}<Button kind="plain" onclick={() => remove(m)}>Delete</Button>{/snippet}
  <Row {lead} label={m.label} title={m.label} detail={m.done !== null ? `${mb(m.done)} of ${mb(m.bytes)}` : `${mb(m.bytes)}${m.installed ? "" : " · not downloaded"}`} trailing={removable ? trailing : undefined} />
{/snippet}

{#snippet relayForm(again: boolean)}
  <div class="form">
    <label for="phone-relay-url">Address</label>
    <input id="phone-relay-url" class="field" placeholder="relay.example.com" spellcheck="false" autocomplete="off" style:width="100%" bind:value={phone.relayUrl} onkeydown={(e) => e.key === "Enter" && join()} />
    <label for="phone-relay-invite">Invite</label>
    <input id="phone-relay-invite" class="field" placeholder="From the relay's admin page" spellcheck="false" autocomplete="off" style:width="100%" bind:value={phone.relayInvite} onkeydown={(e) => e.key === "Enter" && join()} />
  </div>
  <div class="btn-row">
    <Button kind="primary" disabled={phone.joining} onclick={join}>{phone.joining ? "Joining…" : again ? "Join again" : "Join relay"}</Button>
  </div>
{/snippet}

{#if cfg && st && sp}
  <div class="page-inner" bind:this={root}>
    <PageHeader title="Phone" />
    <div class="cols">
      <div class="stack-lg">
        <Card title="Phone calls">
          {#key phone.failed}
            <SwitchRow label="Phone calls" on={cfg.enabled} onchange={() => phone.save((p) => (p.enabled = !p.enabled))} hint="Your phone reaches routee over your home network, a private network such as Tailscale, or a relay you trust. routee opens nothing to the internet." />
          {/key}
          <h4 class="label sub">Listen on</h4>
          {#if addresses.length}
            <Group>
              {#each addresses as a, i (`${i} ${a.addr}`)}
                {#snippet trailing()}
                  {#key phone.failed}<Switch on={cfg.bind_addrs.includes(a.addr)} onchange={() => toggleAddr(a.addr)} label="Listen on {a.addr}" />{/key}
                {/snippet}
                <Row label={a.addr} detail={a.detail} title="{a.addr} · {a.detail}" {trailing} />
              {/each}
            </Group>
          {:else}
            <div class="notice">No private addresses found. Install Tailscale on this PC and your phone, or join your home network.</div>
          {/if}
          <div class="form">{@render numberField("phone-port", "Port", "port", 1024, 65535)}</div>
          {#if st.listening.length}
            {@render status("ok", `Listening on ${st.listening.join(", ")}`)}
          {:else}
            {@render status("idle", !cfg.enabled ? "Off: nothing is listening" : cfg.relay_url ? "Not listening: phones use the relay" : "Not listening")}
          {/if}
          {#each st.errors as e}<div class="notice err">{e}</div>{/each}
        </Card>

        <Card title="Relay">
          {#if !cfg.relay_url}
            <div class="dim">For a phone on mobile data or another network, or a PC in a VM: routee and the phone both connect out to a relay you or a friend host. Calls stay encrypted end to end; the relay only passes them on.</div>
            {@render relayForm(false)}
          {:else}
            {@const r = st.relay}
            {#if !st.enabled}
              {@render status("idle", host, "off while phone calls are off")}
            {:else if !r || r.state === "connecting"}
              {@render status("run", `Connecting to ${host}…`)}
            {:else if r.state === "connected"}
              {@render status("ok", `Connected to ${host}`, r.name ? `as “${r.name}”` : null)}
            {:else if r.state === "offline"}
              {@render status("wait", `Can't reach ${host}, retrying`, r.detail)}
            {:else}
              {@render status("err", `${host} refused routee`, r.detail)}
            {/if}
            <div class="dim">Phones pair and connect through the relay, on any network.</div>
            {#if r?.state === "refused"}{@render relayForm(true)}{/if}
            <div class="btn-row"><Button kind="danger" onclick={leave}>Leave relay</Button></div>
          {/if}
        </Card>

        <Card title="When routee rings you">
          <div class="dim">For an approval, a finished or failed turn, or a question, and only while you're away from the PC.</div>
          <div class="form">
            {@render numberField("phone-away", "Away after idle (min)", "away_idle_mins", 1, 240)}
            {@render numberField("phone-wait", "Ring after waiting (min)", "unanswered_mins", 0, 240)}
            {@render numberField("phone-retry", "Retry a missed call after (min)", "retry_mins", 1, 240)}
            {@render timeField("phone-quiet-start", "Quiet hours from", "quiet_start")}
            {@render timeField("phone-quiet-end", "Quiet hours until", "quiet_end")}
          </div>
          <div class="dim t-small">{st.idle_secs === null ? "Idle time can't be read here, so only the unanswered timer decides." : `You're ${st.idle_secs < cfg.away_idle_mins * 60 ? "here" : "away"} (idle ${Math.floor(st.idle_secs / 60)}m).`}{#if st.waiting}<span>{" "}<span class="display">{st.waiting}</span> waiting.</span>{/if}</div>
        </Card>

        <Card title="Speech">
          <div class="dim">Speech runs on this PC, so your voice never leaves it. A speech model hears you; routee answers in the voice you pick, or the phone reads replies with its own voice.</div>
          <div class="form">
            {@render selectField("phone-stt", "Speech to text", "stt_model", [
              ["auto", `Auto · ${sp.auto_stt} on this PC`],
              ["parakeet", sized("parakeet-tdt-0.6b-ultra-int8", "Parakeet Ultra · 25 languages")],
              ["base.en", sized("whisper-base.en", "Whisper base.en · smallest")],
              ["small.en", sized("whisper-small.en", "Whisper small.en")],
            ])}
            {@render selectField("phone-tts", "routee's voice", "tts", [
              ["piper", sized("piper-lessac-medium-int8", "Piper · light")],
              ["kokoro", sized("kokoro-int8-en", "Kokoro · more natural")],
              ["phone", "The phone's own voice"],
            ])}
          </div>
          <!-- A load failure comes first: it explains the state even while other models are missing. -->
          {#if sp.state === "failed"}{@render status("err", "Couldn't load speech", sp.problem)}{/if}
          {#if sp.download_error}{@render status("err", "Download failed", sp.download_error)}{/if}
          {#if missing.length}
            {@render status("wait", "Not set up: download the models below to talk to routee on a call")}
          {:else if sp.state === "ready"}
            {@render status("ok", "Ready")}
          {:else if sp.state === "loading"}
            {@render status("run", "Loading…")}
          {:else if sp.state !== "failed"}
            {@render status("idle", "Downloaded; loads when a call starts")}
          {/if}
          {#if needed.length}<Group>{#each needed as m (m.id)}{@render modelRow(m, false)}{/each}</Group>{/if}
          {#if missing.length && !sp.downloading}
            <div class="btn-row">
              <Button kind="primary" onclick={download}>Download {mb(missing.reduce((n, m) => n + m.bytes, 0))}</Button>
              <span class="dim t-small">From the sherpa-onnx project on GitHub and Hugging Face.</span>
            </div>
          {/if}
          {#if sp.downloading}{@render status("run", "Downloading…", "each file is checked against its pinned checksum before use")}{/if}
          {#if spare.length}
            <h4 class="label sub">Downloaded, not in use</h4>
            <Group>{#each spare as m (m.id)}{@render modelRow(m, true)}{/each}</Group>
          {/if}
        </Card>

        <!-- The model that understands what you say on a call and talks back (docs/phone.md). -->
        <Card title="Voice assistant">
          <div class="dim">A model understands what you say, picks chats by meaning, answers questions and speaks replies in plain words. Your words, chat titles and replies without their code go to it. Approvals never do: routee asks those itself, and only a plain yes or no counts.</div>
          <div class="form">{@render selectField("phone-assistant", "Model", "assistant", options)}</div>
          {#if cfg.assistant === "off"}
            {@render status("idle", "Off: routee understands only fixed phrases such as “continue” and “stop”")}
          {:else if st.assistant.active}
            {@render status("ok", st.assistant.active)}
          {:else}
            {@render status("wait", "No model available: calls use fixed phrases until one is set up")}
          {/if}
          <div class="dim t-small">Reply summaries always come from the provider that ran the turn.</div>
        </Card>
      </div>

      <div class="stack-lg">
        {#if call}
          <Card title={call.active ? "Live call" : "Last call"}>
            <div class="call-head">
              {@render status(call.active ? "ok" : "idle", call.active ? "On call" : "Ended")}
              <span class="spacer"></span>
              <span class="dim t-small"><span class="display">{call.lines.length}</span>{call.lines.length === 1 ? " line" : " lines"}</span>
            </div>
            {#if call.lines.length}
              <div class="call-lines" bind:this={lines} onscroll={scrolled}>
                {#each call.lines as line}
                  {@const who = line.speaker === "you" ? "you" : "routee"}
                  <div class="call-line {who}"><span class="call-who">{who === "you" ? "You" : "routee"}</span><span class="call-text" dir="auto">{line.text}</span></div>
                {/each}
              </div>
            {:else}
              <div class="dim">{call.active ? "Listening…" : "No transcript."}</div>
            {/if}
          </Card>
        {/if}

        <Card title="Pair a phone">
          {#if !st.enabled}
            <div class="dim">Turn on phone calls first.</div>
          {:else if !st.listening.length && !cfg.relay_url}
            <div class="dim">Pick an address to listen on, or join a relay, first.</div>
          {:else if !phone.pairing}
            <div class="dim">Open the routee app on your phone and scan the code. It works once, for five minutes.</div>
            <div class="btn-row"><Button kind="primary" onclick={pair}>Show pairing code</Button></div>
          {:else}
            {@const p = phone.pairing}
            {@const size = (p.width + MARGIN * 2) * SCALE}
            <div class="pair">
              <!-- A drawn code is a picture to a screen reader. -->
              <!-- svelte-ignore a11y_no_interactive_element_to_noninteractive_role -->
              <canvas class="pair-qr" width={size} height={size} role="img" aria-label="Pairing QR code" {@attach qr(p)}></canvas>
              <div class="pair-where" title={p.relay ?? p.addrs.join(", ")}>{p.relay ? `Through the relay ${p.relay.replace(/^wss?:\/\//, "")}` : `${p.addrs.join(", ")} · port ${p.port}`}</div>
              <!-- Grouped in fours, as the phone shows it on its "check routee's key" step. -->
              <div class="pair-key"><span class="dim">routee's key</span><span class="display">{p.fingerprint.slice(0, 16).match(/.{1,4}/g)!.join(" ")} …</span></div>
            </div>
            <div class="btn-row">
              <span class="dim">Expires in <span class="display pair-timer">{timeLeft}</span></span>
              <span class="spacer"></span>
              <Button kind="plain" onclick={cancelPair}>Cancel</Button>
            </div>
          {/if}
        </Card>

        <Card title="Paired phones · {st.devices.length}">
          {#if st.devices.length === 0}
            <div class="dim">None yet.</div>
          {:else}
            <Group>
              {#each st.devices as d (d.id)}
                {#snippet lead()}<Dot state={d.connected ? "ok" : "idle"} />{/snippet}
                {#snippet trailing()}<Button kind="danger" onclick={() => revoke(d.id, d.name)}>Revoke</Button>{/snippet}
                <Row {lead} label={d.name} title={d.name} detail={d.connected ? `Connected · ${d.unlocked ? "unlocked" : "locked"}` : d.last_seen ? `Last seen ${ago(d.last_seen)}` : "Never connected"} {trailing} />
              {/each}
            </Group>
          {/if}
        </Card>
      </div>
    </div>
  </div>
{/if}
