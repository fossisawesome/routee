// Phone calls: turn them on, choose where routee listens, pair phones with a QR code, and set
// when routee rings you. Spec: docs/phone.md.
import { ask } from "@tauri-apps/plugin-dialog";
import { api, type PhoneConfig, type PhoneIface, type PhoneModel, type PhonePairing, type PhoneStatus } from "../api";
import { ago, box, clear, h, span, toast } from "../dom";
import { store } from "../state";

const KIND_LABEL: Record<PhoneIface["kind"], string> = {
  tailscale: "Tailscale",
  zerotier: "ZeroTier",
  wireguard: "WireGuard",
  lan: "LAN",
  loopback: "this PC only",
};

export class PhoneView {
  el = h("div", { class: "view" });
  private status: PhoneStatus | null = null;
  private ifaces: PhoneIface[] = [];
  private pairing: PhonePairing | null = null;
  private timer: number | null = null;
  private visible = false;
  /** A re-render held back while a field has focus (it would close a dropdown or wipe typing). */
  private held = false;
  /** The relay form, kept across re-renders. */
  private relayUrl = "";
  private relayInvite = "";
  private joining = false;
  private callLinesEl: HTMLElement | null = null;
  private callSeen = 0;
  private transcriptStick = true;
  private transcriptScrollTop = 0;

  constructor() {
    this.el.addEventListener("focusout", () => {
      // Wait for focus to land: moving between this view's fields keeps holding.
      window.setTimeout(() => {
        if (this.held && !this.editing()) {
          this.held = false;
          this.render();
        }
      }, 0);
    });
  }

  private editing() {
    const a = document.activeElement;
    return !!a && this.el.contains(a) && (a.tagName === "INPUT" || a.tagName === "SELECT");
  }

  async show() {
    this.visible = true;
    await this.refresh(true);
    if (this.timer === null) {
      // Idle time and the pairing countdown change on their own.
      this.timer = window.setInterval(() => {
        if (!document.body.contains(this.el)) {
          this.visible = false;
          window.clearInterval(this.timer!);
          this.timer = null;
          return;
        }
        this.refresh(false);
      }, 5000);
    }
  }

  /** Called on the backend's "phone" event. */
  onEvent() {
    if (this.visible && document.body.contains(this.el)) this.refresh(false);
  }

  /** A transcript line arrived live. */
  onLine(e: { call_id: string; speaker: string; text: string; n: number }) {
    if (!this.visible || !document.body.contains(this.el)) return;
    if (!this.status?.call || this.status.call.id !== e.call_id) {
      // Missed the start; refresh to get the full call.
      this.refresh(false);
      return;
    }
    if (e.n <= this.callSeen) return;
    this.callSeen = e.n;
    if (!this.status.call.lines.some((l) => l.n === e.n)) {
      this.status.call.lines.push({ speaker: e.speaker, text: e.text, n: e.n });
    }
    this.appendLine(e.speaker, e.text);
  }

  private appendLine(speaker: string, text: string) {
    if (!this.callLinesEl) return;
    const who = speaker === "you" ? "you" : "routee";
    this.callLinesEl.appendChild(this.lineRow(who, text));
    if (this.transcriptStick) this.callLinesEl.scrollTop = this.callLinesEl.scrollHeight;
  }

  private lineRow(who: string, text: string) {
    const mine = who === "you";
    return h("div", { style: { display: "flex", alignItems: "flex-start", gap: "8px", padding: "2px 0" } },
      span(mine ? "acc" : "ok", mine ? "you" : "routee"),
      h("span", { style: { whiteSpace: "pre-wrap", flex: "1 1 auto", minWidth: "0" } }, text));
  }

  private async refresh(withIfaces: boolean) {
    try {
      const [status, ifaces] = await Promise.all([api.phone.status(), withIfaces ? api.phone.interfaces() : Promise.resolve(this.ifaces)]);
      this.status = status;
      this.ifaces = ifaces;
      if (this.pairing && (!status.pairing_open || this.pairing.expires * 1000 < Date.now())) this.pairing = null;
    } catch (e) {
      toast(`phone: ${e}`, "err");
    }
    if (this.editing()) this.held = true;
    else this.render();
  }

  private get cfg(): PhoneConfig {
    return store.config.phone;
  }

