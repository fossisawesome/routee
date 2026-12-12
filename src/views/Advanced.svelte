<script lang="ts">
  import { untrack } from "svelte";
  import Card from "../components/Card.svelte";
  import Field from "../components/Field.svelte";
  import PageHeader from "../components/PageHeader.svelte";
  import Toggle from "../components/Toggle.svelte";
  import { store } from "../state.svelte";

  const home = untrack(() => store.tools?.routee_home ?? "");
</script>

<div class="page-inner">
  <PageHeader title="Advanced" />
  <Card title="Spend caps · US$, 0 = no limit">
    <div class="form">
      <Field id="cap-turn" label="Most per Claude turn" get={(x) => x.safety.max_turn_usd} save={(x, v) => (x.safety.max_turn_usd = Math.max(0, Number(v) || 0))} type="number" width="120px" />
      <Field id="cap-day" label="Most per day" get={(x) => x.safety.max_day_usd} save={(x, v) => (x.safety.max_day_usd = Math.max(0, Number(v) || 0))} type="number" width="120px" />
    </div>
  </Card>
  <Card title="Agents' questions">
    <div class="form">
      <Field id="question-wait" label="Wait for an answer · minutes" get={(x) => Math.round(x.questions.timeout_secs / 60)} save={(x, v) => (x.questions.timeout_secs = Math.min(1440, Math.max(1, Math.round(Number(v) || 10))) * 60)} type="number" width="120px" />
    </div>
  </Card>
  <Card title="Safety filter">
    <Toggle label="Retry on the next model when a turn is declined" get={(x) => x.safety.fallback_on_refusal} set={(x, v) => (x.safety.fallback_on_refusal = v)} />
    <Toggle label="Allow that retry to go to opencode" get={(x) => x.safety.allow_opencode_downgrade} set={(x, v) => (x.safety.allow_opencode_downgrade = v)} />
  </Card>
  <Card title="Token saver · experimental">
    <Toggle label="On" get={(x) => x.optimize.enabled} set={(x, v) => (x.optimize.enabled = v)} />
    <Toggle label="Strip filler from prompts" get={(x) => x.optimize.compress_prompts} set={(x, v) => (x.optimize.compress_prompts = v)} hint="Code is left untouched" />
    <Toggle label="Ask for terse, caveman-style replies" get={(x) => x.optimize.terse_replies} set={(x, v) => (x.optimize.terse_replies = v)} />
  </Card>
  <Card title="Data">
    <div class="dim t-small wrap-any">Data folder: {home}</div>
  </Card>
</div>
