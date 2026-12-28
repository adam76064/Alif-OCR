<script lang="ts">
  // What was done to the shown page, by whom, and how it was then.
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { guard, w, watch } from "../app.svelte.ts";
  import Dialog from "../Dialog.svelte";
  import type { Line } from "../review/spots.ts";
  import { at, r } from "../review/state.svelte.ts";
  import { ask, leads, nameOfMember, restoreVersion, t, timeOf, view, type Entry } from "./team.svelte.ts";

  const id = r.page!.id;
  let entries = $state.raw<Entry[] | null>(null);
  let chosen = $state<number | null>(null);
  let lines = $state.raw<Line[]>([]);

  const look = guard(async (entry: number) => {
    const found = await invoke<Line[]>("page_version", { id, entry });
    [chosen, lines] = [entry, found];
  });
  onMount(watch(async () => {
    const { history } = await ask<{ history: Entry[] }>({ history: { page: id } });
    entries = history.toSorted((a, b) => b.entry - a.entry);
    if (entries.length) await look(entries[0].entry);
  }));
  const restore = guard(async () => {
    await restoreVersion(id, chosen!);
    t.panel = null;
  });
</script>

<Dialog title={`${w("pageHistory")}: ${w("page", at() + 1)}`} close={() => (t.panel = null)} wide>
  {#if entries}
    <div class="versions">
      <ul>
        {#each entries as { entry, by, at, what } (entry)}
          <li><button aria-pressed={entry === chosen} onclick={() => look(entry)}><strong><bdi>{nameOfMember(by)}</bdi></strong><span class="soft">{w(`did_${what}`)}{w("comma")}{timeOf(at + (view()?.ahead ?? 0))}</span></button></li>
        {/each}
      </ul>
      <div class="naskh" lang="ar">{#each lines as line}<p dir="auto">{line.text}</p>{:else}<p class="soft">{w("noText")}</p>{/each}</div>
    </div>
    {#if leads() && chosen !== null && chosen !== entries[0]?.entry}
      <footer><button class="main" onclick={restore}>{w("restoreVersion")}</button></footer>
    {/if}
  {/if}
</Dialog>