  private async save(change: (p: PhoneConfig) => void) {
    const next: PhoneConfig = structuredClone(this.cfg);
    change(next);
    try {
      await api.phone.save(next);
      store.config.phone = next;
      store.notify();
    } catch (e) {
      toast(String(e), "err");
    }
    await this.refresh(false);
  }

  private check(label: string, on: boolean, flip: () => void, hint?: string) {
    return h("button", { class: "check", role: "switch", "aria-checked": on ? "true" : "false", onclick: flip },
      span("mark", on ? "[x]" : "[ ]"), " ", label, hint ? span("dim", ` · ${hint}`) : null);
  }

  private num(id: string, label: string, value: number, min: number, max: number, set: (p: PhoneConfig, v: number) => void) {
    return [
      h("label", { for: id }, label),
      h("input", {
        id, class: "field", type: "number", min, max, value: String(value), style: { width: "90px" },
        onchange: (e: Event) => {
          const v = Math.round(Number((e.target as HTMLInputElement).value));
          if (Number.isFinite(v)) this.save((p) => set(p, Math.min(max, Math.max(min, v))));
        },
      }),
    ];
  }

  private time(id: string, label: string, value: string, set: (p: PhoneConfig, v: string) => void) {
    return [
      h("label", { for: id }, label),
      h("input", {
        id, class: "field", type: "time", value, style: { width: "120px" },
        onchange: (e: Event) => this.save((p) => set(p, (e.target as HTMLInputElement).value)),
      }),
    ];
  }

  private callBox() {
    const call = this.status?.call;
    if (!call || (call.lines.length === 0 && !call.active)) return null;
    const title = call.active ? "live call" : "last call";
    const status = call.active ? span("ok", "● on call") : span("dim", "ended");
    const lines = h("div", {
      style: { maxHeight: "220px", overflowY: "auto", display: "flex", flexDirection: "column", gap: "2px", padding: "4px 0" },
    });
    this.callLinesEl = lines;
    this.callSeen = 0;
    for (const line of call.lines) {
      if (line.n > this.callSeen) this.callSeen = line.n;
      lines.appendChild(this.lineRow(line.speaker === "you" ? "you" : "routee", line.text));
    }
    const stick = this.transcriptStick;
    const top = this.transcriptScrollTop;
    requestAnimationFrame(() => {
      if (this.callLinesEl !== lines) return;
      lines.scrollTop = stick ? lines.scrollHeight : top;
    });
    return box(title, null,
      h("div", { class: "row", style: { marginBottom: "6px" } }, status, span("dim", ` · ${call.lines.length} line${call.lines.length === 1 ? "" : "s"}`)),
      call.lines.length ? lines : h("div", { class: "dim" }, call.active ? "Listening…" : "No transcript."));
  }

