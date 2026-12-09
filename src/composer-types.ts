// What the pieces around the prompt box take and offer.
import type { Effort } from "./api";

export interface SlashItem {
  name: string;
  hint: string;
  /** A routing override (`/opus`, `/high`): picking it adds it to the prompt, and Enter never sends it alone. */
  override?: boolean;
}

export interface FolderSource {
  current(): string;
  recent(): { cwd: string; name: string }[];
  pick(cwd: string): void;
  browse(): void;
  scratch(): void;
}

export interface SlashHandle {
  /** Handles a key while the menu is open; true when the key was the menu's. */
  key(e: KeyboardEvent): boolean;
  close(): void;
}

export interface QueueHandle {
  render(items: string[]): void;
}

export interface AttachHandle {
  list(): string[];
  pick(): void;
  add(paths: string[]): void;
  /** The attached paths, cleared for the next prompt. */
  take(): string[];
}

export interface FolderHandle {
  render(): void;
}

export interface PickerHandle {
  render(): void;
  /** What to send with a prompt: the picked model and effort, if any. */
  value(): { model?: string; effort?: Effort };
  /** "/" menu entries for routing overrides: the models, the levels and efforts on offer. */
  overrides(extra: { free: boolean }): SlashItem[];
}
