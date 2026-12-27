<script lang="ts">
  import { go } from "./actions.ts";
  import { app, w } from "./app.svelte.ts";
  import Dialog from "./Dialog.svelte";
  import { trySamples } from "./files.ts";

  const PARTS = ["library", "pages", "review", "book", "export", "settings"] as const;

  /** Closes the help and does something else. */
  const then = (work: () => unknown) => () => {
    app.help = false;
    work();
  };
</script>

<Dialog title={w("helpTitle")} close={() => (app.help = false)} wide>
  <div class="buttons">
    <button class="main" data-first onclick={then(async () => (await go("library"), (app.tour = true)))}>{w("showAround")}</button>
    <button onclick={then(trySamples)}>{w("trySamples")}</button>
    <button onclick={then(() => go("settings", "keys"))}>{w("shortcuts")}</button>
  </div>
  <div id="helps">
    {#each PARTS as part}
      <details open={part === app.screen}>
        <summary>{w(part)}</summary>
        <p>{w("helps")[part]}</p>
        {#each w("tips")[part] ?? [] as tip}<p>{tip}</p>{/each}
      </details>
    {/each}
  </div>
</Dialog>
