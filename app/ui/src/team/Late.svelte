<script lang="ts">
  // Work that came after somebody else had taken the page, beside what the page says now.
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { guard, w, watch } from "../app.svelte.ts";
  import Dialog from "../Dialog.svelte";
  import { lookAgain } from "../review/checks.ts";
  import type { Line } from "../review/spots.ts";
  import { r, reload, type Page } from "../review/state.svelte.ts";
  import { closed, refreshTeam, t } from "./team.svelte.ts";

  let { id }: { id: number } = $props();
  // svelte-ignore state_referenced_locally (the panel is made anew for another one)
  const { page } = t.team!.late.find((l) => l.id === id)!;
  let both = $state.raw<[Line[], Line[]] | null>(null);

  onMount(watch(async () => {
    const [mine, now] = await Promise.all([invoke<Line[]>("late_lines", { id }), invoke<Page>("page", { id: page })]);
    both = [mine, now.lines];
  }));
  const settle = guard(async (take: boolean) => {
    await invoke("settle_late", { id, take });
    t.panel = null;
    await refreshTeam();
    if (!take) return;
    await reload();
    lookAgain([page]);
  });
  /** Why it cannot be taken now, such as somebody working on the page. */
  const busy = $derived(closed(page));
  const differs = (line: Line, others: Line[]) => !others.some((o) => o.text === line.text);
</script>

<Dialog title={`${w("lateTitle")}: ${w("page", (r.book?.pages.findIndex((p) => p.id === page) ?? 0) + 1)}`} close={() => (t.panel = null)} wide>
  <p>{w("lateMore")}</p>
  {#if both}
    <div class="versions half">
      {#each [["lateYours", 0], ["lateNow", 1]] as const as [name, k]}
        <section><h3>{w(name)}</h3><div class="naskh" lang="ar">{#each both[k] as line}<p dir="auto">{#if differs(line, both[1 - k])}<mark>{line.text}</mark>{:else}{line.text}{/if}</p>{/each}</div></section>
      {/each}
    </div>
    <footer>
      {#if busy}<span class="soft">{busy}</span>{/if}
      <button class="main" disabled={Boolean(busy)} onclick={() => settle(true)}>{w("lateTake")}</button>
      <button onclick={() => settle(false)}>{w("lateDrop")}</button>
    </footer>
  {/if}
</Dialog>