  render() {
    if (this.callLinesEl) {
      this.transcriptStick = this.callLinesEl.scrollTop + this.callLinesEl.clientHeight >= this.callLinesEl.scrollHeight - 20;
      this.transcriptScrollTop = this.callLinesEl.scrollTop;
    }
    clear(this.el);
    this.callLinesEl = null;
    const cfg = this.cfg;
    const st = this.status;
    if (!cfg || !st) return;

    // Addresses: this machine's private addresses, plus saved ones it no longer has.
    const known = new Set(this.ifaces.map((i) => i.addr));
    const missing = cfg.bind_addrs.filter((a) => !known.has(a));
    const addrRows = [
      ...this.ifaces.map((i) => this.check(`${i.addr}`, cfg.bind_addrs.includes(i.addr), () => this.toggleAddr(i.addr), `${KIND_LABEL[i.kind]} · ${i.name}`)),
      ...missing.map((a) => this.check(a, true, () => this.toggleAddr(a), "not on this PC right now")),
    ];

    const listening = st.listening.length
      ? h("div", { class: "ok" }, `● listening on ${st.listening.join(", ")}`)
      : h("div", { class: "dim" }, !cfg.enabled ? "○ off: nothing is listening" : cfg.relay_url ? "○ not listening: phones use the relay" : "○ not listening");

    const setup = box("phone calls", null,
      this.check("turn on phone calls", cfg.enabled, () => this.save((p) => (p.enabled = !p.enabled))),
      h("div", { class: "dim" },
        "Your phone talks to routee over your home network, a private network such as Tailscale, ",
        "or a relay you trust (below). routee itself opens nothing to the internet."),
      h("div", { class: "dim", style: { marginTop: "10px" } }, "listen on"),
      addrRows.length ? h("div", { style: { display: "flex", flexDirection: "column", alignItems: "flex-start", gap: "4px" } }, ...addrRows) : h("div", { class: "warn" }, "No private addresses found. Install Tailscale on this PC and your phone, or join your home network."),
      h("div", { class: "kv", style: { marginTop: "8px" } }, ...this.num("phone-port", "port", cfg.port, 1024, 65535, (p, v) => (p.port = v))),
      h("div", { style: { marginTop: "8px" } }, listening),
      ...st.errors.map((e) => h("div", { class: "err" }, `✕ ${e}`)));

    const idle = st.idle_secs === null ? "can't read idle time here, so the unanswered timer alone decides"
      : st.idle_secs < cfg.away_idle_mins * 60 ? `you're here (idle ${Math.floor(st.idle_secs / 60)}m)` : `you're away (idle ${Math.floor(st.idle_secs / 60)}m)`;
    const ringing = box("when routee rings you", null,
      h("div", { class: "dim" }, "For an approval, a finished or failed turn, or clarify questions: only while you're away from the PC."),
      h("div", { class: "kv", style: { marginTop: "8px" } },
        ...this.num("phone-away", "away after idle (min)", cfg.away_idle_mins, 1, 240, (p, v) => (p.away_idle_mins = v)),
        ...this.num("phone-wait", "ring after waiting (min)", cfg.unanswered_mins, 0, 240, (p, v) => (p.unanswered_mins = v)),
        ...this.num("phone-retry", "retry a missed call after (min)", cfg.retry_mins, 1, 240, (p, v) => (p.retry_mins = v)),
        ...this.time("phone-quiet-start", "quiet hours from", cfg.quiet_start, (p, v) => (p.quiet_start = v)),
        ...this.time("phone-quiet-end", "quiet hours until", cfg.quiet_end, (p, v) => (p.quiet_end = v))),
      h("div", { class: "dim", style: { marginTop: "8px" } }, `now: ${idle}`, st.waiting ? ` · ${st.waiting} waiting` : ""));

    const relayBox = box("relay", null, ...this.relayContent(st));
    const pairBox = box("pair a phone", null, ...this.pairingContent(st));
    const speechBox = box("speech", null, ...this.speechContent(st));
    const assistantBox = box("voice assistant", null, ...this.assistantContent(st));

    const devices = box(`paired phones · ${st.devices.length}`, null,
      st.devices.length === 0 ? h("div", { class: "dim" }, "None yet.") : null,
      ...st.devices.map((d) => h("div", { class: "row" },
        span(d.connected ? "ok" : "dim", d.connected ? "●" : "○"),
        h("span", { style: { flex: "1 1 auto" } }, d.name,
          span("dim", d.connected ? ` · connected${d.unlocked ? " · unlocked" : " · locked"}` : d.last_seen ? ` · last seen ${ago(d.last_seen)} ago` : " · never connected")),
        h("button", {
          class: "btn danger",
          onclick: async () => {
            // The plugin's dialog, awaited: window.confirm doesn't block in this webview.
            const ok = await ask(`Forget ${d.name}? It disconnects now and has to pair again.`, { title: "Revoke phone", kind: "warning" });
            if (!ok) return;
            try {
              await api.phone.revoke(d.id);
              toast(`${d.name} forgotten`, "ok");
            } catch (e) {
              toast(String(e), "err");
            }
            this.refresh(false);
          },
        }, "revoke"))));

    const callBox = this.callBox();
    this.el.append(
      h("div", { class: "col", style: { flex: "1 1 360px", maxWidth: "520px" } }, setup, relayBox, ringing, speechBox, assistantBox),
      h("div", { class: "col", style: { flex: "1 1 360px" } }, ...(callBox ? [callBox] : []), pairBox, devices),
    );
  }

