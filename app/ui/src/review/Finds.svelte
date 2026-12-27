<script lang="ts">
  // What was found in a block, under it: verses, hadiths, poems, tables and footnotes without a place.
  import CircleCheck from "@lucide/svelte/icons/circle-check";
  import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
  import { w } from "../app.svelte.ts";
  import { findings } from "./checks.ts";
  import { fixVerse, settle, verseAsRead } from "./edit.ts";
  import type { Line } from "./spots.ts";
  import { info, r, type KnownVerse } from "./state.svelte.ts";

  let { lines }: { lines: Line[] } = $props();

  const page = $derived(info()!);
  const mine = (id: number | null) => lines.some((l) => l.id === id);
  const left = $derived(findings(page).filter((f) => mine(f.line)));
  const verses = $derived((r.checks[page.id]?.verses ?? []).filter((v) => mine(v.line)));
  const hadiths = $derived((r.hadiths[page.id] ?? []).filter(([line]) => mine(line)));
  const known = $derived((r.poems[page.id] ?? []).filter(([line]) => mine(line)));
  const nameOf = (v: KnownVerse) => w("poemKnown", v.poet, v.title);
  /** The verses that a collection has, told of together for each poem. */
  const poems = $derived([...new Set(known.map(([, v]) => nameOf(v)))].map((name) => {
    const verses = known.filter(([, v]) => nameOf(v) === name);
    return { name, verses, other: verses.filter(([, v]) => !v.same).length };
  }));
  const vowelled = $derived(lines.some((l) => l.vowelled));

  /** Verses that begin in the same line are told of, and corrected, together. */
  const groups = $derived([...new Set(verses.map((v) => v.line))].map((line) => {
    const here = verses.filter((v) => v.line === line);
    return {
      line,
      names: [...new Set(here.map((v) => w("quran", v.surah, v.first, v.last)))].join(w("comma")),
      touched: [...new Set(here.flatMap((v) => v.lines))],
      wrong: here.some((v) => v.wrong),
      corrected: here.some((v) => v.corrected),
    };
  }));
  const open = (name: string) => left.some((f) => f.name === name);
</script>

{#snippet keep(name: string, label = "keepFind")}
  {#if open(name)}<button onclick={() => settle(name)}>{w(label)}</button>{/if}
{/snippet}

{#each groups as v (v.line)}
  <p class={["find", { open: open(`verse:${v.line}`) }]}>
    {#if v.wrong}<TriangleAlert />{:else}<CircleCheck />{/if}
    <span>{v.names}{v.wrong ? `${w("comma")}${w("verseWrong")}` : v.corrected ? `${w("comma")}${w("verseFixed")}` : ""}</span>
    {#if v.wrong}<button onclick={() => fixVerse(v.touched)}>{w("verseFix")}</button>
    {:else if v.corrected}<button onclick={() => verseAsRead(v.touched)}>{w("verseBack")}</button>{/if}
    {@render keep(`verse:${v.line}`)}
  </p>
{/each}
{#each hadiths as [line, hadith] (hadith)}
  <p class={["find", { open: open(`hadith:${line}`) }]}>
    <CircleCheck /><span>{hadith.sources.map((s) => w("hadithSource", s.book, s.number)).join(w("comma"))}</span>
    <button onclick={() => (r.panel = { kind: "hadith", hadith })}>{w("hadithCompare")}</button>
    {@render keep(`hadith:${line}`)}
  </p>
{/each}
{#each poems as { name, verses, other } (name)}
  <p class={["find", { open: other }]}>
    {#if other}<TriangleAlert />{:else}<CircleCheck />{/if}
    <span>{name}{other ? `${w("comma")}${w("poemDiffers", other)}` : ""}</span>
    <button onclick={() => (r.panel = { kind: "poem", verses })}>{w("hadithCompare")}</button>
  </p>
{/each}
{#each left.filter((f) => f.kind === "poem" || f.kind === "table") as f (f.name)}
  <p class="find open"><CircleCheck /><span>{w(`find_${f.kind}`)}</span>{@render keep(f.name)}</p>
{/each}
{#each left.filter((f) => f.kind === "note") as f (f.name)}
  <p class="find open"><TriangleAlert /><span>{w("noPlace")}</span>{@render keep(f.name, "leaveIt")}</p>
{/each}
{#if vowelled}<p class="find"><span>{w("tashkeelAdded")}</span></p>{/if}
