<script lang="ts">
  // What there is to say about the whole page, above its text.
  import Combine from "@lucide/svelte/icons/combine";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import { app, inWords, w } from "../app.svelte.ts";
  import Lock from "@lucide/svelte/icons/lock";
  import { closed } from "../team/team.svelte.ts";
  import { findings } from "./checks.ts";
  import { readAgain, readable, settle, turnPage } from "./edit.ts";
  import { info, r } from "./state.svelte.ts";

  const page = $derived(info()!);
  const found = $derived(findings(page).some((f) => f.kind === "hard"));
  const turned = $derived(r.checks[page.id]?.turned);
</script>

{#if closed()}<div class="alert held" role="status"><Lock /><span>{closed()}</span></div>{/if}
{#if page.error}
  <div class="alert">
    <TriangleAlert /><span>{w("failed")}: {inWords(page.error)}</span>
    <!-- A page whose picture could not be opened has nothing to read again. -->
    {#if /^(reading failed|Non-zero)/.test(page.error)}<button onclick={() => readAgain("offline")}>{w("retry")}</button>{/if}
  </div>
{:else if !r.page!.lines.length}
  <p class="soft">{w(page.wanted || page.waiting ? "notYet" : "noText")}</p>
{:else if found}
  <div class="alert">
    <TriangleAlert /><span>{w(turned ? "wrongWay" : "hard")}</span>
    {#if turned}
      <button disabled={!readable()} onclick={turnPage}>{w("turn")}</button>
    {:else}
      {#if app.hasScreenAi}<button disabled={r.busy} onclick={() => (r.panel = { kind: "compare", reader: "screen_ai" })}><Combine />{w("compareWith", w("screenAi"))}</button>{/if}
      {#if app.settings.lens}<button disabled={!readable()} onclick={() => readAgain("lens")}>{w("hardLens")}</button>
      {:else if !app.hasScreenAi}<button onclick={() => Object.assign(app, { group: "online", screen: "settings" })}>{w("hardSettings")}</button>{/if}
    {/if}
    <button onclick={() => settle("hard")}>{w("leaveIt")}</button>
  </div>
{/if}
