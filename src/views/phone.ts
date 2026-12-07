// Phone calls: turn them on, choose where routee listens, pair phones with a QR code, and set
// when routee rings you. Spec: docs/phone.md.
import { ask } from "@tauri-apps/plugin-dialog";
import { api, type PhoneConfig, type PhoneIface, type PhoneModel, type PhonePairing, type PhoneStatus } from "../api";
import { ago, clear, h, toast } from "../dom";
import { store } from "../state.svelte";
import { button, card, dot, group, pageHeader, row, switchEl, switchRow } from "../ui";

const KIND_LABEL: Record<PhoneIface["kind"], string> = {
  tailscale: "Tailscale",
  zerotier: "ZeroTier",
  wireguard: "WireGuard",
  lan: "LAN",
  loopback: "This PC only",
};

type Child = Node | string | null | false;

export class PhoneView {
  el = h("div", { class: "page" });
  private status: PhoneStatus | null = null;
  private ifaces: PhoneIface[] = [];
  private pairing: PhonePairing | null = null;
  private timer: number | null = null;
  /** Ticks the pairing countdown each second, writing only its text. */
  private countdown: number | null = null;
  private visible = false;
  /** A re-render held back while a field has focus (it would close a dropdown or wipe typing). */
  private held = false;
  /** The relay form, kept across re-renders. */
  private relayUrl = "";
  private relayInvite = "";
  private joining = false;
  private callLinesEl: HTMLElement | null = null;
  private callCountEl: HTMLElement | null = null;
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
      // Idle time and device state change on their own.
      this.timer = window.setInterval(() => {
        if (!document.body.contains(this.el)) {
          this.visible = false;
          window.clearInterval(this.timer!);
          this.timer = null;
          this.stopCountdown();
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
    if (!this.callLinesEl) { this.render(); return; }
    this.appendLine(e.speaker, e.text);
    if (this.callCountEl) this.callCountEl.textContent = String(this.status.call.lines.length);
  }

  private appendLine(speaker: string, text: string) {
    if (!this.callLinesEl) return;
    this.callLinesEl.appendChild(this.lineRow(speaker === "you" ? "you" : "routee", text));
    if (this.transcriptStick) this.callLinesEl.scrollTop = this.callLinesEl.scrollHeight;
  }

  private lineRow(who: "you" | "routee", text: string) {
    return h("div", { class: `call-line ${who}` },
      h("span", { class: "call-who" }, who === "you" ? "You" : "routee"),
      h("span", { class: "call-text", dir: "auto" }, text));
  }

  private async refresh(withIfaces: boolean) {
    try {
      const [status, ifaces] = await Promise.all([api.phone.status(), withIfaces ? api.phone.interfaces() : Promise.resolve(this.ifaces)]);
      this.status = status;
      this.ifaces = ifaces;
      if (this.pairing && (!status.pairing_open || this.pairing.expires * 1000 < Date.now())) this.pairing = null;
    } catch (e) {
      toast(`Phone: ${e}`, "err");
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

  private num(id: string, label: string, value: number, min: number, max: number, set: (p: PhoneConfig, v: number) => void) {
    return [
      h("label", { for: id }, label),
      h("input", {
        id, class: "field", type: "number", min, max, value: String(value), style: { width: "96px" },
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
        id, class: "field", type: "time", value, style: { width: "128px" },
        onchange: (e: Event) => this.save((p) => set(p, (e.target as HTMLInputElement).value)),
      }),
    ];
  }

  private select(id: string, label: string, value: string, options: [string, string][], set: (p: PhoneConfig, v: string) => void) {
    return [
      h("label", { for: id }, label),
      h("select", {
        id, class: "field",
        onchange: (e: Event) => {
          const sel = e.target as HTMLSelectElement;
          sel.blur(); // so the models below update at once
          this.save((p) => set(p, sel.value));
        },
      }, ...options.map(([v, text]) => h("option", { value: v, selected: value === v ? "" : undefined }, text))),
    ];
  }

  /** One status line: a dot and a sentence, with optional dim detail. */
  private status_(state: "ok" | "run" | "wait" | "err" | "idle", text: string, detail?: string | null) {
    return h("div", { class: `status-line ${state}` }, dot(state), h("span", null, text, detail ? h("span", { class: "dim" }, ` · ${detail}`) : null));
  }

  private callCard() {
    const call = this.status?.call;
    if (!call || (call.lines.length === 0 && !call.active)) return null;
    const lines = h("div", { class: "call-lines" });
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
    this.callCountEl = h("span", { class: "display" }, String(call.lines.length));
    return card(call.active ? "Live call" : "Last call",
      h("div", { class: "call-head" },
        call.active ? this.status_("ok", "On call") : this.status_("idle", "Ended"),
        h("span", { class: "spacer" }),
        h("span", { class: "dim t-small" }, this.callCountEl, call.lines.length === 1 ? " line" : " lines")),
      call.lines.length ? lines : h("div", { class: "dim" }, call.active ? "Listening…" : "No transcript."));
  }

  render() {
    if (this.callLinesEl) {
      this.transcriptStick = this.callLinesEl.scrollTop + this.callLinesEl.clientHeight >= this.callLinesEl.scrollHeight - 20;
      this.transcriptScrollTop = this.callLinesEl.scrollTop;
    }
    const scroll = this.el.scrollTop;
    clear(this.el);
    this.callLinesEl = null;
    this.callCountEl = null;
    this.stopCountdown();
    const cfg = this.cfg;
    const st = this.status;
    if (!cfg || !st) return;

    // Addresses: this machine's private addresses, plus saved ones it no longer has.
    const known = new Set(this.ifaces.map((i) => i.addr));
    const missing = cfg.bind_addrs.filter((a) => !known.has(a));
    const addrRow = (addr: string, detail: string) => row({
      label: addr, detail, title: `${addr} · ${detail}`,
      trailing: switchEl(cfg.bind_addrs.includes(addr), () => this.toggleAddr(addr), `Listen on ${addr}`),
    });
    const addrRows = [
      ...this.ifaces.map((i) => addrRow(i.addr, `${KIND_LABEL[i.kind]} · ${i.name}`)),
      ...missing.map((a) => addrRow(a, "Not on this PC right now")),
    ];

    const listening = st.listening.length
      ? this.status_("ok", `Listening on ${st.listening.join(", ")}`)
      : this.status_("idle", !cfg.enabled ? "Off: nothing is listening" : cfg.relay_url ? "Not listening: phones use the relay" : "Not listening");

    const setup = card("Phone calls",
      switchRow("Phone calls", cfg.enabled, () => this.save((p) => (p.enabled = !p.enabled)),
        "Your phone reaches routee over your home network, a private network such as Tailscale, or a relay you trust. routee opens nothing to the internet."),
      h("h4", { class: "label sub" }, "Listen on"),
      addrRows.length ? group(...addrRows) : h("div", { class: "notice" }, "No private addresses found. Install Tailscale on this PC and your phone, or join your home network."),
      h("div", { class: "form" }, ...this.num("phone-port", "Port", cfg.port, 1024, 65535, (p, v) => (p.port = v))),
      listening,
      ...st.errors.map((e) => h("div", { class: "notice err" }, e)));

    const idle = st.idle_secs === null ? "Idle time can't be read here, so only the unanswered timer decides."
      : st.idle_secs < cfg.away_idle_mins * 60 ? `You're here (idle ${Math.floor(st.idle_secs / 60)}m).` : `You're away (idle ${Math.floor(st.idle_secs / 60)}m).`;
    const ringing = card("When routee rings you",
      h("div", { class: "dim" }, "For an approval, a finished or failed turn, or a question, and only while you're away from the PC."),
      h("div", { class: "form" },
        ...this.num("phone-away", "Away after idle (min)", cfg.away_idle_mins, 1, 240, (p, v) => (p.away_idle_mins = v)),
        ...this.num("phone-wait", "Ring after waiting (min)", cfg.unanswered_mins, 0, 240, (p, v) => (p.unanswered_mins = v)),
        ...this.num("phone-retry", "Retry a missed call after (min)", cfg.retry_mins, 1, 240, (p, v) => (p.retry_mins = v)),
        ...this.time("phone-quiet-start", "Quiet hours from", cfg.quiet_start, (p, v) => (p.quiet_start = v)),
        ...this.time("phone-quiet-end", "Quiet hours until", cfg.quiet_end, (p, v) => (p.quiet_end = v))),
      h("div", { class: "dim t-small" }, idle, st.waiting ? h("span", null, " ", h("span", { class: "display" }, String(st.waiting)), " waiting.") : null));

    const devices = card(`Paired phones · ${st.devices.length}`,
      st.devices.length === 0
        ? h("div", { class: "dim" }, "None yet.")
        : group(...st.devices.map((d) => row({
            lead: dot(d.connected ? "ok" : "idle"),
            label: d.name, title: d.name,
            detail: d.connected ? `Connected · ${d.unlocked ? "unlocked" : "locked"}` : d.last_seen ? `Last seen ${ago(d.last_seen)}` : "Never connected",
            trailing: button("Revoke", {
              kind: "danger",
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
            }),
          }))));

    this.el.append(h("div", { class: "page-inner" },
      pageHeader("Phone"),
      h("div", { class: "cols" },
        h("div", { class: "stack-lg" }, setup, card("Relay", ...this.relayContent(st)), ringing, card("Speech", ...this.speechContent(st)), card("Voice assistant", ...this.assistantContent(st))),
        h("div", { class: "stack-lg" }, this.callCard(), card("Pair a phone", ...this.pairingContent(st)), devices))));
    this.el.scrollTop = scroll;
  }

  private speechContent(st: PhoneStatus): Child[] {
    const cfg = this.cfg;
    const sp = st.speech;
    const model = (id: string) => sp.models.find((m) => m.id === id);
    const sized = (id: string, text: string) => {
      const m = model(id);
      return m ? `${text} · ${mb(m.bytes)}${m.installed ? " · downloaded" : ""}` : text;
    };
    const needed = sp.models.filter((m) => m.needed);
    const missing = needed.filter((m) => !m.installed);
    const missingBytes = missing.reduce((n, m) => n + m.bytes, 0);
    const spare = sp.models.filter((m) => m.installed && !m.needed);

    // A load failure comes first: it explains the state even while other models are missing.
    const states: Child[] = [
      sp.state === "failed" ? this.status_("err", "Couldn't load speech", sp.problem) : null,
      sp.download_error ? this.status_("err", "Download failed", sp.download_error) : null,
      missing.length ? this.status_("wait", "Not set up: download the models below to talk to routee on a call")
        : sp.state === "ready" ? this.status_("ok", "Ready")
        : sp.state === "loading" ? this.status_("run", "Loading…")
        : sp.state === "failed" ? null
        : this.status_("idle", "Downloaded; loads when a call starts"),
    ];

    const modelRow = (m: PhoneModel, trailing: Child) => row({
      lead: dot(m.installed ? "ok" : "idle"),
      label: m.label, title: m.label,
      detail: m.done !== null ? `${mb(m.done)} of ${mb(m.bytes)}` : `${mb(m.bytes)}${m.installed ? "" : " · not downloaded"}`,
      trailing,
    });

    return [
      h("div", { class: "dim" },
        "Speech runs on this PC, so your voice never leaves it. A speech model hears you; routee answers in the voice you pick, or the phone reads replies with its own voice."),
      h("div", { class: "form" },
        ...this.select("phone-stt", "Speech to text", cfg.stt_model, [
          ["auto", `Auto · ${sp.auto_stt} on this PC`],
          ["parakeet", sized("parakeet-tdt-0.6b-ultra-int8", "Parakeet Ultra · 25 languages")],
          ["base.en", sized("whisper-base.en", "Whisper base.en · smallest")],
          ["small.en", sized("whisper-small.en", "Whisper small.en")],
        ], (p, v) => (p.stt_model = v)),
        ...this.select("phone-tts", "routee's voice", cfg.tts, [
          ["piper", sized("piper-lessac-medium-int8", "Piper · light")],
          ["kokoro", sized("kokoro-int8-en", "Kokoro · more natural")],
          ["phone", "The phone's own voice"],
        ], (p, v) => (p.tts = v))),
      ...states,
      needed.length ? group(...needed.map((m) => modelRow(m, null))) : null,
      missing.length && !sp.downloading
        ? h("div", { class: "btn-row" },
            button(`Download ${mb(missingBytes)}`, {
              kind: "primary",
              onclick: async () => {
                try {
                  await api.phone.downloadModels();
                } catch (e) {
                  toast(String(e), "err");
                }
                this.refresh(false);
              },
            }),
            h("span", { class: "dim t-small" }, "From the sherpa-onnx project on GitHub and Hugging Face."))
        : null,
      sp.downloading ? this.status_("run", "Downloading…", "each file is checked against its pinned checksum before use") : null,
      spare.length ? h("h4", { class: "label sub" }, "Downloaded, not in use") : null,
      spare.length ? group(...spare.map((m) => modelRow(m, button("Delete", {
        kind: "plain",
        onclick: async () => {
          try {
            await api.phone.removeModel(m.id);
            toast(`${m.label} deleted`, "ok");
          } catch (e) {
            toast(String(e), "err");
          }
          this.refresh(false);
        },
      })))) : null,
    ];
  }

  /** The model that understands what you say on a call and talks back (docs/phone.md). */
  private assistantContent(st: PhoneStatus): Child[] {
    const a = st.assistant;
    const cfg = this.cfg;
    const known = cfg.assistant === "auto" || cfg.assistant === "off" || a.options.some(([id]) => id === cfg.assistant);
    const options: [string, string][] = [
      ["auto", `Auto · ${a.auto ?? "nothing available"}`],
      ["off", "Off · fixed phrases only"],
      ...a.options,
      ...(known ? [] : [[cfg.assistant, `${cfg.assistant} · not in the catalog`] as [string, string]]),
    ];
    const state = cfg.assistant === "off" ? this.status_("idle", "Off: routee understands only fixed phrases such as “continue” and “stop”")
      : a.active ? this.status_("ok", a.active)
      : this.status_("wait", "No model available: calls use fixed phrases until one is set up");
    return [
      h("div", { class: "dim" },
        "A model understands what you say, picks chats by meaning, answers questions and speaks replies in plain words. ",
        "Your words, chat titles and replies without their code go to it. Approvals never do: routee asks those itself, and only a plain yes or no counts."),
      h("div", { class: "form" }, ...this.select("phone-assistant", "Model", cfg.assistant, options, (p, v) => (p.assistant = v))),
      state,
      h("div", { class: "dim t-small" }, "Reply summaries always come from the provider that ran the turn."),
    ];
  }

  /** The relay (docs/relay.md): join with an invite, see the connection, leave. */
  private relayContent(st: PhoneStatus): Child[] {
    const cfg = this.cfg;
    const r = st.relay;
    const intro = h("div", { class: "dim" },
      "For a phone on mobile data or another network, or a PC in a VM: routee and the phone both connect out to a relay ",
      "you or a friend host. Calls stay encrypted end to end; the relay only passes them on.");
    const form = (again: boolean): Child[] => {
      if (again && !this.relayUrl) this.relayUrl = cfg.relay_url.replace(/^wss:\/\//, "");
      const field = (id: string, label: string, value: string, placeholder: string, set: (v: string) => void) => [
        h("label", { for: id }, label),
        h("input", {
          id, class: "field", value, placeholder, spellcheck: "false", autocomplete: "off", style: { width: "100%" },
          oninput: (e: Event) => set((e.target as HTMLInputElement).value),
          onkeydown: (e: KeyboardEvent) => { if (e.key === "Enter") join(); },
        }),
      ];
      const join = async () => {
        if (this.joining) return;
        if (!this.relayUrl.trim() || !this.relayInvite.trim()) {
          toast("Enter the relay's address and an invite", "err");
          return;
        }
        this.joining = true;
        this.render();
        try {
          await api.phone.relayJoin(this.relayUrl, this.relayInvite);
          store.config = await api.getConfig();
          store.notify();
          this.relayInvite = "";
          toast("Joined the relay", "ok");
        } catch (e) {
          toast(String(e), "err");
        }
        this.joining = false;
        await this.refresh(false);
      };
      return [
        h("div", { class: "form" },
          ...field("phone-relay-url", "Address", this.relayUrl, "relay.example.com", (v) => (this.relayUrl = v)),
          ...field("phone-relay-invite", "Invite", this.relayInvite, "From the relay's admin page", (v) => (this.relayInvite = v))),
        h("div", { class: "btn-row" },
          button(this.joining ? "Joining…" : again ? "Join again" : "Join relay", { kind: "primary", disabled: this.joining, onclick: join })),
      ];
    };
    if (!cfg.relay_url) return [intro, ...form(false)];
    const host = cfg.relay_url.replace(/^wss?:\/\//, "");
    const line = !st.enabled ? this.status_("idle", host, "off while phone calls are off")
      : !r || r.state === "connecting" ? this.status_("run", `Connecting to ${host}…`)
      : r.state === "connected" ? this.status_("ok", `Connected to ${host}`, r.name ? `as “${r.name}”` : null)
      : r.state === "offline" ? this.status_("wait", `Can't reach ${host}, retrying`, r.detail)
      : this.status_("err", `${host} refused routee`, r.detail);
    return [
      line,
      h("div", { class: "dim" }, "Phones pair and connect through the relay, on any network."),
      ...(r?.state === "refused" ? form(true) : []),
      h("div", { class: "btn-row" },
        button("Leave relay", {
          kind: "danger",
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
        })),
    ];
  }

  private pairingContent(st: PhoneStatus): Child[] {
    if (!st.enabled) return [h("div", { class: "dim" }, "Turn on phone calls first.")];
    if (!st.listening.length && !this.cfg.relay_url) return [h("div", { class: "dim" }, "Pick an address to listen on, or join a relay, first.")];
    const p = this.pairing;
    if (!p) {
      return [
        h("div", { class: "dim" }, "Open the routee app on your phone and scan the code. It works once, for five minutes."),
        h("div", { class: "btn-row" },
          button("Show pairing code", {
            kind: "primary",
            onclick: async () => {
              try {
                this.pairing = await api.phone.pair();
              } catch (e) {
                toast(String(e), "err");
              }
              this.render();
            },
          })),
      ];
    }
    const timeLeft = h("span", { class: "display pair-timer" }, remaining(p.expires));
    this.countdown = window.setInterval(() => {
      if (!timeLeft.isConnected) { this.stopCountdown(); return; }
      if (p.expires * 1000 <= Date.now()) { this.pairing = null; this.render(); return; }
      timeLeft.textContent = remaining(p.expires);
    }, 1000);
    return [
      h("div", { class: "pair" },
        qrCanvas(p),
        h("div", { class: "pair-where", title: p.relay ?? p.addrs.join(", ") },
          p.relay ? `Through the relay ${p.relay.replace(/^wss?:\/\//, "")}` : `${p.addrs.join(", ")} · port ${p.port}`),
        // Grouped in fours, as the phone shows it on its "check routee's key" step.
        h("div", { class: "pair-key" }, h("span", { class: "dim" }, "routee's key"),
          h("span", { class: "display" }, `${p.fingerprint.slice(0, 16).match(/.{1,4}/g)!.join(" ")} …`))),
      h("div", { class: "btn-row" },
        h("span", { class: "dim" }, "Expires in ", timeLeft),
        h("span", { class: "spacer" }),
        button("Cancel", { kind: "plain", onclick: async () => { await api.phone.cancelPair().catch(() => {}); this.pairing = null; this.refresh(false); } })),
    ];
  }

  private stopCountdown() {
    if (this.countdown !== null) window.clearInterval(this.countdown);
    this.countdown = null;
  }

  private toggleAddr(addr: string) {
    this.save((p) => {
      p.bind_addrs = p.bind_addrs.includes(addr) ? p.bind_addrs.filter((a) => a !== addr) : [...p.bind_addrs, addr];
    });
  }
}

function remaining(expires: number) {
  const left = Math.max(0, Math.round(expires - Date.now() / 1000));
  return `${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}`;
}

function mb(bytes: number) {
  return `${Math.max(0.1, bytes / 1e6).toFixed(bytes < 1e7 ? 1 : 0)} MB`;
}

/** Draws the QR code black on white (whatever the theme) with the standard four-module margin. */
function qrCanvas(p: PhonePairing) {
  const scale = 6;
  const margin = 4;
  const size = (p.width + margin * 2) * scale;
  const c = h("canvas", { class: "pair-qr", width: size, height: size, role: "img", "aria-label": "Pairing QR code" });
  const g = c.getContext("2d")!;
  g.fillStyle = "#fff";
  g.fillRect(0, 0, size, size);
  g.fillStyle = "#000";
  p.qr.forEach((dark, i) => {
    if (dark) g.fillRect((margin + (i % p.width)) * scale, (margin + Math.floor(i / p.width)) * scale, scale, scale);
  });
  return c;
}
