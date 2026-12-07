// The folder button under the prompt, and its menu: recent folders, the system dialog, or a new
// empty folder.
import { clear, h, span } from "../dom";
import { folderKey } from "../projects";
import { icon, type IconName } from "../ui";

export interface FolderSource {
  current(): string;
  recent(): { cwd: string; name: string }[];
  pick(cwd: string): void;
  browse(): void;
  scratch(): void;
}

const SHOWN = 8;

export class FolderPicker {
  private button = h("button", { class: "folder-chip", type: "button", "aria-haspopup": "listbox", "aria-expanded": "false" }) as HTMLButtonElement;
  private search = h("input", { class: "field", type: "search", placeholder: "Search folders", "aria-label": "Search folders" }) as HTMLInputElement;
  private list = h("div", { class: "folder-list", role: "listbox" });
  // tabindex: a click on the menu's own padding must keep focus inside it.
  private menu = h("div", { class: "folder-pop popover", tabindex: "-1", hidden: true }, this.search, this.list);
  el = h("span", { class: "folder-pick" }, this.menu, this.button);
  private runs: (() => void)[] = [];
  private sel = 0;

  constructor(private src: FolderSource) {
    this.button.addEventListener("click", () => (this.menu.hidden ? this.open() : this.close()));
    this.search.addEventListener("input", () => { this.sel = 0; this.renderList(); });
    // On the whole picker: focus can be back on the button with the menu still open.
    this.el.addEventListener("keydown", (e) => this.menu.hidden || this.onKey(e));
    this.el.addEventListener("focusout", (e) => {
      if (!this.el.contains(e.relatedTarget as Node | null)) this.close();
    });
  }

  render() {
    const cwd = this.src.current();
    const name = cwd.replace(/[\\/]+$/, "").split(/[\\/]/).pop() || cwd;
    clear(this.button);
    this.button.append(icon("folder", 14), span("ellipsis", name || "Choose folder"));
    this.button.title = cwd || "Choose the folder this chat works in";
  }

  private open() {
    this.menu.hidden = false;
    this.button.setAttribute("aria-expanded", "true");
    this.search.value = "";
    this.sel = 0;
    this.renderList();
    this.search.focus();
  }

  private close() {
    this.menu.hidden = true;
    this.button.setAttribute("aria-expanded", "false");
  }

  private renderList() {
    clear(this.list);
    this.runs = [];
    const q = this.search.value.toLowerCase().trim();
    const here = this.src.current() ? folderKey(this.src.current()) : "";
    const option = (name: IconName, label: string, title: string, tick: boolean, run: () => void) => {
      const i = this.runs.push(run) - 1;
      this.list.appendChild(h("button", {
        class: "folder-opt", type: "button", role: "option", title, "aria-selected": i === this.sel ? "true" : "false",
        onclick: () => this.run(i),
      }, icon(name, 14), h("span", { class: "ellipsis", dir: "auto" }, label), tick ? span("tick", "✓") : null));
    };
    const all = this.src.recent();
    // The latest few until a search, which looks through them all.
    const recent = q ? all.filter((f) => f.cwd.toLowerCase().includes(q)) : all.slice(0, SHOWN);
    if (recent.length) this.list.appendChild(h("div", { class: "folder-label" }, "Recent"));
    for (const f of recent) {
      const current = folderKey(f.cwd) === here;
      option("folder", f.name, f.cwd, current, () => current || this.src.pick(f.cwd));
    }
    if (recent.length) this.list.appendChild(h("hr", null));
    option("search", "Open a folder…", "Choose with the system dialog", false, () => this.src.browse());
    option("plus", "Start from scratch", "A new empty folder in routee-scratch", false, () => this.src.scratch());
    this.list.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  }

  private run(i: number) {
    this.close();
    this.button.focus();
    this.runs[i]?.();
  }

  private onKey(e: KeyboardEvent) {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      this.sel = (this.sel + (e.key === "ArrowDown" ? 1 : this.runs.length - 1)) % this.runs.length;
      this.renderList();
      this.search.focus();
    } else if (e.key === "Enter" && e.target === this.search) {
      this.run(this.sel);
    } else if (e.key === "Escape") {
      this.close();
      this.button.focus();
    } else return;
    // Esc here must not reach the shell, where it stops the turn.
    e.preventDefault();
    e.stopPropagation();
  }
}
