// Lets `node --test` load the modules that hold the app's state (`*.svelte.ts`). Import this first,
// then import the module under test with `await import(...)`.
//
// What is real: the module, Svelte's runes, and everything it imports that isn't a component.
// What stands in: the backend (`backend`), components (`onMount`), and the few browser globals these
// modules touch. There is no DOM; `page.mjs` draws simple components without one.
import { existsSync, readFileSync } from "node:fs";
import { registerHooks } from "node:module";
import { fileURLToPath } from "node:url";
import { compile, compileModule } from "svelte/compiler";
import ts from "typescript";

const SVELTE = "routee-test:svelte";

registerHooks({
  resolve(spec, ctx, next) {
    // Svelte as the app runs it, but for mounting, which needs a page, and a hook on drawing.
    if (spec === "svelte" && ctx.parentURL !== SVELTE && !ctx.parentURL?.includes("/node_modules/")) return { url: SVELTE, shortCircuit: true };
    // What a component being drawn (page.mjs) is made of is real too.
    if (spec.endsWith(".svelte") && ctx.parentURL?.endsWith("?real") && !existsSync(new URL(`${spec}.ts`, ctx.parentURL))) spec += "?real";
    const at = spec.startsWith(".") && !spec.includes("?") && ctx.parentURL?.startsWith("file:") ? new URL(`${spec}.ts`, ctx.parentURL) : null;
    if (at && existsSync(at)) return next(at.href, ctx);
    const from = ctx.parentURL === SVELTE ? import.meta.url : ctx.parentURL;
    return next(spec, { ...ctx, parentURL: from, conditions: ["browser", ...ctx.conditions] });
  },
  load(url, ctx, next) {
    if (url === SVELTE) {
      const source = `import { flushSync as draw } from "svelte";
        export * from "svelte";
        export const flushSync = (fn) => {
          const out = draw(fn);
          globalThis.routeeDrawn?.();
          return out;
        };
        export { mount as mountReal } from "svelte";
        export const mount = (component, options) => component(options);
        export const unmount = () => {};`;
      return { format: "module", source, shortCircuit: true };
    }
    if (url.endsWith(".svelte?real")) {
      const file = fileURLToPath(url.split("?")[0]);
      // The few things a tree without a browser can't do, left out.
      const source = readFileSync(file, "utf8").replaceAll("{@html ", "{").replaceAll(" bind:value=", " value=").replace(/ animate:\w+=\{[^}]*\}/g, "");
      const { js } = compile(source, { filename: file, generate: "client", css: "external", experimental: { customRenderer: new URL("page.mjs", import.meta.url).href } });
      return { format: "module", source: js.code, shortCircuit: true };
    }
    if (url.endsWith(".svelte")) {
      const name = url.split("/").pop();
      return { format: "module", source: `export default (o) => globalThis.routeeMounts.get(${JSON.stringify(name)})?.(o.props ?? {}, o) ?? {};`, shortCircuit: true };
    }
    if (url.endsWith(".svelte.ts")) {
      const js = ts.transpileModule(readFileSync(fileURLToPath(url), "utf8"), {
        compilerOptions: { target: ts.ScriptTarget.ESNext, module: ts.ModuleKind.ESNext, verbatimModuleSyntax: true, useDefineForClassFields: true },
      }).outputText;
      return { format: "module", source: compileModule(js, { filename: fileURLToPath(url), generate: "client" }).js.code, shortCircuit: true };
    }
    return next(url, ctx);
  },
});

const mounts = (globalThis.routeeMounts = new Map());
/** What happens when the component in `file` ("Chat.svelte") is mounted. It is given its props. */
export const onMount = (file, fn) => mounts.set(file, fn);

/** Runs `fn` each time the page would have been drawn (after a `flushSync`). */
export const onDraw = (fn) => (globalThis.routeeDrawn = fn);

const answers = new Map();
/** Every command sent to the backend, in order, as `[name, args]`. */
export const calls = [];
/** Answers a backend command. Commands with no answer fail the test that sends them. */
export const backend = (handlers) => Object.entries(handlers).forEach(([name, fn]) => answers.set(name, fn));
export const called = (name) => calls.filter((c) => c[0] === name).map((c) => c[1]);

/** A promise settled from outside, for an answer that is slow to come. */
export function later() {
  let resolve, reject;
  const promise = new Promise((a, b) => ([resolve, reject] = [a, b]));
  return { promise, resolve, reject };
}

/** Lets everything that can run now run. */
export const settle = async () => {
  for (let i = 0; i < 20; i++) await new Promise((r) => setImmediate(r));
};

/** As much of an element as these modules use. */
export class FakeElement extends EventTarget {
  value = "";
  style = {};
  className = "";
  scrollHeight = 0;
  scrollTop = 0;
  clientHeight = 0;
  selectionStart = 0;
  appendChild(x) { return x; }
  contains() { return false; }
  focus() { document.activeElement = this; }
  select() {}
}

const put = (name, value) => Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
const stored = new Map();
put("localStorage", {
  getItem: (k) => stored.get(k) ?? null,
  setItem: (k, v) => void stored.set(k, String(v)),
  removeItem: (k) => void stored.delete(k),
  clear: () => stored.clear(),
});
put("window", globalThis);
const events = new EventTarget();
put("addEventListener", events.addEventListener.bind(events));
put("removeEventListener", events.removeEventListener.bind(events));
put("document", Object.assign(new FakeElement(), {
  hidden: false,
  activeElement: null,
  body: new FakeElement(),
  hasFocus: () => true,
  createElement: () => new FakeElement(),
  getElementById: () => null,
  querySelector: () => null,
}));
put("requestAnimationFrame", (fn) => setTimeout(fn, 0));
put("IntersectionObserver", class { observe() {} });
put("__TAURI_INTERNALS__", {
  transformCallback: () => 0,
  async invoke(name, args) {
    calls.push([name, structuredClone(args)]);
    if (!answers.has(name)) throw new Error(`no answer for ${name}`);
    const value = await answers.get(name)(args);
    // A copy, as anything from the backend is.
    return value === undefined ? null : structuredClone(value);
  },
});