  private select(id: string, label: string, value: string, options: [string, string][], set: (p: PhoneConfig, v: string) => void) {
    return [
      h("label", { for: id }, label),
      h("select", {
        id, class: "field", style: { width: "100%", minWidth: "0" },
        onchange: (e: Event) => {
          const sel = e.target as HTMLSelectElement;
          sel.blur(); // so the models below update at once
          this.save((p) => set(p, sel.value));
        },
      }, ...options.map(([v, text]) => h("option", { value: v, selected: value === v ? "" : undefined }, text))),
    ];
  }

  private speechContent(st: PhoneStatus) {
    const cfg = this.cfg;
    const sp = st.speech;
    const model = (id: string) => sp.models.find((m) => m.id === id);
    const sized = (id: string, text: string) => {
      const m = model(id);
      return m ? `${text} · ${mb(m.bytes)}${m.installed ? " ✓" : ""}` : text;
    };
    const needed = sp.models.filter((m) => m.needed);
    const missing = needed.filter((m) => !m.installed);
    const missingBytes = missing.reduce((n, m) => n + m.bytes, 0);
    const spare = sp.models.filter((m) => m.installed && !m.needed);

    const state = missing.length ? h("div", { class: "warn" }, "○ not set up: download the models below to talk to routee on a call")
      : sp.state === "ready" ? h("div", { class: "ok" }, "● ready")
      : sp.state === "loading" ? h("div", { class: "dim" }, "◌ loading…")
      : sp.state === "failed" ? h("div", { class: "err" }, `✕ ${sp.problem ?? "couldn't load"}`)
      : h("div", { class: "dim" }, "○ downloaded; loads when a call starts");

    const row = (m: PhoneModel, extra: Node | null) => h("div", { class: "row" },
      span(m.installed ? "ok" : "dim", m.installed ? "●" : "○"),
      h("span", { style: { flex: "1 1 auto" } }, m.label,
        span("dim", m.done !== null ? ` · ${mb(m.done)} of ${mb(m.bytes)}` : ` · ${mb(m.bytes)}${m.installed ? "" : " · not downloaded"}`)),
      extra);

    return [
      h("div", { class: "dim" },
        "Speech runs on this PC: your voice never leaves it. A speech model hears you; routee answers in the voice you pick, or the phone reads its replies with its own voice. ",
        "The voice assistant below gets the text."),
      h("div", { class: "kv", style: { marginTop: "8px" } },
        ...this.select("phone-stt", "speech to text", cfg.stt_model, [
          ["auto", `auto · ${sp.auto_stt} on this PC`],
          ["parakeet", sized("parakeet-tdt-0.6b-ultra-int8", "Parakeet Ultra · 25 languages")],
          ["base.en", sized("whisper-base.en", "Whisper base.en · smallest")],
          ["small.en", sized("whisper-small.en", "Whisper small.en")],
        ], (p, v) => (p.stt_model = v)),
        ...this.select("phone-tts", "routee's voice", cfg.tts, [
          ["piper", sized("piper-lessac-medium-int8", "Piper · light")],
          ["kokoro", sized("kokoro-int8-en", "Kokoro · more natural")],
          ["phone", "the phone's own voice"],
        ], (p, v) => (p.tts = v))),
      h("div", { style: { marginTop: "8px" } }, state),
      h("div", { style: { display: "flex", flexDirection: "column", gap: "4px", marginTop: "8px" } }, ...needed.map((m) => row(m, null))),
      missing.length && !sp.downloading
        ? h("button", {
          class: "btn primary", style: { marginTop: "8px" },
          onclick: async () => {
            try {
              await api.phone.downloadModels();
            } catch (e) {
              toast(String(e), "err");
            }
            this.refresh(false);
          },
        }, `download ${mb(missingBytes)}`)
        : null,
      sp.downloading ? h("div", { class: "dim", style: { marginTop: "8px" } }, "downloading… each file is checked against its pinned checksum before it's used") : null,
      sp.download_error ? h("div", { class: "err", style: { marginTop: "8px" } }, `✕ ${sp.download_error}`) : null,
      missing.length && !sp.downloading
        ? h("div", { class: "dim", style: { marginTop: "4px" } }, "From the sherpa-onnx project on GitHub and Hugging Face.")
        : null,
      spare.length ? h("div", { class: "dim", style: { marginTop: "10px" } }, "downloaded, not in use") : null,
      ...spare.map((m) => row(m, h("button", {
        class: "btn",
        onclick: async () => {
          try {
            await api.phone.removeModel(m.id);
            toast(`${m.label} deleted`, "ok");
          } catch (e) {
            toast(String(e), "err");
          }
          this.refresh(false);
        },
      }, "delete"))),
    ];
  }

