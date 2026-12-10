// Run with `npm test`. Dialogs, without what they look like.
import { test, beforeEach } from "node:test";
import assert from "node:assert/strict";
import { FakeElement } from "./dev/runes.mjs";

const { openModal } = await import("./modal.ts");

const app = Object.assign(new FakeElement(), { inert: false });
document.getElementById = ((id: string) => (id === "app" ? app : null)) as any;

class Dialog extends FakeElement {
  open = false;
  modal = false;
  inert = false;
  /** The backdrop put in front of it. */
  shade: any;
  before(x: any) { this.shade = Object.assign(x, { remove() {} }); }
  querySelectorAll() { return []; }
  show() { this.open = true; }
  showModal() { this.open = this.modal = true; }
  close() { this.open = false; }
}
let closing: (() => void)[] = [];
const show = (o = {}) => {
  const d = new Dialog();
  closing.push(openModal(d as any, o));
  return d;
};

beforeEach(() => {
  closing.forEach((close) => close());
  closing = [];
});

test("a dialog blocks the app but not the window, so the title bar still works", () => {
  const d = show();
  assert.equal(d.modal, false);
  assert.equal(d.open, true);
  assert.equal(app.inert, true);
  closing.pop()!();
  assert.equal(app.inert, false);
});

test("an approval stays in front of a dialog opened after it", () => {
  const approval = show({ top: true });
  const other = show();
  assert.equal(approval.inert, false);
  assert.equal(other.inert, true);
});

test("a click on the backdrop closes a dialog; one on its own padding doesn't", () => {
  let closed = 0;
  const d = show({ backdrop: () => closed++ });
  d.dispatchEvent(new Event("click"));
  assert.equal(closed, 0);
  d.shade.dispatchEvent(new Event("click"));
  assert.equal(closed, 1);
});
