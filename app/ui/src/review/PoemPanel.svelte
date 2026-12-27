<script lang="ts">
  // Verses of a poem as the book has them, and as a collection of poetry does.
  import CircleCheck from "@lucide/svelte/icons/circle-check";
  import { w } from "../app.svelte.ts";
  import Dialog from "../Dialog.svelte";
  import { useKnownVerses } from "./edit.ts";
  import { r, type KnownVerse } from "./state.svelte.ts";

  let { verses }: { verses: [number, KnownVerse][] } = $props();
  /** The lines as they were when this was opened, since they change below. */
  // svelte-ignore state_referenced_locally
  const before = verses.map(([, v]) => v.lines.map((i) => r.page?.lines[i]?.text).join(" *** "));
  let used = $state<number[]>([]);

  const close = () => (r.panel = null);
  const left = $derived(verses.filter(([line, v]) => !v.same && !used.includes(line)).map(([line]) => line));
  async function use(lines: number[]) {
    await useKnownVerses(lines);
    used = [...used, ...lines];
  }
</script>

<Dialog title={verses[0][1].title || w("poetry")} {close} wide>
  <p>{verses[0][1].poet}</p>
  <ol class="known">
    {#each verses as [line, verse], i (line)}
      <li>
        <div class="said" dir="rtl" lang="ar">
          {#if !verse.same}<p class="soft">{before[i]}</p>{/if}
          <p>{#each verse.halves as half, k}{#if k}{" *** "}{/if}{#each half as [word, same]}{#if same || verse.same}{word}{:else}<mark>{word}</mark>{/if}{" "}{/each}{/each}</p>
        </div>
        {#if left.includes(line)}<button onclick={() => use([line])}>{w("poemUse")}</button>{:else}<CircleCheck />{/if}
      </li>
    {/each}
  </ol>
  <p class="soft">{w("poemNote")}</p>
  <footer>
    {#if left.length > 1}<button onclick={() => use(left)}>{w("poemUseAll")}</button>{/if}
    <button class="main" onclick={close}>{w("close")}</button>
  </footer>
</Dialog>