  /** The model that understands what you say on a call and talks back (docs/phone.md). */
  private assistantContent(st: PhoneStatus) {
    const a = st.assistant;
    const cfg = this.cfg;
    const known = cfg.assistant === "auto" || cfg.assistant === "off" || a.options.some(([id]) => id === cfg.assistant);
    const options: [string, string][] = [
      ["auto", `auto · ${a.auto ?? "nothing available"}`],
      ["off", "off · fixed phrases only"],
      ...a.options,
      ...(known ? [] : [[cfg.assistant, `${cfg.assistant} · not in the catalog`] as [string, string]]),
    ];
    const state = cfg.assistant === "off" ? h("div", { class: "dim" }, "○ off: routee understands only fixed phrases such as \"continue\" and \"stop\"")
      : a.active ? h("div", { class: "ok" }, `● ${a.active}`)
      : h("div", { class: "warn" }, "○ no model available: calls use fixed phrases until one is set up");
    return [
      h("div", { class: "dim" },
        "A model understands what you say, picks sessions by meaning, answers questions and speaks replies in plain words. ",
        "Your words, session titles and replies without their code go to it. Approvals never do: routee asks those itself and only a plain yes or no counts."),
      h("div", { class: "kv", style: { marginTop: "8px" } },
        ...this.select("phone-assistant", "model", cfg.assistant, options, (p, v) => (p.assistant = v))),
      h("div", { style: { marginTop: "8px" } }, state),
      h("div", { class: "dim", style: { marginTop: "4px" } }, "Reply summaries always come from the provider that ran the turn."),
    ];
  }

