// Yes/no questions drawn in routee's own dialog layer. The native message box (plugin-dialog's ask)
// blocks the whole window until it is answered, so it is not used for these.
import { mount, unmount } from "svelte";
import ConfirmDialog from "./components/ConfirmDialog.svelte";
import { layer } from "./modal";

export interface ConfirmOpts {
  title?: string;
  kind?: "info" | "warning";
  okLabel?: string;
  cancelLabel?: string;
}

/** Resolves true for OK, false for Cancel, Esc or a click on the backdrop. */
export function confirm(message: string, o: ConfirmOpts = {}): Promise<boolean> {
  return new Promise((done) => {
    const box = mount(ConfirmDialog, {
      target: layer(),
      props: {
        message,
        ...o,
        answer: (ok: boolean) => {
          unmount(box);
          done(ok);
        },
      },
    });
  });
}
