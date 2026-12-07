<!-- The Accounts page. After an action the whole page is built again from what routee now has. -->
<script lang="ts">
  import { rebuild } from "../rebuild";
  import AccountsBody from "../components/settings/AccountsBody.svelte";

  let rev = $state(0);
</script>

{#key rev}<AccountsBody refresh={() => rebuild(() => rev++)} />{/key}
