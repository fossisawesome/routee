<!-- The popup for questions agents ask (`ask_user_question`). Mounted once, with the shell's other
     dialogs; shows the oldest question waiting, and the next one after it. -->
<script lang="ts">
  import { questions } from "../questions.svelte";
  import QuestionDialog from "./QuestionDialog.svelte";
</script>

{#if questions.current}
  {#key questions.current.request_id}
    <QuestionDialog asked={questions.current} more={questions.list.length - 1} />
  {/key}
{/if}
