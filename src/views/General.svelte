<script lang="ts">
  import { untrack } from "svelte";
  import Card from "../components/Card.svelte";
  import Field from "../components/Field.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import Toggle from "../components/Toggle.svelte";
  import { store } from "../state.svelte";

  const c = untrack(() => store.config);
</script>

<div class="page-inner">
  <PageHeader title="General" />
  <Card title="Chats">
    <Toggle label="Show the model's thinking" get={(x) => x.show_thinking} set={(x, v) => (x.show_thinking = v)} hint="Claude's thinking summaries and API models' reasoning" />
    <Toggle label="Auto-compact long chats" get={(x) => x.compact.enabled} set={(x, v) => (x.compact.enabled = v)} />
    <div class="form">
      <Field id="compact-at" label="Compact at (tokens)" value={c.compact.threshold_tokens} save={(x, v) => (x.compact.threshold_tokens = Math.max(10000, Number(v) || 140000))} type="number" width="120px" />
    </div>
  </Card>
</div>
