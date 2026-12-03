// Phone calls: turn them on, choose where routee listens, pair phones with a QR code, and set
// when routee rings you. Spec: docs/phone.md.
import { ask } from "@tauri-apps/plugin-dialog";
import { api, type PhoneConfig, type PhoneIface, type PhonePairing, type PhoneStatus } from "../api";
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

  private async refresh(withIfaces: boolean) {
    try {
      const [status, ifaces] = await Promise.all([api.phone.status(), withIfaces ? api.phone.interfaces() : Promise.resolve(this.ifaces)]);
      this.status = status;
      this.ifaces = ifaces;
      if (this.pairing && (!status.pairing_open || this.pairing.expires * 1000 < Date.now())) this.pairing = null;
    } catch (e) {
      toast(`phone: ${e}`, "err");
    }
    this.render();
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

  render() {
    clear(this.el);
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
      : h("div", { class: "dim" }, cfg.enabled ? "○ not listening" : "○ off: nothing is listening");

    const setup = box("phone calls", null,
      this.check("turn on phone calls", cfg.enabled, () => this.save((p) => (p.enabled = !p.enabled))),
      h("div", { class: "dim" },
        "Your phone talks to routee only over your home network or a private network such as Tailscale. ",
        "Nothing is opened to the internet and routee runs no server."),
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

    const pairBox = box("pair a phone", null, ...this.pairingContent(st));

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
        }, "revoke"))),
      h("div", { class: "dim", style: { marginTop: "8px" } }, "Calls ring and show what's waiting. Talking to routee (speech) comes in the next step."));

    this.el.append(
      h("div", { class: "col", style: { flex: "1 1 360px", maxWidth: "520px" } }, setup, ringing),
      h("div", { class: "col", style: { flex: "1 1 360px" } }, pairBox, devices),
    );
  }

  private pairingContent(st: PhoneStatus) {
    if (!st.enabled) return [h("div", { class: "dim" }, "Turn on phone calls first.")];
    if (!st.listening.length) return [h("div", { class: "dim" }, "Pick an address to listen on first.")];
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
      h("div", { class: "dim" }, `${p.addrs.join(", ")} · port ${p.port}`),
      h("div", { class: "dim" }, `routee's key: ${p.fingerprint.slice(0, 16)}…`),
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
