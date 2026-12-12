// Run with `npm test`. Svelte breaks the page when two items of a list have the same key, so a
// list of things that can be listed twice isn't keyed on a name.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { parse } from "svelte/compiler";

/** Every `{#each}` in the file: the list, the key, and the index's name. */
function lists(file: string) {
  const source = readFileSync(new URL(file, import.meta.url), "utf8");
  const text = (n: any) => (n ? source.slice(n.start, n.end) : "");
  const found: { list: string; key: string; index?: string }[] = [];
  const visit = (n: any) => {
    if (!n || typeof n !== "object") return;
    if (n.type === "EachBlock") found.push({ list: text(n.expression), key: text(n.key), index: n.index });
    Object.values(n).forEach(visit);
  };
  visit(parse(source, { modern: true }).fragment);
  return found;
}

/** Lists whose items come from a file, a person or another program, any of which can repeat one. */
const REPEATS = {
  "components/settings/AccountsBody.svelte": ["accounts"],
  "components/settings/Catalog.svelte": ["shown"],
  "components/Combobox.svelte": ["matches"],
  "components/settings/CodexCard.svelte": ["cfg.codex.accounts"],
  "components/settings/ProvidersCard.svelte": ["cfg.providers"],
  "views/Phone.svelte": ["addresses"],
  "views/Sidebar.svelte": ["notices"],
  "views/Themes.svelte": ["themes"],
  "views/Tools.svelte": ["servers", "skills"],
};

for (const [file, names] of Object.entries(REPEATS)) {
  for (const name of names) {
    test(`${file}: the same thing twice in "${name}" doesn't break the page`, () => {
      const each = lists(file).find((l) => l.list === name);
      assert.ok(each, "the list isn't there any more; update this test");
      // No key at all goes by place, and so does a key with the index in it.
      assert.ok(!each.key || (each.index && each.key.split(/[^A-Za-z0-9_]+/).includes(each.index)), `keyed on ${each.key}`);
    });
  }
}