  /** The relay (docs/relay.md): join with an invite, see the connection, leave. */
  private relayContent(st: PhoneStatus) {
    const cfg = this.cfg;
    const r = st.relay;
    const intro = h("div", { class: "dim" },
      "For a phone on mobile data or another network, or a PC in a VM: routee and the phone both connect out to a relay ",
      "you or a friend host. Calls stay encrypted end to end; the relay only passes them on.");
    const form = (again: boolean) => {
      if (again && !this.relayUrl) this.relayUrl = cfg.relay_url.replace(/^wss:\/\//, "");
      const field = (id: string, label: string, value: string, placeholder: string, set: (v: string) => void) => [
        h("label", { for: id }, label),
        h("input", {
          id, class: "field", value, placeholder, spellcheck: "false", autocomplete: "off", style: { width: "100%", minWidth: "0" },
          oninput: (e: Event) => set((e.target as HTMLInputElement).value),
          onkeydown: (e: KeyboardEvent) => { if (e.key === "Enter") join(); },
        }),
      ];
      const join = async () => {
        if (this.joining) return;
        if (!this.relayUrl.trim() || !this.relayInvite.trim()) {
          toast("enter the relay's address and an invite", "err");
          return;
        }
        this.joining = true;
        this.render();
        try {
          await api.phone.relayJoin(this.relayUrl, this.relayInvite);
          store.config = await api.getConfig();
          store.notify();
          this.relayInvite = "";
          toast("joined the relay", "ok");
        } catch (e) {
          toast(String(e), "err");
        }
        this.joining = false;
        await this.refresh(false);
      };
      return [
        h("div", { class: "kv", style: { marginTop: "8px" } },
          ...field("phone-relay-url", "address", this.relayUrl, "relay.example.com", (v) => (this.relayUrl = v)),
          ...field("phone-relay-invite", "invite", this.relayInvite, "from the relay's admin page", (v) => (this.relayInvite = v))),
        h("button", { class: "btn primary", style: { marginTop: "8px" }, disabled: this.joining ? "" : undefined, onclick: join },
          this.joining ? "joining…" : again ? "join again" : "join relay"),
      ];
    };
    if (!cfg.relay_url) return [intro, ...form(false)];
    const host = cfg.relay_url.replace(/^wss?:\/\//, "");
    const line = !st.enabled ? h("div", { class: "dim" }, `○ ${host} · off while phone calls are off`)
      : !r || r.state === "connecting" ? h("div", { class: "dim" }, `◌ connecting to ${host}…`)
      : r.state === "connected" ? h("div", { class: "ok" }, `● connected to ${host}`, r.name ? span("dim", ` as “${r.name}”`) : null)
      : r.state === "offline" ? h("div", { class: "warn" }, `○ can't reach ${host}, retrying`, r.detail ? span("dim", ` · ${r.detail}`) : null)
      : h("div", { class: "err" }, `✕ ${host} refused routee`, r.detail ? span("dim", ` · ${r.detail}`) : null);
    const leave = h("button", {
      class: "btn danger", style: { marginTop: "8px" },
      onclick: async () => {
        const ok = await ask(`Stop using ${host}? Phones paired through it can't reach routee until you pair them again. The relay's owner can also remove routee there.`, { title: "Leave relay", kind: "warning" });
        if (!ok) return;
        try {
          await api.phone.relayLeave();
          store.config = await api.getConfig();
          store.notify();
          this.relayUrl = "";
        } catch (e) {
          toast(String(e), "err");
        }
        this.refresh(false);
      },
    }, "leave relay");
    return [
      line,
      h("div", { class: "dim" }, "Phones pair and connect through the relay, on any network."),
      ...(r?.state === "refused" ? form(true) : []),
      leave,
    ];
  }

  private pairingContent(st: PhoneStatus) {
    if (!st.enabled) return [h("div", { class: "dim" }, "Turn on phone calls first.")];
    if (!st.listening.length && !this.cfg.relay_url) return [h("div", { class: "dim" }, "Pick an address to listen on, or join a relay, first.")];
    const p = this.pairing;
    if (!p) {
      return [
        h("div", { class: "dim" }, "Open the routee app on your phone and scan the code. The code works once, for five minutes."),
        h("button", {
          class: "btn primary", style: { marginTop: "8px" },
          onclick: async () => {
            try {
              this.pairing = await api.phone.pair();
            } catch (e) {
              toast(String(e), "err");
            }
            this.render();
          },
        }, "show pairing code"),
      ];
    }
    const left = Math.max(0, Math.round(p.expires - Date.now() / 1000));
    return [
      qrCanvas(p),
      h("div", { class: "dim" }, p.relay ? `through the relay ${p.relay.replace(/^wss?:\/\//, "")}` : `${p.addrs.join(", ")} · port ${p.port}`),
      // Grouped in fours, as the phone shows it on its "check routee's key" step.
      h("div", {}, span("dim", "routee's key  "), span("acc bold", p.fingerprint.slice(0, 16).match(/.{1,4}/g)!.join(" ")), span("dim", " …")),
      h("div", { class: "row", style: { marginTop: "8px" } },
        span("dim", `expires in ${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}`),
        span("spacer"),
        h("button", { class: "btn", onclick: async () => { await api.phone.cancelPair(); this.pairing = null; this.refresh(false); } }, "cancel")),
    ];
  }

  private toggleAddr(addr: string) {
    this.save((p) => {
      p.bind_addrs = p.bind_addrs.includes(addr) ? p.bind_addrs.filter((a) => a !== addr) : [...p.bind_addrs, addr];
    });
  }
}

function mb(bytes: number) {
  return `${Math.max(0.1, bytes / 1e6).toFixed(bytes < 1e7 ? 1 : 0)} MB`;
}

/** Draws the QR code black on white (whatever the theme) with the standard four-module margin. */
function qrCanvas(p: PhonePairing) {
  const scale = 6;
  const margin = 4;
  const size = (p.width + margin * 2) * scale;
  const c = h("canvas", { width: size, height: size, role: "img", "aria-label": "Pairing QR code", style: { imageRendering: "pixelated", alignSelf: "flex-start" } });
  const g = c.getContext("2d")!;
  g.fillStyle = "#fff";
  g.fillRect(0, 0, size, size);
  g.fillStyle = "#000";
  p.qr.forEach((dark, i) => {
    if (dark) g.fillRect((margin + (i % p.width)) * scale, (margin + Math.floor(i / p.width)) * scale, scale, scale);
  });
  return c;
}
