// Draws a real component into a plain tree, for tests. `bind:value` only goes one way, `{@html}` is
// text, and moves aren't animated. Transitions and other `bind:`s can't be drawn.
const { createRenderer } = await import("svelte/renderer");
import "./runes.mjs";

class Node extends EventTarget {
  parent = null;
  children = [];
  attrs = {};
  value = "";
  constructor(type, text = "") {
    super();
    this.type = type;
    this.text = text;
  }
  remove() {
    if (this.parent) this.parent.children.splice(this.parent.children.indexOf(this), 1);
    this.parent = null;
  }
  focus() { document.activeElement = this; }
  click() { this.dispatchEvent(new Event("click")); }
  querySelector() { return null; }
  contains(n) { return n === this || this.children.some((c) => c.contains(n)); }
  /** Sends an event up from here, as the browser does. True when nothing stopped it. */
  fire(type, props = {}) {
    const e = Object.assign(new Event(type, { cancelable: true }), props);
    let up = true;
    e.stopPropagation = () => { up = false; };
    for (let n = this; n && up; n = n.parent) n.dispatchEvent(e);
    return up;
  }
  /** The elements with this name, at any depth. */
  all(name) {
    return this.children.flatMap((c) => [...(c.type === "element" && c.text === name ? [c] : []), ...c.all(name)]);
  }
}

const beside = (n, by) => n.parent?.children[n.parent.children.indexOf(n) + by] ?? null;

const renderer = createRenderer({
  createFragment: () => new Node("fragment"),
  createElement: (name) => new Node("element", name),
  createText: (text) => new Node("text", text),
  createComment: (text) => new Node("comment", text),
  getNodeType: (n) => n.type,
  getText: (n) => n.text,
  setText: (n, text) => { n.text = text; },
  getAttribute: (n, k) => n.attrs[k] ?? null,
  setAttribute: (n, k, v) => { n.attrs[k] = String(v); if (k === "value") n.value = v; },
  removeAttribute: (n, k) => { delete n.attrs[k]; },
  hasAttribute: (n, k) => k in n.attrs,
  getFirstChild: (n) => n.children[0] ?? null,
  getLastChild: (n) => n.children.at(-1) ?? null,
  getNextSibling: (n) => beside(n, 1),
  getParent: (n) => n.parent,
  remove: (n) => n.remove(),
  insert(parent, n, anchor) {
    for (const x of n.type === "fragment" ? [...n.children] : [n]) {
      x.remove();
      const at = anchor ? parent.children.indexOf(anchor) : parent.children.length;
      parent.children.splice(at, 0, x);
      x.parent = parent;
    }
  },
  addEventListener: (n, type, fn, o) => n.addEventListener(type, fn, o),
  removeEventListener: (n, type, fn, o) => n.removeEventListener(type, fn, o),
});
export default renderer;

/** Draws the component in `file` ("components/Switch.svelte") with `props`. What it draws is under
 * the node returned. */
export async function draw(file, props = {}) {
  const { default: component } = await import(`../${file}?real`);
  const { mountReal: mount, flushSync } = await import("svelte");
  const root = new Node("element", "root");
  const it = mount(component, { target: root, props, renderer });
  flushSync();
  return { root, it, flush: flushSync };
}
