<script lang="ts">
  import History from "./History.svelte";
  import Join from "./Join.svelte";
  import Late from "./Late.svelte";
  import Team from "./Team.svelte";
  import { t } from "./team.svelte.ts";
</script>

{#if t.panel === "team"}<Team />
{:else if t.panel === "join"}<Join />
{:else if t.panel === "history"}<History />
{:else if t.panel}{#key t.panel.late}<Late id={t.panel.late} />{/key}{/if}
