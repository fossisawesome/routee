// Run with `npm test`.
import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, readdirSync } from "node:fs";
import config from "../vite.config.ts";

// Watching a build folder while something builds there stops the dev server.
test("the dev server leaves every Rust crate and the Android app alone", () => {
  const ignored = (config as any).server.watch.ignored as string[];
  const root = new URL("../", import.meta.url);
  const built = readdirSync(root, { withFileTypes: true }).filter((d) => d.isDirectory() && ["Cargo.toml", "gradlew"].some((f) => existsSync(new URL(`${d.name}/${f}`, root)))).map((d) => d.name);
  assert.ok(built.includes("relay") && built.includes("android"));
  assert.deepEqual(built.filter((name) => !ignored.includes(`**/${name}/**`)), []);
});
