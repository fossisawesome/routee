// What the Phone page knows, kept between visits, and the backend events that reach it.
import { api, type PhoneConfig, type PhoneIface, type PhonePairing, type PhoneStatus } from "./api";
import { toast } from "./toasts.svelte";
import { store } from "./state.svelte";

class Phone {
  status = $state<PhoneStatus | null>(null);
  ifaces = $state.raw<PhoneIface[]>([]);
  pairing = $state.raw<PhonePairing | null>(null);
  /** The relay form. */
  relayUrl = $state("");
  relayInvite = $state("");
  joining = $state(false);
  /** Saves that failed: the switches are built again to show what is really saved. */
  failed = $state(0);
  /** Set by the page while it exists: whether it is on screen. */
  shown: (() => boolean) | null = null;

  async refresh(withIfaces = false) {
    try {
      const [status, ifaces] = await Promise.all([api.phone.status(), withIfaces ? api.phone.interfaces() : Promise.resolve(this.ifaces)]);
      this.status = status;
      this.ifaces = ifaces;
      if (this.pairing && (!status.pairing_open || this.pairing.expires * 1000 < Date.now())) this.pairing = null;
      // A refused relay shows the form again, with its address filled in unless it is being typed.
      if (status.relay?.state === "refused" && !this.relayUrl && document.activeElement?.id !== "phone-relay-url") {
        this.relayUrl = store.config.phone.relay_url.replace(/^wss:\/\//, "");
      }
    } catch (e) {
      toast(`Phone: ${e}`, "err");
    }
  }

  async save(change: (p: PhoneConfig) => void) {
    await store.write(async () => {
      try {
        // From the saved settings, not this window's copy: another window may have changed them.
        const next: PhoneConfig = structuredClone((await api.getConfig()).phone);
        change(next);
        await api.phone.save(next);
        store.config.phone = (await api.getConfig()).phone;
        store.notify();
      } catch (e) {
        toast(String(e), "err");
        this.failed++;
      }
    });
    await this.refresh();
  }
}

export const phone = new Phone();

/** The backend's "phone" event. */
export function phoneEvent() {
  if (phone.shown?.()) phone.refresh();
}
