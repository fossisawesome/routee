// Choosing files and folders in routee's own dialog layer. The system's open dialog (plugin-dialog)
// is a separate window routee can't style, so it is not used for these. Saving still is: there the
// backend, not the page, names the path (lib.rs).
import { mount, unmount } from "svelte";
import PathPicker from "./components/PathPicker.svelte";
import { layer } from "./modal";

export interface PickOpts {
  title: string;
  /** Where to open; home if it is gone. */
  start?: string;
}

function pick(mode: "folder" | "files", o: PickOpts): Promise<string[] | null> {
  return new Promise((done) => {
    const box = mount(PathPicker, {
      target: layer(),
      props: {
        mode,
        ...o,
        answer: (paths: string[] | null) => {
          unmount(box);
          done(paths);
        },
      },
    });
  });
}

/** The chosen folder, or null if the user backed out. */
export async function pickFolder(o: PickOpts): Promise<string | null> {
  return (await pick("folder", o))?.[0] ?? null;
}

/** The chosen files, or null if the user backed out. */
export const pickFiles = (o: PickOpts) => pick("files", o);
