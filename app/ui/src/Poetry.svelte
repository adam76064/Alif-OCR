<script lang="ts">
  // The collections of poetry that the verses of a book are looked up in.
  import X from "@lucide/svelte/icons/x";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import * as dialog from "@tauri-apps/plugin-dialog";
  import { onMount } from "svelte";
  import { app, guard, toast, w } from "./app.svelte.ts";
  import { lookForPoems } from "./review/checks.ts";

  type Collection = { name: string; verses: number | null; bytes: number };
  let all = $state.raw<Collection[]>([]);
  let busy = $state(false);

  const refresh = async () => (all = await invoke("poem_collections"));
  onMount(guard(refresh));
  onMount(() => {
    const told = listen<number>("poems", ({ payload }) => app.task && (app.task.done = payload));
    return () => told.then((stop) => stop());
  });

  const add = guard(async () => {
    const files = await dialog.open({ multiple: true, filters: [{ name: w("poemFiles"), extensions: ["parquet", "csv", "tsv", "txt"] }] });
    if (!files) return;
    busy = true;
    try {
      let verses = 0;
      for (const path of files) {
        app.task = { text: w("poemsAdding"), done: 0, total: 100 };
        verses += await invoke<number>("add_poem_file", { path });
      }
      toast(w("poemsAdded", verses));
    } finally {
      app.task = null;
      busy = false;
      await refresh();
      lookForPoems();
    }
  });
  const remove = guard(async (name: string) => {
    await invoke("remove_poems", { name });
    await refresh();
    lookForPoems();
  });
</script>

<div class="dictionary">
  <strong>{w("poetry")}</strong>
  <p class="soft">{w("poetryMore")}</p>
  <div class="buttons">
    <button disabled={busy} onclick={add}>{w("poemsAdd")}</button>
    <button class="link" onclick={guard(() => invoke("open_ashaar"))}>{w("ashaar")}</button>
  </div>
  <ul>
    {#each all as { name, verses } (name)}
      <li>
        <bdi>{name}</bdi><span class="soft">{verses === null ? w("poemsBroken") : w("poemsCount", verses)}</span>
        <button class="icon" disabled={busy} aria-label={w("poemsRemove", name)} title={w("poemsRemove", name)} onclick={() => remove(name)}><X /></button>
      </li>
    {/each}
  </ul>
</div>
